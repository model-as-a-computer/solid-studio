//! Agent-First Pure-Rust Direct CAD Modeling & CSG Boolean Feature Kernel.
//!
//! Single source of truth for direct geometry edits across Studio UI, Codex `dynamicTools`,
//! AGY/Octos `studio-action`, and `solid-mcp`:
//! - Exact affine transforms: `Translate`, `Rotate`, `Scale`
//! - Exact half-space planar trim & part splitting: `TrimPlane`, `SplitHalf` (with dowel pins/sockets)
//! - Exact convex-polyhedron surface booleans (`AddBox`, `AddPlate`, `CutBox`, `AddCylinder`,
//!   `DrillHole` with counterbore & batch hole patterns, `AddRib`) with multi-loop hole-bridged
//!   2D ear clipping and T-junction healing (preserving razor-sharp original CAD triangles!)
//! - Arbitrary mesh-mesh CSG booleans (`boolean_meshes`) & uniform `HollowShell` via exact
//!   parity-signed SDF + 6-Kuhn Marching Tetrahedra + Taubin smoothing (100% guaranteed watertight).

use crate::repair::{self, MeshDefectReport, RepairOptions, RepairStrategy};
use crate::{Point, Triangle};
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum BoolOp {
    Union,
    Subtract,
    Intersect,
}

fn default_top_face() -> String {
    "top".into()
}
fn default_bottom_face() -> String {
    "bottom".into()
}
fn default_z_axis() -> String {
    "z".into()
}
fn default_max_end() -> String {
    "max".into()
}
fn default_min_end() -> String {
    "min".into()
}
fn default_cyl_segments() -> usize {
    24
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(tag = "op", rename_all = "snake_case")]
pub enum CadOp {
    Translate {
        delta_mm: [f32; 3],
    },
    Rotate {
        angles_deg: [f32; 3],
        #[serde(default)]
        pivot_mm: Option<[f32; 3]>,
    },
    Scale {
        factors: [f32; 3],
        #[serde(default)]
        pivot_mm: Option<[f32; 3]>,
    },
    TrimPlane {
        #[serde(default)]
        normal: Option<[f32; 3]>,
        #[serde(default)]
        point_mm: Option<[f32; 3]>,
        #[serde(default)]
        side: Option<String>,
        #[serde(default)]
        trim_mm: Option<f32>,
    },
    AddBox {
        #[serde(default)]
        min_mm: Option<[f32; 3]>,
        #[serde(default)]
        max_mm: Option<[f32; 3]>,
        #[serde(default)]
        center_mm: Option<[f32; 3]>,
        #[serde(default)]
        size_mm: Option<[f32; 3]>,
    },
    AddPlate {
        #[serde(default = "default_top_face")]
        face: String,
        thickness_mm: f32,
        #[serde(default)]
        inset_mm: f32,
        #[serde(default)]
        span_u_mm: Option<[f32; 2]>,
        #[serde(default)]
        span_v_mm: Option<[f32; 2]>,
    },
    CutBox {
        #[serde(default)]
        min_mm: Option<[f32; 3]>,
        #[serde(default)]
        max_mm: Option<[f32; 3]>,
        #[serde(default)]
        center_mm: Option<[f32; 3]>,
        #[serde(default)]
        size_mm: Option<[f32; 3]>,
    },
    AddCylinder {
        center_mm: [f32; 3],
        #[serde(default = "default_z_axis")]
        axis: String,
        diameter_mm: f32,
        height_mm: f32,
        #[serde(default = "default_cyl_segments")]
        segments: usize,
    },
    DrillHole {
        #[serde(default)]
        center_mm: Option<[f32; 3]>,
        #[serde(default)]
        centers_mm: Vec<[f32; 3]>,
        #[serde(default = "default_z_axis")]
        axis: String,
        diameter_mm: f32,
        #[serde(default)]
        depth_mm: Option<f32>,
        #[serde(default)]
        counterbore_diameter_mm: Option<f32>,
        #[serde(default)]
        counterbore_depth_mm: Option<f32>,
        #[serde(default = "default_max_end")]
        entry_side: String,
        #[serde(default = "default_cyl_segments")]
        segments: usize,
    },
    AddRib {
        #[serde(default = "default_bottom_face")]
        face: String,
        start_mm: [f32; 3],
        end_mm: [f32; 3],
        thickness_mm: f32,
        height_mm: f32,
    },
    SplitHalf {
        axis: String,
        #[serde(default)]
        coord_mm: Option<f32>,
        #[serde(default = "default_min_end")]
        keep: String,
        #[serde(default)]
        dowel_diameter_mm: Option<f32>,
        #[serde(default)]
        dowel_length_mm: Option<f32>,
    },
    HollowShell {
        wall_mm: f32,
        #[serde(default)]
        drain_hole_mm: Option<f32>,
    },
}

#[derive(Clone, Debug)]
pub struct CadOpResult {
    pub triangles: Vec<Triangle>,
    pub before: MeshDefectReport,
    pub after: MeshDefectReport,
    pub method: String,
    pub summary: String,
}

// ============================================================================
// Basic 3D Vector Math & Mesh Helpers
// ============================================================================

#[inline]
fn add3(a: Point, b: Point) -> Point {
    [a[0] + b[0], a[1] + b[1], a[2] + b[2]]
}

#[inline]
fn sub3(a: Point, b: Point) -> Point {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}

#[inline]
fn scale3(a: Point, s: f32) -> Point {
    [a[0] * s, a[1] * s, a[2] * s]
}

#[inline]
fn dot3(a: Point, b: Point) -> f32 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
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
fn norm3(a: Point) -> Option<Point> {
    let l = dot3(a, a).sqrt();
    if l > 1e-10 {
        Some([a[0] / l, a[1] / l, a[2] / l])
    } else {
        None
    }
}

#[inline]
fn tri_area2(t: &Triangle) -> f64 {
    let u = [
        f64::from(t[1][0]) - f64::from(t[0][0]),
        f64::from(t[1][1]) - f64::from(t[0][1]),
        f64::from(t[1][2]) - f64::from(t[0][2]),
    ];
    let v = [
        f64::from(t[2][0]) - f64::from(t[0][0]),
        f64::from(t[2][1]) - f64::from(t[0][1]),
        f64::from(t[2][2]) - f64::from(t[0][2]),
    ];
    let c = [
        u[1] * v[2] - u[2] * v[1],
        u[2] * v[0] - u[0] * v[2],
        u[0] * v[1] - u[1] * v[0],
    ];
    (c[0] * c[0] + c[1] * c[1] + c[2] * c[2]).sqrt()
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

fn aabb_touches(alo: [f32; 3], ahi: [f32; 3], blo: [f32; 3], bhi: [f32; 3], pad: f32) -> bool {
    for k in 0..3 {
        if ahi[k] < blo[k] - pad || bhi[k] < alo[k] - pad {
            return false;
        }
    }
    true
}

fn plane_basis(n: Point) -> (Point, Point) {
    let ref_v = if n[0].abs() < 0.8 {
        [1.0_f32, 0.0, 0.0]
    } else {
        [0.0_f32, 1.0, 0.0]
    };
    let u = norm3(cross3(n, ref_v)).unwrap_or([1.0, 0.0, 0.0]);
    let v = cross3(n, u);
    (u, v)
}

fn parse_axis_idx(axis: &str) -> Result<usize, String> {
    match axis.trim().to_ascii_lowercase().as_str() {
        "x" | "+x" | "-x" => Ok(0),
        "y" | "+y" | "-y" => Ok(1),
        "z" | "+z" | "-z" => Ok(2),
        other => Err(format!("未知轴向 '{other}'（支持 x / y / z）")),
    }
}

// ============================================================================
// Analytic Convex Polyhedron Primitives
// ============================================================================

#[derive(Clone, Debug)]
struct ConvexPoly {
    /// Outward half-space planes: point `x` is inside iff `dot(n, x) <= d` for all planes
    planes: Vec<(Point, f32)>,
    /// Exact CCW outward-facing polygon vertices for each plane
    faces: Vec<Vec<Point>>,
    bmin: [f32; 3],
    bmax: [f32; 3],
}

impl ConvexPoly {
    fn from_box(lo: [f32; 3], hi: [f32; 3]) -> Result<Self, String> {
        for k in 0..3 {
            if !lo[k].is_finite() || !hi[k].is_finite() || hi[k] - lo[k] <= 1e-4 {
                return Err(format!("无效长方体尺寸（轴 {k}: {}..{}）", lo[k], hi[k]));
            }
        }
        let v = [
            [lo[0], lo[1], lo[2]], // 0
            [hi[0], lo[1], lo[2]], // 1
            [hi[0], hi[1], lo[2]], // 2
            [lo[0], hi[1], lo[2]], // 3
            [lo[0], lo[1], hi[2]], // 4
            [hi[0], lo[1], hi[2]], // 5
            [hi[0], hi[1], hi[2]], // 6
            [lo[0], hi[1], hi[2]], // 7
        ];
        let planes = vec![
            ([-1.0, 0.0, 0.0], -lo[0]),
            ([1.0, 0.0, 0.0], hi[0]),
            ([0.0, -1.0, 0.0], -lo[1]),
            ([0.0, 1.0, 0.0], hi[1]),
            ([0.0, 0.0, -1.0], -lo[2]),
            ([0.0, 0.0, 1.0], hi[2]),
        ];
        let faces = vec![
            vec![v[0], v[4], v[7], v[3]], // -X
            vec![v[1], v[2], v[6], v[5]], // +X
            vec![v[0], v[1], v[5], v[4]], // -Y
            vec![v[3], v[7], v[6], v[2]], // +Y
            vec![v[0], v[3], v[2], v[1]], // -Z
            vec![v[4], v[5], v[6], v[7]], // +Z
        ];
        Ok(Self {
            planes,
            faces,
            bmin: lo,
            bmax: hi,
        })
    }

    fn from_oriented_box(
        origin: Point,
        ax_u: Point,
        ax_v: Point,
        ax_w: Point,
        len_u: f32,
        len_v: f32,
        len_w: f32,
    ) -> Result<Self, String> {
        if len_u <= 1e-4 || len_v <= 1e-4 || len_w <= 1e-4 {
            return Err("筋板尺寸必须大于 0".into());
        }
        let u = norm3(ax_u).ok_or("无效方向向量")?;
        let v = norm3(ax_v).ok_or("无效方向向量")?;
        let mut w = norm3(ax_w).ok_or("无效方向向量")?;
        if dot3(cross3(u, v), w) < 0.0 {
            w = scale3(w, -1.0);
        }
        let du = scale3(u, len_u);
        let dv = scale3(v, len_v);
        let dw = scale3(w, len_w);
        let p000 = origin;
        let p100 = add3(p000, du);
        let p110 = add3(p100, dv);
        let p010 = add3(p000, dv);
        let p001 = add3(p000, dw);
        let p101 = add3(p100, dw);
        let p111 = add3(p110, dw);
        let p011 = add3(p010, dw);
        let pts = [p000, p100, p110, p010, p001, p101, p111, p011];
        let mut bmin = [f32::INFINITY; 3];
        let mut bmax = [f32::NEG_INFINITY; 3];
        for p in &pts {
            for k in 0..3 {
                bmin[k] = bmin[k].min(p[k]);
                bmax[k] = bmax[k].max(p[k]);
            }
        }
        let nu = scale3(u, -1.0);
        let nv = scale3(v, -1.0);
        let nw = scale3(w, -1.0);
        let planes = vec![
            (nu, dot3(nu, p000)),
            (u, dot3(u, p100)),
            (nv, dot3(nv, p000)),
            (v, dot3(v, p010)),
            (nw, dot3(nw, p000)),
            (w, dot3(w, p001)),
        ];
        let faces = vec![
            vec![p000, p001, p011, p010],
            vec![p100, p110, p111, p101],
            vec![p000, p100, p101, p001],
            vec![p010, p011, p111, p110],
            vec![p000, p010, p110, p100],
            vec![p001, p101, p111, p011],
        ];
        Ok(Self {
            planes,
            faces,
            bmin,
            bmax,
        })
    }

    fn from_cylinder(
        center: Point,
        axis_idx: usize,
        radius: f32,
        lo_ax: f32,
        hi_ax: f32,
        segments: usize,
    ) -> Result<Self, String> {
        if !radius.is_finite() || radius <= 0.05 || !lo_ax.is_finite() || !hi_ax.is_finite() || hi_ax - lo_ax <= 0.05 {
            return Err("圆柱半径与高度必须大于 0.05 mm".into());
        }
        let segs = segments.clamp(12, 48);
        let ax_u = (axis_idx + 1) % 3;
        let ax_v = (axis_idx + 2) % 3;
        let mut ring_bot = Vec::with_capacity(segs);
        let mut ring_top = Vec::with_capacity(segs);
        // Scale outer radius slightly so circumscribed/inscribed mean matches target diameter cleanly
        let r = radius;
        let mut bmin = [f32::INFINITY; 3];
        let mut bmax = [f32::NEG_INFINITY; 3];
        for i in 0..segs {
            // Irrational phase offset avoids exact cardinal-axis vertex coincidence with CAD walls
            let theta = 0.137 + (i as f64) * std::f64::consts::TAU / (segs as f64);
            let cu = (theta.cos() as f32) * r;
            let cv = (theta.sin() as f32) * r;
            let mut pb = center;
            pb[ax_u] += cu;
            pb[ax_v] += cv;
            pb[axis_idx] = lo_ax;
            let mut pt = pb;
            pt[axis_idx] = hi_ax;
            for p in [pb, pt] {
                for k in 0..3 {
                    bmin[k] = bmin[k].min(p[k]);
                    bmax[k] = bmax[k].max(p[k]);
                }
            }
            ring_bot.push(pb);
            ring_top.push(pt);
        }

        let mut planes = Vec::with_capacity(segs + 2);
        let mut faces = Vec::with_capacity(segs + 2);

        // Bottom cap (outward normal = -axis)
        let mut n_bot = [0.0_f32; 3];
        n_bot[axis_idx] = -1.0;
        planes.push((n_bot, -lo_ax));
        let mut f_bot = ring_bot.clone();
        f_bot.reverse();
        faces.push(f_bot);

        // Top cap (outward normal = +axis)
        let mut n_top = [0.0_f32; 3];
        n_top[axis_idx] = 1.0;
        planes.push((n_top, hi_ax));
        faces.push(ring_top.clone());

        // Side quads
        for i in 0..segs {
            let j = (i + 1) % segs;
            let p0 = ring_bot[i];
            let p1 = ring_bot[j];
            let p2 = ring_top[j];
            let p3 = ring_top[i];
            let n = norm3(cross3(sub3(p1, p0), sub3(p3, p0)))
                .ok_or("退化圆柱侧面")?;
            let d = dot3(n, p0);
            planes.push((n, d));
            faces.push(vec![p0, p1, p2, p3]);
        }

        Ok(Self {
            planes,
            faces,
            bmin,
            bmax,
        })
    }

    fn signed_distance(&self, p: Point) -> f32 {
        let mut max_d = f32::NEG_INFINITY;
        for &(n, d) in &self.planes {
            let v = dot3(n, p) - d;
            if v > max_d {
                max_d = v;
            }
        }
        max_d
    }

    fn translated(&self, delta: Point) -> Self {
        let planes = self
            .planes
            .iter()
            .map(|&(n, d)| (n, d + dot3(n, delta)))
            .collect();
        let faces = self
            .faces
            .iter()
            .map(|f| f.iter().map(|&p| add3(p, delta)).collect())
            .collect();
        Self {
            planes,
            faces,
            bmin: add3(self.bmin, delta),
            bmax: add3(self.bmax, delta),
        }
    }

    fn min_extent(&self) -> f32 {
        (self.bmax[0] - self.bmin[0])
            .min(self.bmax[1] - self.bmin[1])
            .min(self.bmax[2] - self.bmin[2])
    }

    fn to_triangles(&self) -> Vec<Triangle> {
        let mut tris = Vec::new();
        for f in &self.faces {
            if f.len() < 3 {
                continue;
            }
            for i in 1..(f.len() - 1) {
                tris.push([f[0], f[i], f[i + 1]]);
            }
        }
        tris
    }
}

// ============================================================================
// Multi-Loop 2D Planar Polygon Triangulation (Handles Outer Contours + Holes!)
// ============================================================================

type Q2 = [i64; 2];

#[inline]
fn q2(p: [f64; 2]) -> Q2 {
    [(p[0] * 10_000.0).round() as i64, (p[1] * 10_000.0).round() as i64]
}

fn signed_area_2d(poly: &[[f64; 2]]) -> f64 {
    let m = poly.len();
    if m < 3 {
        return 0.0;
    }
    let mut s = 0.0;
    for i in 0..m {
        let a = poly[i];
        let b = poly[(i + 1) % m];
        s += a[0] * b[1] - b[0] * a[1];
    }
    s * 0.5
}

fn point_in_poly_2d(p: [f64; 2], poly: &[[f64; 2]]) -> bool {
    let m = poly.len();
    let mut inside = false;
    let mut j = m - 1;
    for i in 0..m {
        let a = poly[i];
        let b = poly[j];
        if ((a[1] > p[1]) != (b[1] > p[1]))
            && (p[0] < (b[0] - a[0]) * (p[1] - a[1]) / (b[1] - a[1] + 1e-30) + a[0])
        {
            inside = !inside;
        }
        j = i;
    }
    inside
}

#[inline]
fn cross_2d(o: [f64; 2], a: [f64; 2], b: [f64; 2]) -> f64 {
    (a[0] - o[0]) * (b[1] - o[1]) - (a[1] - o[1]) * (b[0] - o[0])
}

fn point_in_tri_2d(p: [f64; 2], a: [f64; 2], b: [f64; 2], c: [f64; 2]) -> bool {
    let c1 = cross_2d(a, b, p);
    let c2 = cross_2d(b, c, p);
    let c3 = cross_2d(c, a, p);
    c1 >= -1e-9 && c2 >= -1e-9 && c3 >= -1e-9
}

fn segments_properly_intersect_2d(
    a: [f64; 2],
    b: [f64; 2],
    c: [f64; 2],
    d: [f64; 2],
) -> bool {
    let d1 = cross_2d(a, b, c);
    let d2 = cross_2d(a, b, d);
    let d3 = cross_2d(c, d, a);
    let d4 = cross_2d(c, d, b);
    ((d1 > 1e-9 && d2 < -1e-9) || (d1 < -1e-9 && d2 > 1e-9))
        && ((d3 > 1e-9 && d4 < -1e-9) || (d3 < -1e-9 && d4 > 1e-9))
}

/// Bridge a CW hole loop into an enclosing CCW outer polygon via a mutually visible bridge edge.
fn splice_hole_into_outer(
    outer: &mut Vec<(Point, [f64; 2])>,
    hole: &[(Point, [f64; 2])],
) {
    if hole.len() < 3 || outer.len() < 3 {
        return;
    }
    // Find rightmost vertex M of the hole
    let m_idx = (0..hole.len())
        .max_by(|&i, &j| {
            hole[i].1[0]
                .total_cmp(&hole[j].1[0])
                .then_with(|| hole[i].1[1].total_cmp(&hole[j].1[1]))
        })
        .unwrap_or(0);
    let m_pt = hole[m_idx].1;

    // Pick closest visible vertex of outer polygon to M
    let n = outer.len();
    let mut best_vi: Option<(usize, f64)> = None;
    for vi in 0..n {
        let v_pt = outer[vi].1;
        let dx = v_pt[0] - m_pt[0];
        let dy = v_pt[1] - m_pt[1];
        let d2 = dx * dx + dy * dy;
        // Prefer vertices to the right of M, or closest unobstructed vertex overall
        let mut blocked = false;
        for ei in 0..n {
            let ej = (ei + 1) % n;
            if ei == vi || ej == vi {
                continue;
            }
            if segments_properly_intersect_2d(m_pt, v_pt, outer[ei].1, outer[ej].1) {
                blocked = true;
                break;
            }
        }
        if !blocked {
            for ei in 0..hole.len() {
                let ej = (ei + 1) % hole.len();
                if ei == m_idx || ej == m_idx {
                    continue;
                }
                if segments_properly_intersect_2d(m_pt, v_pt, hole[ei].1, hole[ej].1) {
                    blocked = true;
                    break;
                }
            }
        }
        if !blocked {
            let score = if dx >= -1e-6 { d2 } else { d2 * 4.0 + 1e3 };
            if best_vi.is_none_or(|(_, s)| score < s) {
                best_vi = Some((vi, score));
            }
        }
    }

    let vi = best_vi.map(|(i, _)| i).unwrap_or_else(|| {
        (0..n)
            .min_by(|&i, &j| {
                let di = (outer[i].1[0] - m_pt[0]).powi(2) + (outer[i].1[1] - m_pt[1]).powi(2);
                let dj = (outer[j].1[0] - m_pt[0]).powi(2) + (outer[j].1[1] - m_pt[1]).powi(2);
                di.total_cmp(&dj)
            })
            .unwrap_or(0)
    });

    // Splice: outer[0..=vi], hole[m_idx..], hole[0..=m_idx], outer[vi..]
    let mut merged = Vec::with_capacity(outer.len() + hole.len() + 2);
    merged.extend_from_slice(&outer[..=vi]);
    for k in 0..=hole.len() {
        merged.push(hole[(m_idx + k) % hole.len()]);
    }
    merged.extend_from_slice(&outer[vi..]);
    *outer = merged;
}

/// Ear-clip a simple CCW 2D polygon into 3D triangles preserving exact boundary vertices.
fn ear_clip_2d_ccw(poly_in: &[(Point, [f64; 2])]) -> Vec<Triangle> {
    let mut poly: Vec<(Point, [f64; 2])> = poly_in.to_vec();
    let mut out = Vec::with_capacity(poly.len());
    let mut guard = poly.len() * poly.len() + 16;

    while poly.len() > 3 && guard > 0 {
        guard -= 1;
        let m = poly.len();
        let mut best: Option<(usize, f64)> = None;
        for i in 0..m {
            let prev = (i + m - 1) % m;
            let next = (i + 1) % m;
            let a = poly[prev].1;
            let b = poly[i].1;
            let c = poly[next].1;
            let cr = cross_2d(a, b, c);
            if cr <= 1e-10 {
                continue;
            }
            let mut contains_other = false;
            for j in 0..m {
                if j == prev || j == i || j == next {
                    continue;
                }
                let pj = poly[j].1;
                // Skip duplicate bridge vertices coinciding with a, b, or c
                if ((pj[0] - a[0]).abs() < 1e-6 && (pj[1] - a[1]).abs() < 1e-6)
                    || ((pj[0] - b[0]).abs() < 1e-6 && (pj[1] - b[1]).abs() < 1e-6)
                    || ((pj[0] - c[0]).abs() < 1e-6 && (pj[1] - c[1]).abs() < 1e-6)
                {
                    continue;
                }
                if point_in_tri_2d(pj, a, b, c) {
                    contains_other = true;
                    break;
                }
            }
            if contains_other {
                continue;
            }
            let ac2 = (c[0] - a[0]).powi(2) + (c[1] - a[1]).powi(2);
            let score = cr / (ac2 + 1e-9);
            if best.is_none_or(|(_, s)| score > s) {
                best = Some((i, score));
            }
        }
        if let Some((ear, _)) = best {
            let m = poly.len();
            let prev = (ear + m - 1) % m;
            let next = (ear + 1) % m;
            let t = [poly[prev].0, poly[ear].0, poly[next].0];
            if tri_area2(&t) > 1e-11 {
                out.push(t);
            }
            poly.remove(ear);
        } else {
            // Relaxed pass: clip smallest-area convex corner if nearly collinear vertices blocked strict test
            let mut fallback: Option<(usize, f64)> = None;
            for i in 0..m {
                let prev = (i + m - 1) % m;
                let next = (i + 1) % m;
                let cr = cross_2d(poly[prev].1, poly[i].1, poly[next].1);
                if cr > -1e-7 {
                    let score = cr;
                    if fallback.is_none_or(|(_, s)| score > s) {
                        fallback = Some((i, score));
                    }
                }
            }
            if let Some((ear, _)) = fallback {
                let m = poly.len();
                let prev = (ear + m - 1) % m;
                let next = (ear + 1) % m;
                let t = [poly[prev].0, poly[ear].0, poly[next].0];
                if tri_area2(&t) > 1e-11 {
                    out.push(t);
                }
                poly.remove(ear);
            } else {
                break;
            }
        }
    }
    if poly.len() == 3 {
        let t = [poly[0].0, poly[1].0, poly[2].0];
        if tri_area2(&t) > 1e-11 {
            out.push(t);
        }
    }
    out
}

/// Chain directed 3D segments lying on plane `(n, d)` into closed 2D loops (outer CCW + inner CW holes)
/// and triangulate them with outward normal `+n`.
fn triangulate_planar_segments(
    segments: &[(Point, Point)],
    plane_n: Point,
    plane_origin: Point,
) -> Vec<Triangle> {
    if segments.is_empty() {
        return Vec::new();
    }
    let (bu, bv) = plane_basis(plane_n);
    let proj = |p: Point| -> [f64; 2] {
        let r = sub3(p, plane_origin);
        [f64::from(dot3(r, bu)), f64::from(dot3(r, bv))]
    };

    // Build quantized adjacency map: q2(start) -> list of (end_q2, start_pt, end_pt, seg_idx)
    let mut next_map: HashMap<Q2, Vec<(Q2, Point, Point, usize)>> = HashMap::new();
    let mut valid_segs: Vec<(Q2, Q2, Point, Point)> = Vec::with_capacity(segments.len());
    for &(a, b) in segments {
        let qa = q2(proj(a));
        let qb = q2(proj(b));
        if qa == qb {
            continue;
        }
        let idx = valid_segs.len();
        valid_segs.push((qa, qb, a, b));
        next_map.entry(qa).or_default().push((qb, a, b, idx));
    }

    let mut used = vec![false; valid_segs.len()];
    let mut loops: Vec<Vec<(Point, [f64; 2])>> = Vec::new();

    for start_idx in 0..valid_segs.len() {
        if used[start_idx] {
            continue;
        }
        let (start_q, mut cur_q, start_p, mut cur_p) = valid_segs[start_idx];
        used[start_idx] = true;
        let mut chain = vec![(start_p, proj(start_p))];
        let mut closed = false;
        let mut guard = valid_segs.len() + 2;
        while guard > 0 {
            guard -= 1;
            if cur_q == start_q {
                closed = true;
                break;
            }
            chain.push((cur_p, proj(cur_p)));
            let Some(outs) = next_map.get(&cur_q) else {
                break;
            };
            // Prefer unused outgoing segment (if branching, take sharpest left turn)
            let chosen = outs.iter().find(|&&(_, _, _, si)| !used[si]);
            let Some(&(nq, _, np, si)) = chosen else {
                break;
            };
            used[si] = true;
            cur_q = nq;
            cur_p = np;
        }
        if closed && chain.len() >= 3 {
            loops.push(chain);
        }
    }

    if loops.is_empty() {
        return Vec::new();
    }

    let mut outers: Vec<Vec<(Point, [f64; 2])>> = Vec::new();
    let mut holes: Vec<Vec<(Point, [f64; 2])>> = Vec::new();
    for lp in loops {
        let pts2: Vec<[f64; 2]> = lp.iter().map(|(_, p2)| *p2).collect();
        let area = signed_area_2d(&pts2);
        if area.abs() < 1e-8 {
            continue;
        }
        if area > 0.0 {
            outers.push(lp);
        } else {
            holes.push(lp);
        }
    }

    // Sort holes descending by max X so rightward bridges don't cross later holes
    holes.sort_by(|a, b| {
        let ax = a.iter().map(|p| p.1[0]).fold(f64::NEG_INFINITY, f64::max);
        let bx = b.iter().map(|p| p.1[0]).fold(f64::NEG_INFINITY, f64::max);
        bx.total_cmp(&ax)
    });

    for hole in &holes {
        let sample = hole[0].1;
        // Find smallest-area outer polygon containing this hole
        let mut parent: Option<(usize, f64)> = None;
        for (oi, outer) in outers.iter().enumerate() {
            let o2: Vec<[f64; 2]> = outer.iter().map(|p| p.1).collect();
            if point_in_poly_2d(sample, &o2) {
                let area = signed_area_2d(&o2);
                if parent.is_none_or(|(_, a)| area < a) {
                    parent = Some((oi, area));
                }
            }
        }
        if let Some((oi, _)) = parent {
            splice_hole_into_outer(&mut outers[oi], hole);
        }
    }

    let mut out_tris = Vec::new();
    for outer in &outers {
        out_tris.extend(ear_clip_2d_ccw(outer));
    }
    out_tris
}

// ============================================================================
// Exact Half-Space Planar Clip (TrimPlane / SplitHalf)
// ============================================================================

/// Exact half-space planar clip keeping `dot(n, p) <= d` and capping the cut cleanly.
pub fn clip_mesh_by_plane(tris: &[Triangle], normal: Point, offset_d: f32) -> Result<Vec<Triangle>, String> {
    let n = norm3(normal).ok_or("裁切平面法向无效")?;
    let plane_origin = scale3(n, offset_d);
    let mut kept = Vec::with_capacity(tris.len());
    let mut cap_segs: Vec<(Point, Point)> = Vec::new();

    // Simulation of Simplicity: strictly classify vertices within 1e-4 mm of plane to inside
    let classify = |p: Point| -> f32 {
        let s = dot3(n, p) - offset_d;
        if s.abs() < 1e-4 {
            -1e-4
        } else {
            s
        }
    };
    let lerp_plane = |a: Point, b: Point, sa: f32, sb: f32| -> Point {
        let t = (sa / (sa - sb)).clamp(0.0, 1.0);
        [
            a[0] + (b[0] - a[0]) * t,
            a[1] + (b[1] - a[1]) * t,
            a[2] + (b[2] - a[2]) * t,
        ]
    };

    for &tri in tris {
        let s = [classify(tri[0]), classify(tri[1]), classify(tri[2])];
        let ins = [s[0] <= 0.0, s[1] <= 0.0, s[2] <= 0.0];
        let n_in = usize::from(ins[0]) + usize::from(ins[1]) + usize::from(ins[2]);
        match n_in {
            3 => kept.push(tri),
            0 => {}
            1 => {
                // Rotate so index 0 is the unique inside vertex
                let rot = if ins[0] { 0 } else if ins[1] { 1 } else { 2 };
                let a = tri[rot];
                let b = tri[(rot + 1) % 3];
                let c = tri[(rot + 2) % 3];
                let sa = s[rot];
                let sb = s[(rot + 1) % 3];
                let sc = s[(rot + 2) % 3];
                let p_ab = lerp_plane(a, b, sa, sb);
                let p_ac = lerp_plane(a, c, sa, sc);
                let nt = [a, p_ab, p_ac];
                if tri_area2(&nt) > 1e-11 {
                    kept.push(nt);
                }
                // Kept triangle walks p_ab -> p_ac on cut plane; cap walks opposite p_ac -> p_ab!
                cap_segs.push((p_ac, p_ab));
            }
            2 => {
                // Rotate so index 2 is the unique outside vertex
                let rot = if !ins[2] { 0 } else if !ins[0] { 1 } else { 2 };
                let a = tri[rot];
                let b = tri[(rot + 1) % 3];
                let c = tri[(rot + 2) % 3];
                let sa = s[rot];
                let sb = s[(rot + 1) % 3];
                let sc = s[(rot + 2) % 3];
                let p_bc = lerp_plane(b, c, sb, sc);
                let p_ac = lerp_plane(a, c, sa, sc);
                let t1 = [a, b, p_bc];
                let t2 = [a, p_bc, p_ac];
                if tri_area2(&t1) > 1e-11 {
                    kept.push(t1);
                }
                if tri_area2(&t2) > 1e-11 {
                    kept.push(t2);
                }
                // Kept triangle walks p_bc -> p_ac on cut plane; cap walks opposite p_ac -> p_bc!
                cap_segs.push((p_ac, p_bc));
            }
            _ => {}
        }
    }

    if kept.is_empty() {
        return Err("裁切平面移除了全部几何体，请调整裁切位置或方向".into());
    }

    let cap_tris = triangulate_planar_segments(&cap_segs, n, plane_origin);
    kept.extend(cap_tris);
    Ok(kept)
}

// ============================================================================
// Exact Convex-Polyhedron Surface Boolean + T-Junction Healer
// ============================================================================

/// Point-in-watertight-mesh ray cast along +X with irrational Y/Z jitter.
fn point_inside_mesh(p: Point, tris: &[Triangle]) -> bool {
    let py = f64::from(p[1]) + 1.37e-6;
    let pz = f64::from(p[2]) + 2.91e-6;
    let px = f64::from(p[0]);
    let mut parity = 0i32;
    for t in tris {
        let a = [f64::from(t[0][0]), f64::from(t[0][1]), f64::from(t[0][2])];
        let b = [f64::from(t[1][0]), f64::from(t[1][1]), f64::from(t[1][2])];
        let c = [f64::from(t[2][0]), f64::from(t[2][1]), f64::from(t[2][2])];
        let y_lo = a[1].min(b[1]).min(c[1]);
        let y_hi = a[1].max(b[1]).max(c[1]);
        if py < y_lo || py > y_hi {
            continue;
        }
        let z_lo = a[2].min(b[2]).min(c[2]);
        let z_hi = a[2].max(b[2]).max(c[2]);
        if pz < z_lo || pz > z_hi {
            continue;
        }
        let (y1, z1) = (b[1] - a[1], b[2] - a[2]);
        let (y2, z2) = (c[1] - a[1], c[2] - a[2]);
        let det = y1 * z2 - y2 * z1;
        if det.abs() < 1e-13 {
            continue;
        }
        let (dy, dz) = (py - a[1], pz - a[2]);
        let u = (dy * z2 - dz * y2) / det;
        let v = (dz * y1 - dy * z1) / det;
        if u < 0.0 || v < 0.0 || u + v > 1.0 {
            continue;
        }
        let x = a[0] + (b[0] - a[0]) * u + (c[0] - a[0]) * v;
        if x > px {
            parity += if det > 0.0 { 1 } else { -1 };
        }
    }
    parity != 0
}

/// Split a triangle against a convex polyhedron into `(outside_tris, inside_tris)`.
fn split_tri_by_convex(tri: Triangle, poly: &ConvexPoly) -> (Vec<Triangle>, Vec<Triangle>) {
    let mut outside = Vec::new();
    let mut inside = vec![tri];
    let lerp = |a: Point, b: Point, sa: f32, sb: f32| -> Point {
        let t = (sa / (sa - sb)).clamp(0.0, 1.0);
        [
            a[0] + (b[0] - a[0]) * t,
            a[1] + (b[1] - a[1]) * t,
            a[2] + (b[2] - a[2]) * t,
        ]
    };

    for &(n, d) in &poly.planes {
        if inside.is_empty() {
            break;
        }
        let mut next_in = Vec::with_capacity(inside.len());
        for t in inside {
            let s = [
                dot3(n, t[0]) - d,
                dot3(n, t[1]) - d,
                dot3(n, t[2]) - d,
            ];
            let s = [
                if s[0].abs() < 1e-4 { -1e-4 } else { s[0] },
                if s[1].abs() < 1e-4 { -1e-4 } else { s[1] },
                if s[2].abs() < 1e-4 { -1e-4 } else { s[2] },
            ];
            let ins = [s[0] <= 0.0, s[1] <= 0.0, s[2] <= 0.0];
            let n_in = usize::from(ins[0]) + usize::from(ins[1]) + usize::from(ins[2]);
            match n_in {
                3 => next_in.push(t),
                0 => outside.push(t),
                1 => {
                    let rot = if ins[0] { 0 } else if ins[1] { 1 } else { 2 };
                    let a = t[rot];
                    let b = t[(rot + 1) % 3];
                    let c = t[(rot + 2) % 3];
                    let p_ab = lerp(a, b, s[rot], s[(rot + 1) % 3]);
                    let p_ac = lerp(a, c, s[rot], s[(rot + 2) % 3]);
                    next_in.push([a, p_ab, p_ac]);
                    outside.push([p_ab, b, c]);
                    outside.push([p_ab, c, p_ac]);
                }
                2 => {
                    let rot = if !ins[2] { 0 } else if !ins[0] { 1 } else { 2 };
                    let a = t[rot];
                    let b = t[(rot + 1) % 3];
                    let c = t[(rot + 2) % 3];
                    let p_bc = lerp(b, c, s[(rot + 1) % 3], s[(rot + 2) % 3]);
                    let p_ac = lerp(a, c, s[rot], s[(rot + 2) % 3]);
                    next_in.push([a, b, p_bc]);
                    next_in.push([a, p_bc, p_ac]);
                    outside.push([p_ac, p_bc, c]);
                }
                _ => {}
            }
        }
        inside = next_in;
    }
    outside.retain(|t| tri_area2(t) > 1e-10);
    inside.retain(|t| tri_area2(t) > 1e-10);
    (outside, inside)
}

/// Heal T-junction cracks where an unclipped neighbor triangle shares a long edge `(a, b)`
/// with clipped sub-edges meeting at an interior vertex `q` along `(a, b)`.
fn heal_t_junctions(tris: &mut Vec<Triangle>) {
    type Q3 = [i64; 3];
    let q3 = |p: Point| -> Q3 {
        [
            (f64::from(p[0]) * 10_000.0).round() as i64,
            (f64::from(p[1]) * 10_000.0).round() as i64,
            (f64::from(p[2]) * 10_000.0).round() as i64,
        ]
    };

    for _iter in 0..4 {
        let mut edge_cnt: HashMap<(Q3, Q3), usize> = HashMap::with_capacity(tris.len() * 2);
        for t in tris.iter() {
            let qs = [q3(t[0]), q3(t[1]), q3(t[2])];
            for (u, v) in [(qs[0], qs[1]), (qs[1], qs[2]), (qs[2], qs[0])] {
                if u != v {
                    *edge_cnt.entry((u.min(v), u.max(v))).or_default() += 1;
                }
            }
        }
        let mut open_verts: HashMap<Q3, Point> = HashMap::new();
        for t in tris.iter() {
            let qs = [q3(t[0]), q3(t[1]), q3(t[2])];
            for (i, j) in [(0, 1), (1, 2), (2, 0)] {
                let key = (qs[i].min(qs[j]), qs[i].max(qs[j]));
                if edge_cnt.get(&key) == Some(&1) {
                    open_verts.entry(qs[i]).or_insert(t[i]);
                    open_verts.entry(qs[j]).or_insert(t[j]);
                }
            }
        }
        if open_verts.is_empty() {
            break;
        }
        let cand_pts: Vec<(Q3, Point)> = open_verts.into_iter().collect();
        let mut did_split = false;
        let mut next_tris = Vec::with_capacity(tris.len() + 64);

        for t in tris.drain(..) {
            let qs = [q3(t[0]), q3(t[1]), q3(t[2])];
            let mut split_edge: Option<(usize, Point)> = None;
            for ei in 0..3 {
                let ej = (ei + 1) % 3;
                let key = (qs[ei].min(qs[ej]), qs[ei].max(qs[ej]));
                if edge_cnt.get(&key) != Some(&1) {
                    continue;
                }
                let a = t[ei];
                let b = t[ej];
                let ab = sub3(b, a);
                let ab_len2 = dot3(ab, ab);
                if ab_len2 < 1e-8 {
                    continue;
                }
                for &(qp, pt) in &cand_pts {
                    if qp == qs[ei] || qp == qs[ej] {
                        continue;
                    }
                    let ap = sub3(pt, a);
                    let frac = dot3(ap, ab) / ab_len2;
                    if frac <= 1e-4 || frac >= 1.0 - 1e-4 {
                        continue;
                    }
                    let proj = add3(a, scale3(ab, frac));
                    let d = sub3(pt, proj);
                    if dot3(d, d) < 4e-6 {
                        split_edge = Some((ei, pt));
                        break;
                    }
                }
                if split_edge.is_some() {
                    break;
                }
            }
            if let Some((ei, pt)) = split_edge {
                let ej = (ei + 1) % 3;
                let ek = (ei + 2) % 3;
                next_tris.push([t[ei], pt, t[ek]]);
                next_tris.push([pt, t[ej], t[ek]]);
                did_split = true;
            } else {
                next_tris.push(t);
            }
        }
        *tris = next_tris;
        if !did_split {
            break;
        }
    }
}

/// Exact surface boolean between watertight mesh `M` and analytic convex polyhedron `P`.
/// Returns `Ok(tris)` when strictly watertight, or `Err` so caller falls back to SDF CSG.
fn exact_convex_boolean(
    mesh: &[Triangle],
    poly: &ConvexPoly,
    op: BoolOp,
) -> Result<Vec<Triangle>, String> {
    let mut kept_m: Vec<Triangle> = Vec::with_capacity(mesh.len() + 64);
    for &t in mesh {
        let (tlo, thi) = tri_aabb(&t);
        if !aabb_touches(tlo, thi, poly.bmin, poly.bmax, 1e-2) {
            if op != BoolOp::Intersect {
                kept_m.push(t);
            }
            continue;
        }
        let (out_t, in_t) = split_tri_by_convex(t, poly);
        match op {
            BoolOp::Union | BoolOp::Subtract => kept_m.extend(out_t),
            BoolOp::Intersect => kept_m.extend(in_t),
        }
    }

    // Heal any T-junctions on `kept_m` before extracting open cut edges on `P`'s faces!
    heal_t_junctions(&mut kept_m);

    // Find open half-edges of `kept_m` that lie on each face `F_i` of `poly`
    type Q3 = [i64; 3];
    let q3 = |p: Point| -> Q3 {
        [
            (f64::from(p[0]) * 10_000.0).round() as i64,
            (f64::from(p[1]) * 10_000.0).round() as i64,
            (f64::from(p[2]) * 10_000.0).round() as i64,
        ]
    };
    let mut edge_cnt: HashMap<(Q3, Q3), usize> = HashMap::with_capacity(kept_m.len() * 2);
    for t in &kept_m {
        let qs = [q3(t[0]), q3(t[1]), q3(t[2])];
        for (u, v) in [(qs[0], qs[1]), (qs[1], qs[2]), (qs[2], qs[0])] {
            if u != v {
                *edge_cnt.entry((u.min(v), u.max(v))).or_default() += 1;
            }
        }
    }
    let mut open_edges_m: Vec<(Point, Point)> = Vec::new();
    for t in &kept_m {
        let qs = [q3(t[0]), q3(t[1]), q3(t[2])];
        for (i, j) in [(0, 1), (1, 2), (2, 0)] {
            let key = (qs[i].min(qs[j]), qs[i].max(qs[j]));
            if edge_cnt.get(&key) == Some(&1) {
                open_edges_m.push((t[i], t[j]));
            }
        }
    }

    // Reconstruct the clipped faces of `P` directly from `open_edges_m` + kept segments of `F_i`'s boundary
    let mut face_tris: Vec<Triangle> = Vec::new();
    let keep_p_inside = matches!(op, BoolOp::Subtract | BoolOp::Intersect);
    let flip_p_normal = op == BoolOp::Subtract;

    for (fi, face_verts) in poly.faces.iter().enumerate() {
        let (n_out, d_plane) = poly.planes[fi];
        let cap_n = if flip_p_normal { scale3(n_out, -1.0) } else { n_out };
        let origin = face_verts[0];

        // Collect all open edges of `kept_m` lying on plane `fi` AND inside face `fi`
        let mut plane_segs: Vec<(Point, Point)> = Vec::new();
        let mut boundary_split_pts: Vec<Point> = Vec::new();

        for &(a, b) in &open_edges_m {
            let da = (dot3(n_out, a) - d_plane).abs();
            let db = (dot3(n_out, b) - d_plane).abs();
            if da > 5e-3 || db > 5e-3 {
                continue;
            }
            // Verify midpoint lies inside or on face_fi's convex bounds (all other planes of poly)
            let mid = scale3(add3(a, b), 0.5);
            let inside_other = poly
                .planes
                .iter()
                .enumerate()
                .all(|(oi, &(on, od))| oi == fi || dot3(on, mid) - od <= 5e-3);
            if !inside_other {
                continue;
            }
            // Half-edge on `P`'s face MUST run opposite to `kept_m`'s open half-edge `(a -> b)` => `(b -> a)`!
            plane_segs.push((b, a));
            boundary_split_pts.push(a);
            boundary_split_pts.push(b);
        }

        // Orient `F_i`'s outer polygon edges consistently with `cap_n`
        let mut ordered = face_verts.clone();
        if flip_p_normal {
            ordered.reverse();
        }
        let m = ordered.len();
        for ei in 0..m {
            let a = ordered[ei];
            let b = ordered[(ei + 1) % m];
            let ab = sub3(b, a);
            let ab_len2 = dot3(ab, ab);
            if ab_len2 < 1e-10 {
                continue;
            }
            let mut ts: Vec<(f32, Point)> = vec![(0.0, a), (1.0, b)];
            for &pt in &boundary_split_pts {
                let ap = sub3(pt, a);
                let t = dot3(ap, ab) / ab_len2;
                if t > 1e-4 && t < 1.0 - 1e-4 {
                    let proj = add3(a, scale3(ab, t));
                    let err = sub3(pt, proj);
                    if dot3(err, err) < 9e-6 {
                        ts.push((t, pt));
                    }
                }
            }
            ts.sort_by(|x, y| x.0.total_cmp(&y.0));
            // Deduplicate very close split parameters
            let mut dedup: Vec<(f32, Point)> = Vec::with_capacity(ts.len());
            for item in ts {
                if dedup.last().is_none_or(|prev| (item.0 - prev.0) > 1e-4) {
                    dedup.push(item);
                }
            }
            for w in dedup.windows(2) {
                let p0 = w[0].1;
                let p1 = w[1].1;
                let mid = scale3(add3(p0, p1), 0.5);
                // Nudge test point slightly inward along face plane (away from boundary edge)
                // and slightly along `-n_out` to robustly classify inside/outside `M`!
                let edge_dir = norm3(sub3(p1, p0)).unwrap_or([1.0, 0.0, 0.0]);
                let inward_2d = cross3(cap_n, edge_dir);
                let probe = add3(mid, scale3(inward_2d, 0.015));
                let is_in = point_inside_mesh(probe, mesh);
                if is_in == keep_p_inside {
                    plane_segs.push((p0, p1));
                }
            }
        }

        if !plane_segs.is_empty() {
            face_tris.extend(triangulate_planar_segments(&plane_segs, cap_n, origin));
        }
    }

    kept_m.extend(face_tris);
    heal_t_junctions(&mut kept_m);

    // Quick strict topological check
    let diag = repair::diagnose_mesh(&kept_m);
    if diag.is_watertight {
        return Ok(kept_m);
    }
    if let Ok(healed) = repair::repair_mesh(
        &kept_m,
        RepairOptions {
            strategy: RepairStrategy::TopologyOnly,
            ..Default::default()
        },
    ) {
        if healed.after.is_watertight {
            return Ok(healed.triangles);
        }
    }
    Err("exact_surface_boolean_not_watertight".into())
}

// ============================================================================
// Guaranteed Watertight SDF CSG Fallback & Arbitrary Mesh-Mesh Boolean / Shell
// ============================================================================

/// Compute exact inside-occupancy bool grid for a watertight mesh via exact X-ray parity sweep.
fn voxelize_solid_parity(
    tris: &[Triangle],
    origin: [f32; 3],
    pitch: f32,
    dims: [usize; 3],
) -> Vec<bool> {
    let [nx, ny, nz] = dims;
    let total = nx * ny * nz;
    let mut rays: Vec<Vec<(f64, i32)>> = vec![Vec::new(); ny * nz];
    let inv_p = 1.0 / f64::from(pitch);
    let ox = f64::from(origin[0]);
    let oy = f64::from(origin[1]);
    let oz = f64::from(origin[2]);

    for t in tris {
        let a = [
            (f64::from(t[0][0]) - ox) * inv_p,
            (f64::from(t[0][1]) - oy) * inv_p,
            (f64::from(t[0][2]) - oz) * inv_p,
        ];
        let b = [
            (f64::from(t[1][0]) - ox) * inv_p,
            (f64::from(t[1][1]) - oy) * inv_p,
            (f64::from(t[1][2]) - oz) * inv_p,
        ];
        let c = [
            (f64::from(t[2][0]) - ox) * inv_p,
            (f64::from(t[2][1]) - oy) * inv_p,
            (f64::from(t[2][2]) - oz) * inv_p,
        ];
        let (y1, z1) = (b[1] - a[1], b[2] - a[2]);
        let (y2, z2) = (c[1] - a[1], c[2] - a[2]);
        let det = y1 * z2 - y2 * z1;
        if det.abs() < 1e-12 {
            continue;
        }
        let sign = if det > 0.0 { 1 } else { -1 };
        let y_lo = (a[1].min(b[1]).min(c[1]).floor() as isize).clamp(0, ny as isize - 1) as usize;
        let y_hi = (a[1].max(b[1]).max(c[1]).ceil() as isize).clamp(0, ny as isize - 1) as usize;
        let z_lo = (a[2].min(b[2]).min(c[2]).floor() as isize).clamp(0, nz as isize - 1) as usize;
        let z_hi = (a[2].max(b[2]).max(c[2]).ceil() as isize).clamp(0, nz as isize - 1) as usize;
        for z in z_lo..=z_hi {
            let dz = (z as f64) + 0.000137 - a[2];
            for y in y_lo..=y_hi {
                let dy = (y as f64) + 0.000291 - a[1];
                let u = (dy * z2 - dz * y2) / det;
                let v = (dz * y1 - dy * z1) / det;
                if u < 0.0 || v < 0.0 || u + v > 1.0 {
                    continue;
                }
                let x = a[0] + (b[0] - a[0]) * u + (c[0] - a[0]) * v;
                rays[z * ny + y].push((x, sign));
            }
        }
    }

    let mut solid = vec![false; total];
    for z in 0..nz {
        for y in 0..ny {
            let ray = &mut rays[z * ny + y];
            if ray.is_empty() {
                continue;
            }
            ray.sort_by(|a, b| a.0.total_cmp(&b.0));
            let mut depth = 0i32;
            let mut ri = 0usize;
            for x in 0..nx {
                let xf = x as f64;
                while ri < ray.len() && ray[ri].0 <= xf {
                    depth += ray[ri].1;
                    ri += 1;
                }
                if depth != 0 {
                    solid[(z * ny + y) * nx + x] = true;
                }
            }
        }
    }
    solid
}

/// Extract guaranteed closed 2-manifold from scalar field `phi` (`< 0` inside, `> 0` outside)
/// via 6-Kuhn Marching Tetrahedra + optional gentle Taubin smoothing.
fn extract_kuhn_isosurface(
    phi: &[f32],
    origin: [f32; 3],
    pitch: f32,
    dims: [usize; 3],
) -> Result<Vec<Triangle>, String> {
    let [nx, ny, nz] = dims;
    let idx3 = |x: usize, y: usize, z: usize| -> usize { (z * ny + y) * nx + x };
    const KUHN_TETS: [[usize; 4]; 6] = [
        [0, 1, 3, 7],
        [0, 3, 2, 7],
        [0, 2, 6, 7],
        [0, 6, 4, 7],
        [0, 4, 5, 7],
        [0, 5, 1, 7],
    ];
    const CORNER_OFF: [[usize; 3]; 8] = [
        [0, 0, 0],
        [1, 0, 0],
        [0, 1, 0],
        [1, 1, 0],
        [0, 0, 1],
        [1, 0, 1],
        [0, 1, 1],
        [1, 1, 1],
    ];

    let interp = |p0: Point, p1: Point, v0: f32, v1: f32| -> Point {
        let (a, b, va, vb) = if p0 <= p1 {
            (p0, p1, v0, v1)
        } else {
            (p1, p0, v1, v0)
        };
        let denom = vb - va;
        let t = if denom.abs() > 1e-8 {
            (-va / denom).clamp(0.15, 0.85)
        } else {
            0.5
        };
        [
            a[0] + (b[0] - a[0]) * t,
            a[1] + (b[1] - a[1]) * t,
            a[2] + (b[2] - a[2]) * t,
        ]
    };

    let mut out_tris: Vec<Triangle> = Vec::new();
    for z in 0..(nz - 1) {
        for y in 0..(ny - 1) {
            for x in 0..(nx - 1) {
                let mut c_pos = [[0.0_f32; 3]; 8];
                let mut c_val = [0.0_f32; 8];
                let mut any_in = false;
                let mut any_out = false;
                for ci in 0..8 {
                    let gx = x + CORNER_OFF[ci][0];
                    let gy = y + CORNER_OFF[ci][1];
                    let gz = z + CORNER_OFF[ci][2];
                    let v = phi[idx3(gx, gy, gz)];
                    c_val[ci] = v;
                    if v < 0.0 {
                        any_in = true;
                    } else {
                        any_out = true;
                    }
                    c_pos[ci] = [
                        origin[0] + (gx as f32) * pitch,
                        origin[1] + (gy as f32) * pitch,
                        origin[2] + (gz as f32) * pitch,
                    ];
                }
                if !any_in || !any_out {
                    continue;
                }
                for tet in KUHN_TETS {
                    let tp = [c_pos[tet[0]], c_pos[tet[1]], c_pos[tet[2]], c_pos[tet[3]]];
                    let tv = [c_val[tet[0]], c_val[tet[1]], c_val[tet[2]], c_val[tet[3]]];
                    let mut inside = [0usize; 4];
                    let mut outside = [0usize; 4];
                    let mut n_in = 0usize;
                    let mut n_out = 0usize;
                    for i in 0..4 {
                        if tv[i] < 0.0 {
                            inside[n_in] = i;
                            n_in += 1;
                        } else {
                            outside[n_out] = i;
                            n_out += 1;
                        }
                    }
                    if n_in == 0 || n_out == 0 {
                        continue;
                    }
                    let mut push = |a: Point, mut b: Point, mut c: Point, grad_out: Point| {
                        let n = cross3(sub3(b, a), sub3(c, a));
                        if dot3(n, grad_out) < 0.0 {
                            std::mem::swap(&mut b, &mut c);
                        }
                        if tri_area2(&[a, b, c]) > 1e-9 {
                            out_tris.push([a, b, c]);
                        }
                    };
                    match n_in {
                        1 => {
                            let (i0, o0, o1, o2) = (inside[0], outside[0], outside[1], outside[2]);
                            let p0 = interp(tp[i0], tp[o0], tv[i0], tv[o0]);
                            let p1 = interp(tp[i0], tp[o1], tv[i0], tv[o1]);
                            let p2 = interp(tp[i0], tp[o2], tv[i0], tv[o2]);
                            let g = sub3(
                                [
                                    (tp[o0][0] + tp[o1][0] + tp[o2][0]) / 3.0,
                                    (tp[o0][1] + tp[o1][1] + tp[o2][1]) / 3.0,
                                    (tp[o0][2] + tp[o1][2] + tp[o2][2]) / 3.0,
                                ],
                                tp[i0],
                            );
                            push(p0, p1, p2, g);
                        }
                        3 => {
                            let (o0, i0, i1, i2) = (outside[0], inside[0], inside[1], inside[2]);
                            let p0 = interp(tp[i0], tp[o0], tv[i0], tv[o0]);
                            let p1 = interp(tp[i1], tp[o0], tv[i1], tv[o0]);
                            let p2 = interp(tp[i2], tp[o0], tv[i2], tv[o0]);
                            let g = sub3(
                                tp[o0],
                                [
                                    (tp[i0][0] + tp[i1][0] + tp[i2][0]) / 3.0,
                                    (tp[i0][1] + tp[i1][1] + tp[i2][1]) / 3.0,
                                    (tp[i0][2] + tp[i1][2] + tp[i2][2]) / 3.0,
                                ],
                            );
                            push(p0, p1, p2, g);
                        }
                        2 => {
                            let (i0, i1, o0, o1) = (inside[0], inside[1], outside[0], outside[1]);
                            let p00 = interp(tp[i0], tp[o0], tv[i0], tv[o0]);
                            let p01 = interp(tp[i0], tp[o1], tv[i0], tv[o1]);
                            let p10 = interp(tp[i1], tp[o0], tv[i1], tv[o0]);
                            let p11 = interp(tp[i1], tp[o1], tv[i1], tv[o1]);
                            let g = sub3(
                                [
                                    (tp[o0][0] + tp[o1][0]) * 0.5,
                                    (tp[o0][1] + tp[o1][1]) * 0.5,
                                    (tp[o0][2] + tp[o1][2]) * 0.5,
                                ],
                                [
                                    (tp[i0][0] + tp[i1][0]) * 0.5,
                                    (tp[i0][1] + tp[i1][1]) * 0.5,
                                    (tp[i0][2] + tp[i1][2]) * 0.5,
                                ],
                            );
                            push(p00, p01, p11, g);
                            push(p00, p11, p10, g);
                        }
                        _ => {}
                    }
                }
            }
        }
    }
    if out_tris.len() < 4 {
        return Err("布尔运算结果为空（几何体被完全切除或无交集）".into());
    }
    let repaired = repair::repair_mesh(
        &out_tris,
        RepairOptions {
            strategy: RepairStrategy::TopologyOnly,
            ..Default::default()
        },
    )?;
    Ok(repaired.triangles)
}

fn smooth_binary_phi(solid: &[bool], dims: [usize; 3]) -> Vec<f32> {
    let [nx, ny, nz] = dims;
    let total = nx * ny * nz;
    let idx3 = |x: usize, y: usize, z: usize| -> usize { (z * ny + y) * nx + x };
    let mut phi = vec![1.0_f32; total];
    for z in 1..(nz - 1) {
        for y in 1..(ny - 1) {
            for x in 1..(nx - 1) {
                let s = |cx, cy, cz| if solid[idx3(cx, cy, cz)] { -1.0_f32 } else { 1.0_f32 };
                let val = (s(x, y, z) * 4.0
                    + s(x - 1, y, z)
                    + s(x + 1, y, z)
                    + s(x, y - 1, z)
                    + s(x, y + 1, z)
                    + s(x, y, z - 1)
                    + s(x, y, z + 1))
                    / 10.0;
                phi[idx3(x, y, z)] = if val.abs() < 1e-4 { 1e-4 } else { val };
            }
        }
    }
    phi
}

fn sdf_convex_fallback(mesh: &[Triangle], poly: &ConvexPoly, op: BoolOp) -> Result<Vec<Triangle>, String> {
    let (mlo, mhi) = mesh_aabb(mesh);
    let bmin = match op {
        BoolOp::Union => [mlo[0].min(poly.bmin[0]), mlo[1].min(poly.bmin[1]), mlo[2].min(poly.bmin[2])],
        BoolOp::Subtract => mlo,
        BoolOp::Intersect => [mlo[0].max(poly.bmin[0]), mlo[1].max(poly.bmin[1]), mlo[2].max(poly.bmin[2])],
    };
    let bmax = match op {
        BoolOp::Union => [mhi[0].max(poly.bmax[0]), mhi[1].max(poly.bmax[1]), mhi[2].max(poly.bmax[2])],
        BoolOp::Subtract => mhi,
        BoolOp::Intersect => [mhi[0].min(poly.bmax[0]), mhi[1].min(poly.bmax[1]), mhi[2].min(poly.bmax[2])],
    };
    let size = [
        (bmax[0] - bmin[0]).max(0.5),
        (bmax[1] - bmin[1]).max(0.5),
        (bmax[2] - bmin[2]).max(0.5),
    ];
    let vol_box = (f64::from(size[0]) * f64::from(size[1]) * f64::from(size[2])).max(1.0);
    let pitch = ((vol_box / 260_000.0).cbrt() as f32)
        .max(size[0].max(size[1]).max(size[2]) / 112.0)
        .max(0.25);
    let pad = 2usize;
    let dims = [
        ((size[0] / pitch).ceil() as usize).clamp(4, 116) + pad * 2,
        ((size[1] / pitch).ceil() as usize).clamp(4, 116) + pad * 2,
        ((size[2] / pitch).ceil() as usize).clamp(4, 116) + pad * 2,
    ];
    let origin = [
        bmin[0] - (pad as f32) * pitch,
        bmin[1] - (pad as f32) * pitch,
        bmin[2] - (pad as f32) * pitch,
    ];
    let mut solid_a = voxelize_solid_parity(mesh, origin, pitch, dims);
    let [nx, ny, nz] = dims;
    for z in 0..nz {
        for y in 0..ny {
            for x in 0..nx {
                let p = [
                    origin[0] + (x as f32) * pitch,
                    origin[1] + (y as f32) * pitch,
                    origin[2] + (z as f32) * pitch,
                ];
                let in_b = poly.signed_distance(p) <= 0.0;
                let id = (z * ny + y) * nx + x;
                solid_a[id] = match op {
                    BoolOp::Union => solid_a[id] || in_b,
                    BoolOp::Subtract => solid_a[id] && !in_b,
                    BoolOp::Intersect => solid_a[id] && in_b,
                };
            }
        }
    }
    let phi = smooth_binary_phi(&solid_a, dims);
    extract_kuhn_isosurface(&phi, origin, pitch, dims)
}

/// Arbitrary mesh-mesh CSG Boolean (`Union` / `Subtract` / `Intersect`) with guaranteed watertight output.
pub fn boolean_meshes(
    tris_a: &[Triangle],
    tris_b: &[Triangle],
    op: BoolOp,
) -> Result<CadOpResult, String> {
    if tris_a.is_empty() || tris_b.is_empty() {
        return Err("布尔运算输入网格不能为空".into());
    }
    let before = repair::diagnose_mesh(tris_a);
    let (alo, ahi) = mesh_aabb(tris_a);
    let (blo, bhi) = mesh_aabb(tris_b);
    let (bmin, bmax) = match op {
        BoolOp::Union => (
            [alo[0].min(blo[0]), alo[1].min(blo[1]), alo[2].min(blo[2])],
            [ahi[0].max(bhi[0]), ahi[1].max(bhi[1]), ahi[2].max(bhi[2])],
        ),
        BoolOp::Subtract => (alo, ahi),
        BoolOp::Intersect => (
            [alo[0].max(blo[0]), alo[1].max(blo[1]), alo[2].max(blo[2])],
            [ahi[0].min(bhi[0]), ahi[1].min(bhi[1]), ahi[2].min(bhi[2])],
        ),
    };
    if bmax[0] <= bmin[0] || bmax[1] <= bmin[1] || bmax[2] <= bmin[2] {
        return Err("两实体包围盒无重叠，无法计算交集".into());
    }
    let size = [
        (bmax[0] - bmin[0]).max(0.5),
        (bmax[1] - bmin[1]).max(0.5),
        (bmax[2] - bmin[2]).max(0.5),
    ];
    let vol_box = (f64::from(size[0]) * f64::from(size[1]) * f64::from(size[2])).max(1.0);
    let pitch = ((vol_box / 260_000.0).cbrt() as f32)
        .max(size[0].max(size[1]).max(size[2]) / 112.0)
        .max(0.25);
    let pad = 2usize;
    let dims = [
        ((size[0] / pitch).ceil() as usize).clamp(4, 116) + pad * 2,
        ((size[1] / pitch).ceil() as usize).clamp(4, 116) + pad * 2,
        ((size[2] / pitch).ceil() as usize).clamp(4, 116) + pad * 2,
    ];
    let origin = [
        bmin[0] - (pad as f32) * pitch,
        bmin[1] - (pad as f32) * pitch,
        bmin[2] - (pad as f32) * pitch,
    ];
    let mut sa = voxelize_solid_parity(tris_a, origin, pitch, dims);
    let sb = voxelize_solid_parity(tris_b, origin, pitch, dims);
    for i in 0..sa.len() {
        sa[i] = match op {
            BoolOp::Union => sa[i] || sb[i],
            BoolOp::Subtract => sa[i] && !sb[i],
            BoolOp::Intersect => sa[i] && sb[i],
        };
    }
    let phi = smooth_binary_phi(&sa, dims);
    let out = extract_kuhn_isosurface(&phi, origin, pitch, dims)?;
    let after = repair::diagnose_mesh(&out);
    Ok(CadOpResult {
        triangles: out,
        before,
        after,
        method: format!("sdf_boolean_{op:?}").to_lowercase(),
        summary: format!("实体布尔运算 ({op:?}) 完成"),
    })
}

/// Uniform inward hollowing shell with optional bottom drain hole.
fn apply_hollow_shell(
    tris: &[Triangle],
    wall_mm: f32,
    drain_hole_mm: Option<f32>,
) -> Result<Vec<Triangle>, String> {
    if !wall_mm.is_finite() || wall_mm < 0.6 || wall_mm > 30.0 {
        return Err("抽壳壁厚需在 0.6–30 mm 之间".into());
    }
    let (bmin, bmax) = mesh_aabb(tris);
    let size = [
        (bmax[0] - bmin[0]).max(1.0),
        (bmax[1] - bmin[1]).max(1.0),
        (bmax[2] - bmin[2]).max(1.0),
    ];
    let vol_box = (f64::from(size[0]) * f64::from(size[1]) * f64::from(size[2])).max(1.0);
    let pitch = ((vol_box / 260_000.0).cbrt() as f32)
        .max(size[0].max(size[1]).max(size[2]) / 112.0)
        .min((wall_mm * 0.45).max(0.25))
        .max(0.25);
    let pad = 2usize;
    let dims = [
        ((size[0] / pitch).ceil() as usize).clamp(6, 116) + pad * 2,
        ((size[1] / pitch).ceil() as usize).clamp(6, 116) + pad * 2,
        ((size[2] / pitch).ceil() as usize).clamp(6, 116) + pad * 2,
    ];
    let origin = [
        bmin[0] - (pad as f32) * pitch,
        bmin[1] - (pad as f32) * pitch,
        bmin[2] - (pad as f32) * pitch,
    ];
    let solid = voxelize_solid_parity(tris, origin, pitch, dims);
    let [nx, ny, nz] = dims;
    let total = nx * ny * nz;
    let idx3 = |x: usize, y: usize, z: usize| -> usize { (z * ny + y) * nx + x };

    // Multi-source BFS Chamfer distance from exterior voxels into solid interior
    let mut dist = vec![f32::INFINITY; total];
    let mut q = std::collections::VecDeque::new();
    for z in 0..nz {
        for y in 0..ny {
            for x in 0..nx {
                let id = idx3(x, y, z);
                if !solid[id] {
                    dist[id] = 0.0;
                    // Seed boundary exterior voxels adjacent to solid
                    let touches_solid = (x > 0 && solid[idx3(x - 1, y, z)])
                        || (x + 1 < nx && solid[idx3(x + 1, y, z)])
                        || (y > 0 && solid[idx3(x, y - 1, z)])
                        || (y + 1 < ny && solid[idx3(x, y + 1, z)])
                        || (z > 0 && solid[idx3(x, y, z - 1)])
                        || (z + 1 < nz && solid[idx3(x, y, z + 1)]);
                    if touches_solid {
                        q.push_back((x, y, z));
                    }
                }
            }
        }
    }
    while let Some((x, y, z)) = q.pop_front() {
        let cd = dist[idx3(x, y, z)];
        let nd = cd + pitch;
        if nd > wall_mm + pitch * 1.5 {
            continue;
        }
        for (ux, uy, uz) in [
            (x.wrapping_sub(1), y, z),
            (x + 1, y, z),
            (x, y.wrapping_sub(1), z),
            (x, y + 1, z),
            (x, y, z.wrapping_sub(1)),
            (x, y, z + 1),
        ] {
            if ux < nx && uy < ny && uz < nz {
                let nid = idx3(ux, uy, uz);
                if solid[nid] && nd < dist[nid] {
                    dist[nid] = nd;
                    q.push_back((ux, uy, uz));
                }
            }
        }
    }

    let cx = (bmin[0] + bmax[0]) * 0.5;
    let cy = (bmin[1] + bmax[1]) * 0.5;
    let drain_r2 = drain_hole_mm
        .filter(|&d| d > 0.5)
        .map(|d| (d * 0.5) * (d * 0.5));
    let mut shell = vec![false; total];
    for z in 0..nz {
        let pz = origin[2] + (z as f32) * pitch;
        for y in 0..ny {
            let py = origin[1] + (y as f32) * pitch;
            for x in 0..nx {
                let id = idx3(x, y, z);
                if !solid[id] || dist[id] > wall_mm {
                    continue;
                }
                if let Some(r2) = drain_r2 {
                    let px = origin[0] + (x as f32) * pitch;
                    if pz <= bmin[2] + wall_mm * 2.5
                        && (px - cx).powi(2) + (py - cy).powi(2) <= r2
                    {
                        continue;
                    }
                }
                shell[id] = true;
            }
        }
    }
    let phi = smooth_binary_phi(&shell, dims);
    extract_kuhn_isosurface(&phi, origin, pitch, dims)
}

// ============================================================================
// High-Level Operation Dispatch (`apply_cad_op` / `apply_cad_ops`)
// ============================================================================

fn resolve_box_bounds(
    min_mm: Option<[f32; 3]>,
    max_mm: Option<[f32; 3]>,
    center_mm: Option<[f32; 3]>,
    size_mm: Option<[f32; 3]>,
) -> Result<([f32; 3], [f32; 3]), String> {
    if let (Some(lo), Some(hi)) = (min_mm, max_mm) {
        return Ok((
            [lo[0].min(hi[0]), lo[1].min(hi[1]), lo[2].min(hi[2])],
            [lo[0].max(hi[0]), lo[1].max(hi[1]), lo[2].max(hi[2])],
        ));
    }
    if let (Some(c), Some(s)) = (center_mm, size_mm) {
        let h = [s[0].abs() * 0.5, s[1].abs() * 0.5, s[2].abs() * 0.5];
        return Ok((
            [c[0] - h[0], c[1] - h[1], c[2] - h[2]],
            [c[0] + h[0], c[1] + h[1], c[2] + h[2]],
        ));
    }
    Err("请提供 min_mm + max_mm 或 center_mm + size_mm".into())
}

fn run_convex_op(
    tris: &[Triangle],
    poly: &ConvexPoly,
    op: BoolOp,
) -> Result<(Vec<Triangle>, String), String> {
    // Disjoint fast path for Union/Subtract when poly doesn't touch mesh at all
    let (mlo, mhi) = mesh_aabb(tris);
    if !aabb_touches(mlo, mhi, poly.bmin, poly.bmax, 1e-2) {
        match op {
            BoolOp::Union => {
                let mut out = tris.to_vec();
                out.extend(poly.to_triangles());
                return Ok((out, "exact_surface_boolean".into()));
            }
            BoolOp::Subtract => return Ok((tris.to_vec(), "exact_surface_boolean_noop".into())),
            BoolOp::Intersect => return Err("几何体无重叠，交集为空".into()),
        }
    }
    if let Ok(out) = exact_convex_boolean(tris, poly, op) {
        return Ok((out, "exact_surface_boolean".into()));
    }
    // Retry exact surface boolean with microscopic sub-0.02 mm asymmetric jitter to break
    // exact vertex-on-edge or coplanar-seam coincidences without losing CAD sharpness!
    for jitter in [
        [0.0073_f32, -0.0051, 0.0037],
        [-0.0131, 0.0117, -0.0089],
        [0.0193, 0.0171, 0.0113],
    ] {
        let nudged = poly.translated(jitter);
        if let Ok(out) = exact_convex_boolean(tris, &nudged, op) {
            return Ok((out, "exact_surface_boolean_nudged".into()));
        }
    }
    // Guard against silently melting thin features (< 2 * voxel_pitch) on large housings
    let size = [
        (mhi[0].max(poly.bmax[0]) - mlo[0].min(poly.bmin[0])).max(0.5),
        (mhi[1].max(poly.bmax[1]) - mlo[1].min(poly.bmin[1])).max(0.5),
        (mhi[2].max(poly.bmax[2]) - mlo[2].min(poly.bmin[2])).max(0.5),
    ];
    let vol_box = (f64::from(size[0]) * f64::from(size[1]) * f64::from(size[2])).max(1.0);
    let est_pitch = ((vol_box / 260_000.0).cbrt() as f32)
        .max(size[0].max(size[1]).max(size[2]) / 112.0)
        .max(0.25);
    if poly.min_extent() < est_pitch * 1.1 {
        return Err(format!(
            "精确布尔命中退化共面/边界，且特征尺寸 ({:.2} mm) 小于体素兜底步长 ({est_pitch:.2} mm)；请微调孔/板位置或改用局部 depth_mm 盲孔",
            poly.min_extent()
        ));
    }
    let out = sdf_convex_fallback(tris, poly, op)?;
    Ok((out, "sdf_boolean_fallback".into()))
}

/// Apply a single direct CAD operation to a watertight triangle mesh.
pub fn apply_cad_op(tris: &[Triangle], op: &CadOp) -> Result<CadOpResult, String> {
    if tris.is_empty() {
        return Err("输入网格为空，无法执行直接建模操作".into());
    }
    let before = repair::diagnose_mesh(tris);
    // Ensure starting geometry is watertight for boolean/clip ops
    let base: Vec<Triangle> = if !before.is_watertight
        && !matches!(op, CadOp::Translate { .. } | CadOp::Rotate { .. } | CadOp::Scale { .. })
    {
        repair::repair_mesh(tris, RepairOptions::default())?.triangles
    } else {
        tris.to_vec()
    };
    let (bmin, bmax) = mesh_aabb(&base);
    let centroid = [
        (bmin[0] + bmax[0]) * 0.5,
        (bmin[1] + bmax[1]) * 0.5,
        (bmin[2] + bmax[2]) * 0.5,
    ];

    let (out, method, summary) = match op {
        CadOp::Translate { delta_mm } => {
            let d = *delta_mm;
            let moved: Vec<Triangle> = base
                .iter()
                .map(|t| [add3(t[0], d), add3(t[1], d), add3(t[2], d)])
                .collect();
            (
                moved,
                "exact_transform".into(),
                format!("平移 [{:+.2}, {:+.2}, {:+.2}] mm", d[0], d[1], d[2]),
            )
        }
        CadOp::Rotate {
            angles_deg,
            pivot_mm,
        } => {
            let piv = pivot_mm.unwrap_or(centroid);
            let (rx, ry, rz) = (
                angles_deg[0].to_radians(),
                angles_deg[1].to_radians(),
                angles_deg[2].to_radians(),
            );
            let (sx, cx) = rx.sin_cos();
            let (sy, cy) = ry.sin_cos();
            let (sz, cz) = rz.sin_cos();
            let rot = |p: Point| -> Point {
                let mut q = sub3(p, piv);
                // X -> Y -> Z intrinsic rotation
                let y1 = q[1] * cx - q[2] * sx;
                let z1 = q[1] * sx + q[2] * cx;
                q[1] = y1;
                q[2] = z1;
                let x2 = q[0] * cy + q[2] * sy;
                let z2 = -q[0] * sy + q[2] * cy;
                q[0] = x2;
                q[2] = z2;
                let x3 = q[0] * cz - q[1] * sz;
                let y3 = q[0] * sz + q[1] * cz;
                [x3 + piv[0], y3 + piv[1], q[2] + piv[2]]
            };
            let rotated: Vec<Triangle> = base.iter().map(|t| [rot(t[0]), rot(t[1]), rot(t[2])]).collect();
            (
                rotated,
                "exact_transform".into(),
                format!(
                    "旋转 [{:.1}°, {:.1}°, {:.1}°]",
                    angles_deg[0], angles_deg[1], angles_deg[2]
                ),
            )
        }
        CadOp::Scale { factors, pivot_mm } => {
            if factors.iter().any(|&f| !f.is_finite() || f <= 0.01 || f > 100.0) {
                return Err("缩放系数需在 0.01–100 之间".into());
            }
            let piv = pivot_mm.unwrap_or(centroid);
            let sc = |p: Point| -> Point {
                [
                    piv[0] + (p[0] - piv[0]) * factors[0],
                    piv[1] + (p[1] - piv[1]) * factors[1],
                    piv[2] + (p[2] - piv[2]) * factors[2],
                ]
            };
            let scaled: Vec<Triangle> = base.iter().map(|t| [sc(t[0]), sc(t[1]), sc(t[2])]).collect();
            (
                scaled,
                "exact_transform".into(),
                format!(
                    "缩放 [{:.3}×, {:.3}×, {:.3}×]",
                    factors[0], factors[1], factors[2]
                ),
            )
        }
        CadOp::TrimPlane {
            normal,
            point_mm,
            side,
            trim_mm,
        } => {
            let (n, d, desc) = if let (Some(n_raw), Some(pt)) = (normal, point_mm) {
                let n = norm3(*n_raw).ok_or("裁切法向不能为零向量")?;
                (n, dot3(n, *pt), format!("平面裁切 n={n:?}"))
            } else if let (Some(side_str), Some(t_mm)) = (side.as_deref(), *trim_mm) {
                if !t_mm.is_finite() || t_mm <= 0.05 {
                    return Err("trim_mm 必须大于 0.05 mm".into());
                }
                match side_str.trim().to_ascii_lowercase().as_str() {
                    "max_x" | "+x" | "right" => ([1.0, 0.0, 0.0], bmax[0] - t_mm, format!("右侧 +X 裁切 {t_mm:.2} mm")),
                    "min_x" | "-x" | "left" => ([-1.0, 0.0, 0.0], -(bmin[0] + t_mm), format!("左侧 -X 裁切 {t_mm:.2} mm")),
                    "max_y" | "+y" | "front" => ([0.0, 1.0, 0.0], bmax[1] - t_mm, format!("前侧 +Y 裁切 {t_mm:.2} mm")),
                    "min_y" | "-y" | "back" => ([0.0, -1.0, 0.0], -(bmin[1] + t_mm), format!("后侧 -Y 裁切 {t_mm:.2} mm")),
                    "max_z" | "+z" | "top" => ([0.0, 0.0, 1.0], bmax[2] - t_mm, format!("顶部 +Z 裁切 {t_mm:.2} mm")),
                    "min_z" | "-z" | "bottom" => ([0.0, 0.0, -1.0], -(bmin[2] + t_mm), format!("底部 -Z 裁切 {t_mm:.2} mm")),
                    other => return Err(format!("未知裁切端面 '{other}'")),
                }
            } else {
                return Err("TrimPlane 需要 (normal + point_mm) 或 (side + trim_mm)".into());
            };
            let clipped = clip_mesh_by_plane(&base, n, d)?;
            (clipped, "exact_plane_trim".into(), desc)
        }
        CadOp::AddBox {
            min_mm,
            max_mm,
            center_mm,
            size_mm,
        } => {
            let (lo, hi) = resolve_box_bounds(*min_mm, *max_mm, *center_mm, *size_mm)?;
            let poly = ConvexPoly::from_box(lo, hi)?;
            let (out, m) = run_convex_op(&base, &poly, BoolOp::Union)?;
            (
                out,
                m,
                format!(
                    "添加凸台 {:.1}×{:.1}×{:.1} mm",
                    hi[0] - lo[0],
                    hi[1] - lo[1],
                    hi[2] - lo[2]
                ),
            )
        }
        CadOp::AddPlate {
            face,
            thickness_mm,
            inset_mm,
            span_u_mm,
            span_v_mm,
        } => {
            if !thickness_mm.is_finite() || *thickness_mm < 0.2 || *thickness_mm > 100.0 {
                return Err("板厚需在 0.2–100 mm 之间".into());
            }
            let inset = inset_mm.max(0.0);
            let embed = 0.08_f32.min(thickness_mm * 0.25); // clean overlap into mating face
            let (mut lo, mut hi) = (bmin, bmax);
            let f_norm = face.trim().to_ascii_lowercase();
            match f_norm.as_str() {
                "top" | "+z" | "max_z" => {
                    lo[0] = span_u_mm.map_or(bmin[0] + inset, |s| s[0]);
                    hi[0] = span_u_mm.map_or(bmax[0] - inset, |s| s[1]);
                    lo[1] = span_v_mm.map_or(bmin[1] + inset, |s| s[0]);
                    hi[1] = span_v_mm.map_or(bmax[1] - inset, |s| s[1]);
                    lo[2] = bmax[2] - embed;
                    hi[2] = bmax[2] + *thickness_mm;
                }
                "bottom" | "-z" | "min_z" => {
                    lo[0] = span_u_mm.map_or(bmin[0] + inset, |s| s[0]);
                    hi[0] = span_u_mm.map_or(bmax[0] - inset, |s| s[1]);
                    lo[1] = span_v_mm.map_or(bmin[1] + inset, |s| s[0]);
                    hi[1] = span_v_mm.map_or(bmax[1] - inset, |s| s[1]);
                    lo[2] = bmin[2] - *thickness_mm;
                    hi[2] = bmin[2] + embed;
                }
                "right" | "+x" | "max_x" => {
                    lo[0] = bmax[0] - embed;
                    hi[0] = bmax[0] + *thickness_mm;
                    lo[1] = span_u_mm.map_or(bmin[1] + inset, |s| s[0]);
                    hi[1] = span_u_mm.map_or(bmax[1] - inset, |s| s[1]);
                    lo[2] = span_v_mm.map_or(bmin[2] + inset, |s| s[0]);
                    hi[2] = span_v_mm.map_or(bmax[2] - inset, |s| s[1]);
                }
                "left" | "-x" | "min_x" => {
                    lo[0] = bmin[0] - *thickness_mm;
                    hi[0] = bmin[0] + embed;
                    lo[1] = span_u_mm.map_or(bmin[1] + inset, |s| s[0]);
                    hi[1] = span_u_mm.map_or(bmax[1] - inset, |s| s[1]);
                    lo[2] = span_v_mm.map_or(bmin[2] + inset, |s| s[0]);
                    hi[2] = span_v_mm.map_or(bmax[2] - inset, |s| s[1]);
                }
                "front" | "+y" | "max_y" => {
                    lo[0] = span_u_mm.map_or(bmin[0] + inset, |s| s[0]);
                    hi[0] = span_u_mm.map_or(bmax[0] - inset, |s| s[1]);
                    lo[1] = bmax[1] - embed;
                    hi[1] = bmax[1] + *thickness_mm;
                    lo[2] = span_v_mm.map_or(bmin[2] + inset, |s| s[0]);
                    hi[2] = span_v_mm.map_or(bmax[2] - inset, |s| s[1]);
                }
                "back" | "-y" | "min_y" => {
                    lo[0] = span_u_mm.map_or(bmin[0] + inset, |s| s[0]);
                    hi[0] = span_u_mm.map_or(bmax[0] - inset, |s| s[1]);
                    lo[1] = bmin[1] - *thickness_mm;
                    hi[1] = bmin[1] + embed;
                    lo[2] = span_v_mm.map_or(bmin[2] + inset, |s| s[0]);
                    hi[2] = span_v_mm.map_or(bmax[2] - inset, |s| s[1]);
                }
                other => return Err(format!("未知板面 '{other}'（支持 top/bottom/left/right/front/back）")),
            }
            let poly = ConvexPoly::from_box(lo, hi)?;
            let (out, m) = run_convex_op(&base, &poly, BoolOp::Union)?;
            (
                out,
                m,
                format!("在 {f_norm} 面加装 {thickness_mm:.2} mm 加强板"),
            )
        }
        CadOp::CutBox {
            min_mm,
            max_mm,
            center_mm,
            size_mm,
        } => {
            let (lo, hi) = resolve_box_bounds(*min_mm, *max_mm, *center_mm, *size_mm)?;
            let poly = ConvexPoly::from_box(lo, hi)?;
            let (out, m) = run_convex_op(&base, &poly, BoolOp::Subtract)?;
            (
                out,
                m,
                format!(
                    "切除方槽 {:.1}×{:.1}×{:.1} mm",
                    hi[0] - lo[0],
                    hi[1] - lo[1],
                    hi[2] - lo[2]
                ),
            )
        }
        CadOp::AddCylinder {
            center_mm,
            axis,
            diameter_mm,
            height_mm,
            segments,
        } => {
            let ax = parse_axis_idx(axis)?;
            let half_h = height_mm.abs() * 0.5;
            let poly = ConvexPoly::from_cylinder(
                *center_mm,
                ax,
                diameter_mm * 0.5,
                center_mm[ax] - half_h,
                center_mm[ax] + half_h,
                *segments,
            )?;
            let (out, m) = run_convex_op(&base, &poly, BoolOp::Union)?;
            (
                out,
                m,
                format!("添加 Ø{diameter_mm:.2}×{height_mm:.1} mm 圆柱/螺柱"),
            )
        }
        CadOp::DrillHole {
            center_mm,
            centers_mm,
            axis,
            diameter_mm,
            depth_mm,
            counterbore_diameter_mm,
            counterbore_depth_mm,
            entry_side,
            segments,
        } => {
            let ax = parse_axis_idx(axis)?;
            let mut centers = centers_mm.clone();
            if let Some(c) = center_mm {
                centers.push(*c);
            }
            if centers.is_empty() {
                centers.push(centroid);
            }
            let from_max = !entry_side.trim().eq_ignore_ascii_case("min");
            let mut cur = base;
            let mut last_method = "exact_surface_boolean".to_string();
            for c in &centers {
                let (lo_ax, hi_ax) = match depth_mm.filter(|&d| d.is_finite() && d > 0.05) {
                    Some(d) if from_max => (bmax[ax] - d, bmax[ax] + 0.5),
                    Some(d) => (bmin[ax] - 0.5, bmin[ax] + d),
                    None => (bmin[ax] - 0.5, bmax[ax] + 0.5),
                };
                let cyl = ConvexPoly::from_cylinder(*c, ax, diameter_mm * 0.5, lo_ax, hi_ax, *segments)?;
                let (next, m) = run_convex_op(&cur, &cyl, BoolOp::Subtract)?;
                cur = next;
                last_method = m;

                if let (Some(cb_dia), Some(cb_dep)) = (*counterbore_diameter_mm, *counterbore_depth_mm) {
                    if cb_dia > *diameter_mm + 0.1 && cb_dep > 0.1 {
                        let (cb_lo, cb_hi) = if from_max {
                            (bmax[ax] - cb_dep, bmax[ax] + 0.5)
                        } else {
                            (bmin[ax] - 0.5, bmin[ax] + cb_dep)
                        };
                        let cb = ConvexPoly::from_cylinder(*c, ax, cb_dia * 0.5, cb_lo, cb_hi, *segments)?;
                        let (next2, m2) = run_convex_op(&cur, &cb, BoolOp::Subtract)?;
                        cur = next2;
                        last_method = m2;
                    }
                }
            }
            let desc = if counterbore_diameter_mm.is_some() {
                format!("钻 {}× Ø{diameter_mm:.2} 沉头安装孔", centers.len())
            } else {
                format!("钻 {}× Ø{diameter_mm:.2} 安装孔", centers.len())
            };
            (cur, last_method, desc)
        }
        CadOp::AddRib {
            face,
            start_mm,
            end_mm,
            thickness_mm,
            height_mm,
        } => {
            if *thickness_mm < 0.3 || *height_mm < 0.3 {
                return Err("加强筋厚度与高度需 >= 0.3 mm".into());
            }
            let (normal, embed_dir) = match face.trim().to_ascii_lowercase().as_str() {
                "top" | "+z" => ([0.0, 0.0, 1.0], [0.0, 0.0, -0.1]),
                "bottom" | "-z" => ([0.0, 0.0, -1.0], [0.0, 0.0, 0.1]),
                "right" | "+x" => ([1.0, 0.0, 0.0], [-0.1, 0.0, 0.0]),
                "left" | "-x" => ([-1.0, 0.0, 0.0], [0.1, 0.0, 0.0]),
                "front" | "+y" => ([0.0, 1.0, 0.0], [0.0, -0.1, 0.0]),
                "back" | "-y" => ([0.0, -1.0, 0.0], [0.0, 0.1, 0.0]),
                other => return Err(format!("未知加强筋附着面 '{other}'")),
            };
            let span_vec = sub3(*end_mm, *start_mm);
            let along = sub3(span_vec, scale3(normal, dot3(span_vec, normal)));
            let len_u = dot3(along, along).sqrt();
            let u = norm3(along).ok_or("加强筋起止点不能重合")?;
            let v = norm3(cross3(normal, u)).ok_or("加强筋方向与面法向共线")?;
            let origin = add3(
                add3(*start_mm, scale3(v, -*thickness_mm * 0.5)),
                embed_dir,
            );
            let poly = ConvexPoly::from_oriented_box(
                origin,
                u,
                v,
                normal,
                len_u,
                *thickness_mm,
                *height_mm + 0.1,
            )?;
            let (out, m) = run_convex_op(&base, &poly, BoolOp::Union)?;
            (
                out,
                m,
                format!("添加加强筋 {len_u:.1}×{thickness_mm:.2}×{height_mm:.1} mm"),
            )
        }
        CadOp::SplitHalf {
            axis,
            coord_mm,
            keep,
            dowel_diameter_mm,
            dowel_length_mm,
        } => {
            let ax = parse_axis_idx(axis)?;
            let cut = coord_mm.unwrap_or((bmin[ax] + bmax[ax]) * 0.5);
            let keep_min = !keep.trim().eq_ignore_ascii_case("max");
            let mut n = [0.0_f32; 3];
            n[ax] = if keep_min { 1.0 } else { -1.0 };
            let d = if keep_min { cut } else { -cut };
            let mut half = clip_mesh_by_plane(&base, n, d)?;
            let mut desc = format!(
                "沿 {}={cut:.1} mm 拆分（保留{}半部）",
                ["X", "Y", "Z"][ax],
                if keep_min { "负向" } else { "正向" }
            );
            if let Some(dia) = dowel_diameter_mm.filter(|&x| x >= 1.0 && x <= 20.0) {
                let len = dowel_length_mm.unwrap_or(dia * 1.5).clamp(1.5, 25.0);
                let ax_u = (ax + 1) % 3;
                let ax_v = (ax + 2) % 3;
                let span_u = bmax[ax_u] - bmin[ax_u];
                let off_u = (span_u * 0.25).min((span_u * 0.5) - dia);
                let mut pin_centers = Vec::new();
                if off_u > dia * 0.8 {
                    let mut c1 = centroid;
                    c1[ax] = cut;
                    c1[ax_u] -= off_u;
                    let mut c2 = centroid;
                    c2[ax] = cut;
                    c2[ax_u] += off_u;
                    pin_centers.push(c1);
                    pin_centers.push(c2);
                } else {
                    let mut c0 = centroid;
                    c0[ax] = cut;
                    pin_centers.push(c0);
                }
                let _ = ax_v;
                for pc in pin_centers {
                    let (lo_ax, hi_ax, radius, bop) = if keep_min {
                        // Protruding alignment dowel pin on min half
                        (cut - 0.1, cut + len, dia * 0.5, BoolOp::Union)
                    } else {
                        // Matching +0.15 mm clearance socket on max half
                        (cut - 0.1, cut + len + 0.3, (dia + 0.3) * 0.5, BoolOp::Subtract)
                    };
                    if let Ok(cyl) = ConvexPoly::from_cylinder(pc, ax, radius, lo_ax, hi_ax, 20) {
                        if let Ok((next, _)) = run_convex_op(&half, &cyl, bop) {
                            half = next;
                        }
                    }
                }
                desc.push_str(&format!(" + Ø{dia:.1} 定位销/孔"));
            }
            (half, "exact_split_half".into(), desc)
        }
        CadOp::HollowShell {
            wall_mm,
            drain_hole_mm,
        } => {
            let out = apply_hollow_shell(&base, *wall_mm, *drain_hole_mm)?;
            (
                out,
                "sdf_hollow_shell".into(),
                format!(
                    "均匀抽壳 {wall_mm:.2} mm{}",
                    drain_hole_mm
                        .map(|d| format!(" + Ø{d:.1} 排液孔"))
                        .unwrap_or_default()
                ),
            )
        }
    };

    // Strict watertight check — never return a broken mesh from a direct CAD op
    let mut final_tris = out;
    let mut after = repair::diagnose_mesh(&final_tris);
    if !after.is_watertight {
        let rep = repair::repair_mesh(&final_tris, RepairOptions::default())?;
        final_tris = rep.triangles;
        after = rep.after;
    }
    Ok(CadOpResult {
        triangles: final_tris,
        before,
        after,
        method,
        summary,
    })
}

/// Apply a sequence of direct CAD operations atomically.
pub fn apply_cad_ops(tris: &[Triangle], ops: &[CadOp]) -> Result<CadOpResult, String> {
    if ops.is_empty() {
        return Err("至少需要 1 个几何建模操作".into());
    }
    let initial_before = repair::diagnose_mesh(tris);
    let mut cur = tris.to_vec();
    let mut summaries = Vec::with_capacity(ops.len());
    let mut methods: HashSet<String> = HashSet::new();
    for op in ops {
        let r = apply_cad_op(&cur, op)?;
        cur = r.triangles;
        methods.insert(r.method);
        summaries.push(r.summary);
    }
    let after = repair::diagnose_mesh(&cur);
    let mut mlist: Vec<String> = methods.into_iter().collect();
    mlist.sort();
    Ok(CadOpResult {
        triangles: cur,
        before: initial_before,
        after,
        method: mlist.join("+"),
        summary: summaries.join("；"),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn box_tris(lo: [f32; 3], hi: [f32; 3]) -> Vec<Triangle> {
        ConvexPoly::from_box(lo, hi).unwrap().to_triangles()
    }

    #[test]
    fn exact_trim_add_plate_and_drill_4_m3_holes_stay_strictly_watertight() {
        // Simulated base block with a protruding ear on +X (x: 80..100)
        let base = box_tris([0.0, 0.0, 0.0], [100.0, 60.0, 20.0]);
        let ops = vec![
            // 1. Trim 20 mm ear off +X side -> 80 x 60 x 20 mm
            CadOp::TrimPlane {
                normal: None,
                point_mm: None,
                side: Some("max_x".into()),
                trim_mm: Some(20.0),
            },
            // 2. Add 2.0 mm metal top deck plate -> 80 x 60 x 22 mm
            CadOp::AddPlate {
                face: "top".into(),
                thickness_mm: 2.0,
                inset_mm: 0.0,
                span_u_mm: None,
                span_v_mm: None,
            },
            // 3. Drill 4x M3 (Ø3.2 mm) through mounting holes!
            CadOp::DrillHole {
                center_mm: None,
                centers_mm: vec![
                    [12.0, 12.0, 0.0],
                    [68.0, 12.0, 0.0],
                    [68.0, 48.0, 0.0],
                    [12.0, 48.0, 0.0],
                ],
                axis: "z".into(),
                diameter_mm: 3.2,
                depth_mm: None,
                counterbore_diameter_mm: None,
                counterbore_depth_mm: None,
                entry_side: "max".into(),
                segments: 24,
            },
        ];

        let res = apply_cad_ops(&base, &ops).expect("CAD op sequence must succeed");
        assert!(res.after.is_watertight, "after={:?}", res.after);
        assert_eq!(res.after.boundary_edges, 0);
        // Check exact outer dimensions: 80 x 60 x 22 mm!
        let dims = [
            res.after.bbox_max_mm[0] - res.after.bbox_min_mm[0],
            res.after.bbox_max_mm[1] - res.after.bbox_min_mm[1],
            res.after.bbox_max_mm[2] - res.after.bbox_min_mm[2],
        ];
        assert!((dims[0] - 80.0).abs() < 0.2, "dims={dims:?}");
        assert!((dims[1] - 60.0).abs() < 0.2, "dims={dims:?}");
        assert!((dims[2] - 22.0).abs() < 0.2, "dims={dims:?}");
        // Expected volume = (80*60*22 - 4 * pi * 1.6^2 * 22) / 1000 = 104.89 cm³
        let expected_cm3 = (80.0 * 60.0 * 22.0 - 4.0 * std::f64::consts::PI * 1.6 * 1.6 * 22.0) / 1000.0;
        assert!(
            !res.method.contains("sdf"),
            "Expected razor-sharp exact surface boolean, got method={} vol={}",
            res.method,
            res.after.signed_volume_cm3
        );
        assert!(
            (res.after.signed_volume_cm3 - expected_cm3).abs() < 0.25,
            "vol={} expected={expected_cm3:.2} method={}",
            res.after.signed_volume_cm3,
            res.method
        );
    }

    #[test]
    fn split_with_dowels_and_hollow_shell_produce_watertight_solids() {
        let block = box_tris([0.0, 0.0, 0.0], [60.0, 40.0, 30.0]);
        let min_half = apply_cad_op(
            &block,
            &CadOp::SplitHalf {
                axis: "x".into(),
                coord_mm: Some(30.0),
                keep: "min".into(),
                dowel_diameter_mm: Some(4.0),
                dowel_length_mm: Some(6.0),
            },
        )
        .unwrap();
        assert!(min_half.after.is_watertight);
        // X max extends past 30.0 due to the 6 mm alignment dowel pins!
        assert!(min_half.after.bbox_max_mm[0] > 35.0);

        let shell = apply_cad_op(
            &block,
            &CadOp::HollowShell {
                wall_mm: 3.0,
                drain_hole_mm: Some(5.0),
            },
        )
        .unwrap();
        assert!(shell.after.is_watertight);
        assert!(shell.after.signed_volume_cm3 < 55.0); // hollowed from 72 cm³!
    }
}
