//! Phase 7 Pure-Rust Analytic B-Rep AP242 STEP Exporter & Parametric Feature History.
//!
//! Recognizes true planar regions (merging coplanar tessellation triangles into clean
//! outer + inner-hole `LINE` polygon loops on `PLANE` `ADVANCED_FACE`s) and true
//! cylindrical bores/bosses (`CYLINDRICAL_SURFACE` + `CIRCLE` edges) from any watertight
//! 3D triangle mesh, and emits ISO-10303-21 AP242 `MANIFOLD_SOLID_BREP` STEP files that
//! open in SolidWorks / Creo / Fusion 360 / FreeCAD with selectable analytic planes and
//! cylindrical axes!

use crate::cad_ops::{self, CadOp};
use crate::{normal, Point, Triangle};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::collections::{HashMap, HashSet, VecDeque};
use std::f64::consts::PI;
use std::fmt::Write as _;

pub mod interfaces;

// ============================================================================
// Parametric Feature History (Replayable Direct CAD Feature Tree)
// ============================================================================

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct FeatureNode {
    pub id: u32,
    pub kind: String,
    pub summary: String,
    pub suppressed: bool,
    pub ops: Vec<CadOp>,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct PartFeatureTree {
    pub part_id: String,
    pub next_id: u32,
    pub nodes: Vec<FeatureNode>,
}

impl PartFeatureTree {
    pub fn new(part_id: impl Into<String>) -> Self {
        Self {
            part_id: part_id.into(),
            next_id: 1,
            nodes: Vec::new(),
        }
    }

    pub fn push(&mut self, kind: impl Into<String>, summary: impl Into<String>, ops: Vec<CadOp>) -> u32 {
        let id = self.next_id.max(1);
        self.next_id = id + 1;
        self.nodes.push(FeatureNode {
            id,
            kind: kind.into(),
            summary: summary.into(),
            suppressed: false,
            ops,
        });
        id
    }

    pub fn set_suppressed(&mut self, feature_id: u32, suppressed: bool) -> bool {
        if let Some(n) = self.nodes.iter_mut().find(|n| n.id == feature_id) {
            n.suppressed = suppressed;
            true
        } else {
            false
        }
    }

    pub fn remove(&mut self, feature_id: u32) -> bool {
        let before = self.nodes.len();
        self.nodes.retain(|n| n.id != feature_id);
        self.nodes.len() < before
    }

    /// Parametrically adjust the primary dimension of a feature node by `delta_mm`
    /// (plate thickness, hole/cylinder/dowel diameter, shell/rib wall, trim depth, or uniform scale).
    pub fn tweak_primary_param(&mut self, feature_id: u32, delta_mm: f32) -> Result<String, String> {
        let Some(node) = self.nodes.iter_mut().find(|n| n.id == feature_id) else {
            return Err(format!("未找到特征 #{feature_id}"));
        };
        let Some(op) = node.ops.first_mut() else {
            return Err(format!("特征 #{feature_id} 不含可调参数"));
        };
        let new_summary = match op {
            CadOp::AddPlate { face, thickness_mm, .. } => {
                *thickness_mm = (*thickness_mm + delta_mm).clamp(0.5, 40.0);
                format!("加厚板 {face} +{thickness_mm:.1}mm")
            }
            CadOp::DrillHole { diameter_mm, .. } => {
                *diameter_mm = (*diameter_mm + delta_mm).clamp(1.0, 60.0);
                format!("钻孔 Ø{diameter_mm:.1}mm")
            }
            CadOp::HollowShell { wall_mm, .. } => {
                *wall_mm = (*wall_mm + delta_mm).clamp(0.8, 15.0);
                format!("抽壳壁厚 {wall_mm:.1}mm")
            }
            CadOp::AddRib { thickness_mm, .. } => {
                *thickness_mm = (*thickness_mm + delta_mm).clamp(0.8, 15.0);
                format!("加强筋 {thickness_mm:.1}mm")
            }
            CadOp::AddCylinder { diameter_mm, .. } => {
                *diameter_mm = (*diameter_mm + delta_mm).clamp(1.0, 120.0);
                format!("加圆柱 Ø{diameter_mm:.1}mm")
            }
            CadOp::TrimPlane { side, trim_mm, .. } => {
                let next = (trim_mm.unwrap_or(5.0) + delta_mm).clamp(0.5, 200.0);
                *trim_mm = Some(next);
                format!("平面裁切 {} {next:.1}mm", side.as_deref().unwrap_or("plane"))
            }
            CadOp::SplitHalf { axis, dowel_diameter_mm, .. } => {
                let next = (dowel_diameter_mm.unwrap_or(3.0) + delta_mm).clamp(1.5, 20.0);
                *dowel_diameter_mm = Some(next);
                format!("沿 {axis} 轴拆分 (销 Ø{next:.1}mm)")
            }
            CadOp::Scale { factors, .. } => {
                let mult = (1.0 + delta_mm * 0.05).clamp(0.5, 2.0);
                for f in factors.iter_mut() {
                    *f = (*f * mult).clamp(0.2, 5.0);
                }
                format!("缩放 {:.2}×", factors[0])
            }
            other => {
                return Err(format!("特征 #{feature_id} ({other:?}) 暂不支持 ±mm 步进微调"));
            }
        };
        node.summary = new_summary.clone();
        Ok(new_summary)
    }

    /// Replay all active (non-suppressed) parametric features cleanly on top of the base solid.
    pub fn replay(&self, base_tris: &[Triangle]) -> Result<Vec<Triangle>, String> {
        let mut cur = base_tris.to_vec();
        for node in &self.nodes {
            if node.suppressed || node.ops.is_empty() {
                continue;
            }
            let res = cad_ops::apply_cad_ops(&cur, &node.ops)?;
            cur = res.triangles;
        }
        Ok(cur)
    }
}

// ============================================================================
// Analytic B-Rep Recognition & ISO-10303-21 AP242 STEP Serialization
// ============================================================================

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct RecognizedCylinder {
    pub id: usize,
    pub is_hole: bool,
    pub axis: [f64; 3],
    pub center_mm: [f64; 3],
    pub radius_mm: f64,
    pub diameter_mm: f64,
    pub height_mm: f64,
    pub source_triangles: usize,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct AnalyticBrepReport {
    pub part_name: String,
    pub input_triangle_count: usize,
    pub planar_face_count: usize,
    pub cylindrical_face_count: usize,
    pub freeform_face_count: usize,
    pub total_advanced_faces: usize,
    pub compression_ratio: f64,
    pub recognized_cylinders: Vec<RecognizedCylinder>,
    pub step_size_bytes: usize,
    pub step_sha256: String,
    #[serde(skip_serializing)]
    pub step_content: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
struct VKey(i64, i64, i64);

fn vkey(p: Point) -> VKey {
    // 0.002 mm quantization preserves sharp CAD features while welding float noise
    VKey(
        (p[0] as f64 * 500.0).round() as i64,
        (p[1] as f64 * 500.0).round() as i64,
        (p[2] as f64 * 500.0).round() as i64,
    )
}

fn norm3(v: [f64; 3]) -> f64 {
    (v[0] * v[0] + v[1] * v[1] + v[2] * v[2]).sqrt()
}

fn unit3(v: [f64; 3]) -> Option<[f64; 3]> {
    let l = norm3(v);
    if l > 1e-10 {
        Some([v[0] / l, v[1] / l, v[2] / l])
    } else {
        None
    }
}

fn dot64(a: [f64; 3], b: [f64; 3]) -> f64 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

fn cross64(a: [f64; 3], b: [f64; 3]) -> [f64; 3] {
    [
        a[1] * b[2] - a[2] * b[1],
        a[2] * b[0] - a[0] * b[2],
        a[0] * b[1] - a[1] * b[0],
    ]
}

fn ortho_frame(n: [f64; 3]) -> ([f64; 3], [f64; 3]) {
    let ref_v = if n[2].abs() < 0.9 {
        [0.0, 0.0, 1.0]
    } else {
        [1.0, 0.0, 0.0]
    };
    let u = unit3(cross64(ref_v, n)).unwrap_or([1.0, 0.0, 0.0]);
    let v = cross64(n, u);
    (u, v)
}

struct PlanarFace {
    origin: [f64; 3],
    normal: [f64; 3],
    outer_loop: Vec<[f64; 3]>,
    inner_loops: Vec<Vec<[f64; 3]>>,
}

struct CylinderFace {
    origin_bottom: [f64; 3],
    axis: [f64; 3],
    ref_x: [f64; 3],
    radius: f64,
    height: f64,
    is_hole: bool,
    source_triangles: usize,
}

fn polygon_area_2d(pts: &[[f64; 2]]) -> f64 {
    let n = pts.len();
    if n < 3 {
        return 0.0;
    }
    let mut sum = 0.0;
    for i in 0..n {
        let a = pts[i];
        let b = pts[(i + 1) % n];
        sum += a[0] * b[1] - b[0] * a[1];
    }
    0.5 * sum
}

fn simplify_loop_3d(loop_pts: &[[f64; 3]]) -> Vec<[f64; 3]> {
    if loop_pts.len() <= 3 {
        return loop_pts.to_vec();
    }
    let mut pts = loop_pts.to_vec();
    let mut changed = true;
    while changed && pts.len() > 3 {
        changed = false;
        let mut next = Vec::with_capacity(pts.len());
        let n = pts.len();
        for i in 0..n {
            let prev = pts[(i + n - 1) % n];
            let cur = pts[i];
            let nxt = pts[(i + 1) % n];
            let e1 = [cur[0] - prev[0], cur[1] - prev[1], cur[2] - prev[2]];
            let e2 = [nxt[0] - cur[0], nxt[1] - cur[1], nxt[2] - cur[2]];
            let l1 = norm3(e1);
            let l2 = norm3(e2);
            if l1 < 1e-4 || l2 < 1e-4 {
                changed = true;
                continue;
            }
            let c = norm3(cross64(e1, e2)) / (l1 * l2);
            let d = dot64(e1, e2) / (l1 * l2);
            // Remove intermediate collinear vertex along straight CAD edge
            if c < 5e-4 && d > 0.999 {
                changed = true;
                continue;
            }
            next.push(cur);
        }
        if next.len() < 3 {
            break;
        }
        pts = next;
    }
    pts
}

fn extract_loops_from_region(
    tri_indices: &[usize],
    tris: &[Triangle],
    nrm: [f64; 3],
    origin: [f64; 3],
) -> Option<(Vec<[f64; 3]>, Vec<Vec<[f64; 3]>>)> {
    // Count directed half-edges inside the planar region; internal shared edges cancel out!
    let mut directed: HashMap<(VKey, VKey), usize> = HashMap::new();
    let mut pos_map: HashMap<VKey, [f64; 3]> = HashMap::new();
    for &ti in tri_indices {
        let t = tris[ti];
        let ks = [vkey(t[0]), vkey(t[1]), vkey(t[2])];
        if ks[0] == ks[1] || ks[1] == ks[2] || ks[2] == ks[0] {
            continue;
        }
        for k in 0..3 {
            pos_map
                .entry(ks[k])
                .or_insert([t[k][0] as f64, t[k][1] as f64, t[k][2] as f64]);
            let a = ks[k];
            let b = ks[(k + 1) % 3];
            if let Some(cnt) = directed.get_mut(&(b, a)) {
                if *cnt > 1 {
                    *cnt -= 1;
                } else {
                    directed.remove(&(b, a));
                }
            } else {
                *directed.entry((a, b)).or_insert(0) += 1;
            }
        }
    }

    let mut adj: HashMap<VKey, Vec<VKey>> = HashMap::new();
    for ((a, b), cnt) in directed {
        for _ in 0..cnt {
            adj.entry(a).or_default().push(b);
        }
    }

    // Trace closed boundary cycles
    let mut raw_loops: Vec<Vec<[f64; 3]>> = Vec::new();
    while let Some((&start, _)) = adj.iter().find(|(_, outs)| !outs.is_empty()) {
        let mut chain = Vec::new();
        let mut cur = start;
        let mut guard = 0usize;
        while guard < 10_000 {
            guard += 1;
            chain.push(pos_map[&cur]);
            let next_opt = adj.get_mut(&cur).and_then(|v| v.pop());
            let Some(nxt) = next_opt else {
                break;
            };
            if nxt == start {
                break;
            }
            cur = nxt;
        }
        if chain.len() >= 3 {
            let simp = simplify_loop_3d(&chain);
            if simp.len() >= 3 {
                raw_loops.push(simp);
            }
        }
    }
    if raw_loops.is_empty() {
        return None;
    }

    let (u, v) = ortho_frame(nrm);
    let mut scored: Vec<(f64, Vec<[f64; 3]>)> = raw_loops
        .into_iter()
        .map(|lp| {
            let pts2: Vec<[f64; 2]> = lp
                .iter()
                .map(|p| {
                    let d = [p[0] - origin[0], p[1] - origin[1], p[2] - origin[2]];
                    [dot64(d, u), dot64(d, v)]
                })
                .collect();
            (polygon_area_2d(&pts2).abs(), lp)
        })
        .collect();
    scored.sort_by(|a, b| b.0.partial_cmp(&a.0).unwrap_or(std::cmp::Ordering::Equal));
    let outer = scored.remove(0).1;
    let inners: Vec<Vec<[f64; 3]>> = scored
        .into_iter()
        .filter(|(area, _)| *area > 0.05)
        .map(|(_, lp)| lp)
        .collect();
    Some((outer, inners))
}

fn try_fit_cylinder(
    cluster: &[usize],
    tris: &[Triangle],
    tri_normals: &[[f64; 3]],
) -> Option<CylinderFace> {
    if cluster.len() < 8 {
        return None;
    }
    // Try candidate axes from pairwise cross products of distinct triangle normals
    let mut best_axis: Option<[f64; 3]> = None;
    let mut best_perp_err = f64::INFINITY;
    let sample_n = cluster.len().min(24);
    let stride = (cluster.len() / sample_n).max(1);
    let samples: Vec<[f64; 3]> = cluster
        .iter()
        .step_by(stride)
        .map(|&ti| tri_normals[ti])
        .collect();

    for i in 0..samples.len() {
        for j in (i + 1)..samples.len() {
            let c = cross64(samples[i], samples[j]);
            let Some(cand) = unit3(c) else { continue };
            let max_dot = samples
                .iter()
                .map(|n| dot64(*n, cand).abs())
                .fold(0.0f64, f64::max);
            if max_dot < best_perp_err {
                best_perp_err = max_dot;
                best_axis = Some(cand);
            }
        }
    }
    let mut axis = best_axis?;
    if best_perp_err > 0.08 {
        return None;
    }
    // Canonicalize axis sign for deterministic output
    if axis[2] < -0.1 || (axis[2].abs() <= 0.1 && (axis[1] < -0.1 || (axis[1].abs() <= 0.1 && axis[0] < 0.0))) {
        axis = [-axis[0], -axis[1], -axis[2]];
    }
    // Check ALL triangles in cluster are perpendicular to the fitted axis
    if cluster.iter().any(|&ti| dot64(tri_normals[ti], axis).abs() > 0.10) {
        return None;
    }

    fit_at_axis(cluster, tris, tri_normals, axis)
}

fn fit_at_axis(
    cluster: &[usize],
    tris: &[Triangle],
    tri_normals: &[[f64; 3]],
    axis: [f64; 3],
) -> Option<CylinderFace> {
    let (u, v) = ortho_frame(axis);
    // Accumulate in mesh order, so repeated runs cannot jitter a fit at
    // a screening threshold through randomized map iteration.
    let mut unique = HashSet::new();
    let mut uniq_pts = Vec::new();
    let mut z_min = f64::INFINITY;
    let mut z_max = f64::NEG_INFINITY;
    for &ti in cluster {
        for &p in &tris[ti] {
            let p64 = [p[0] as f64, p[1] as f64, p[2] as f64];
            let z = dot64(p64, axis);
            z_min = z_min.min(z);
            z_max = z_max.max(z);
            if unique.insert(vkey(p)) {
                uniq_pts.push(p64);
            }
        }
    }
    let height = z_max - z_min;
    if height < 0.3 || uniq_pts.len() < 8 {
        return None;
    }

    // Algebraic 2D Kasa circle fit in (u, v) plane
    let pts2: Vec<[f64; 2]> = uniq_pts
        .iter()
        .map(|p| [dot64(*p, u), dot64(*p, v)])
        .collect();
    let n = pts2.len() as f64;
    let mx = pts2.iter().map(|p| p[0]).sum::<f64>() / n;
    let my = pts2.iter().map(|p| p[1]).sum::<f64>() / n;

    let (mut suu, mut suv, mut svv, mut suuu, mut svvv, mut suvv, mut svuu) =
        (0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0);
    for p in &pts2 {
        let x = p[0] - mx;
        let y = p[1] - my;
        suu += x * x;
        suv += x * y;
        svv += y * y;
        suuu += x * x * x;
        svvv += y * y * y;
        suvv += x * y * y;
        svuu += y * x * x;
    }
    let det = suu * svv - suv * suv;
    if det.abs() < 1e-9 {
        return None;
    }
    let rhs1 = 0.5 * (suuu + suvv);
    let rhs2 = 0.5 * (svvv + svuu);
    let uc = (rhs1 * svv - rhs2 * suv) / det;
    let vc = (suu * rhs2 - suv * rhs1) / det;
    let cx2 = mx + uc;
    let cy2 = my + vc;
    let radius = (uc * uc + vc * vc + (suu + svv) / n).sqrt();
    if !(0.4..=500.0).contains(&radius) {
        return None;
    }

    // Verify radial fit accuracy & full 360° angular coverage (so partial fillets aren't misread as closed cylinders)
    let tol = (radius * 0.04).clamp(0.05, 0.35);
    let mut octants = [false; 8];
    for p in &pts2 {
        let dx = p[0] - cx2;
        let dy = p[1] - cy2;
        let r = (dx * dx + dy * dy).sqrt();
        if (r - radius).abs() > tol {
            return None;
        }
        let ang = dy.atan2(dx) + PI;
        let oct = ((ang / (2.0 * PI)) * 8.0).floor().clamp(0.0, 7.0) as usize;
        octants[oct] = true;
    }
    if octants.iter().filter(|&&b| b).count() < 7 {
        return None;
    }

    // Determine hole (inward normals) vs boss (outward normals)
    let center_mid = [
        u[0] * cx2 + v[0] * cy2 + axis[0] * (0.5 * (z_min + z_max)),
        u[1] * cx2 + v[1] * cy2 + axis[1] * (0.5 * (z_min + z_max)),
        u[2] * cx2 + v[2] * cy2 + axis[2] * (0.5 * (z_min + z_max)),
    ];
    let mut inward_votes = 0i32;
    for &ti in cluster {
        let t = tris[ti];
        let c = [
            (t[0][0] + t[1][0] + t[2][0]) as f64 / 3.0 - center_mid[0],
            (t[0][1] + t[1][1] + t[2][1]) as f64 / 3.0 - center_mid[1],
            (t[0][2] + t[1][2] + t[2][2]) as f64 / 3.0 - center_mid[2],
        ];
        let radial = [
            c[0] - axis[0] * dot64(c, axis),
            c[1] - axis[1] * dot64(c, axis),
            c[2] - axis[2] * dot64(c, axis),
        ];
        if dot64(radial, tri_normals[ti]) < 0.0 {
            inward_votes += 1;
        } else {
            inward_votes -= 1;
        }
    }

    let origin_bottom = [
        u[0] * cx2 + v[0] * cy2 + axis[0] * z_min,
        u[1] * cx2 + v[1] * cy2 + axis[1] * z_min,
        u[2] * cx2 + v[2] * cy2 + axis[2] * z_min,
    ];

    Some(CylinderFace {
        origin_bottom,
        axis,
        ref_x: u,
        radius,
        height,
        is_hole: inward_votes > 0,
        source_triangles: cluster.len(),
    })
}

/// Recognize analytic planar & cylindrical B-Rep surfaces and export ISO-10303-21 AP242 STEP.
pub fn export_analytic_brep_step(
    tris: &[Triangle],
    part_name: &str,
) -> Result<AnalyticBrepReport, String> {
    if tris.is_empty() {
        return Err("网格为空，无法导出解析 B-Rep STEP".into());
    }
    let clean_name: String = part_name
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || c == '_' || c == '-' {
                c
            } else {
                '_'
            }
        })
        .collect();
    let label = if clean_name.is_empty() {
        "SolidPart".to_string()
    } else {
        clean_name
    };

    // 1. Precompute triangle normals and undirected edge adjacency
    let n_tris = tris.len();
    let mut tri_normals = vec![[0.0f64; 3]; n_tris];
    let mut tri_areas = vec![0.0f64; n_tris];
    let mut valid_tri = vec![false; n_tris];
    let mut edge_to_tris: HashMap<(VKey, VKey), Vec<usize>> = HashMap::new();

    for (ti, t) in tris.iter().enumerate() {
        let n32 = normal(t);
        let n64 = [n32[0] as f64, n32[1] as f64, n32[2] as f64];
        let area = 0.5 * norm3(n64);
        if let Some(u) = unit3(n64) {
            if area > 1e-7 {
                tri_normals[ti] = u;
                tri_areas[ti] = area;
                valid_tri[ti] = true;
                let ks = [vkey(t[0]), vkey(t[1]), vkey(t[2])];
                for k in 0..3 {
                    let a = ks[k];
                    let b = ks[(k + 1) % 3];
                    let key = if (a.0, a.1, a.2) <= (b.0, b.1, b.2) {
                        (a, b)
                    } else {
                        (b, a)
                    };
                    edge_to_tris.entry(key).or_default().push(ti);
                }
            }
        }
    }

    let mut neighbors: Vec<Vec<usize>> = vec![Vec::new(); n_tris];
    for list in edge_to_tris.values() {
        if list.len() == 2 {
            let (a, b) = (list[0], list[1]);
            neighbors[a].push(b);
            neighbors[b].push(a);
        }
    }

    // 2. Flood-fill coplanar regions (dot >= cos(1.5°) ≈ 0.99966, plane dist <= 0.05 mm)
    let mut visited = vec![false; n_tris];
    let mut planar_regions: Vec<(Vec<usize>, [f64; 3], [f64; 3])> = Vec::new();
    let mut non_planar_tris: Vec<usize> = Vec::new();

    for start in 0..n_tris {
        if !valid_tri[start] || visited[start] {
            continue;
        }
        let seed_n = tri_normals[start];
        let p0 = [
            tris[start][0][0] as f64,
            tris[start][0][1] as f64,
            tris[start][0][2] as f64,
        ];
        let seed_d = dot64(p0, seed_n);

        let mut region = Vec::new();
        let mut q = VecDeque::new();
        visited[start] = true;
        q.push_back(start);
        while let Some(cur) = q.pop_front() {
            region.push(cur);
            for &nb in &neighbors[cur] {
                if visited[nb] || !valid_tri[nb] {
                    continue;
                }
                if dot64(tri_normals[nb], seed_n) >= 0.99965 {
                    let pn = [
                        tris[nb][0][0] as f64,
                        tris[nb][0][1] as f64,
                        tris[nb][0][2] as f64,
                    ];
                    if (dot64(pn, seed_n) - seed_d).abs() <= 0.05 {
                        visited[nb] = true;
                        q.push_back(nb);
                    }
                }
            }
        }
        // Single-triangle facets might belong to a smooth cylinder; defer tiny regions for cylinder clustering!
        if region.len() >= 2 {
            // Area-weighted average normal
            let mut sum_n = [0.0; 3];
            for &ti in &region {
                let w = tri_areas[ti];
                sum_n[0] += tri_normals[ti][0] * w;
                sum_n[1] += tri_normals[ti][1] * w;
                sum_n[2] += tri_normals[ti][2] * w;
            }
            let avg_n = unit3(sum_n).unwrap_or(seed_n);
            planar_regions.push((region, avg_n, p0));
        } else {
            non_planar_tris.extend(region);
        }
    }

    // 3. Recognize cylindrical clusters across smooth-dihedral bands of triangles & narrow strips!
    // Build a candidate pool: all non-planar singletons PLUS any planar strips that meet an adjacent
    // region at a smooth cylindrical dihedral (0.75 <= dot < 0.9996, i.e., 1.6°..41°, never 90° box walls!).
    let mut tri_to_reg: Vec<Option<usize>> = vec![None; n_tris];
    for (ri, (rtris, _, _)) in planar_regions.iter().enumerate() {
        for &ti in rtris {
            tri_to_reg[ti] = Some(ri);
        }
    }
    let mut smooth_reg_flags = vec![false; planar_regions.len()];
    for (ri, (rtris, rnrm, _)) in planar_regions.iter().enumerate() {
        let mut smooth_nbs: HashSet<usize> = HashSet::new();
        for &ti in rtris {
            for &nb in &neighbors[ti] {
                if let Some(rj) = tri_to_reg[nb] {
                    if rj != ri {
                        let d = dot64(*rnrm, planar_regions[rj].1);
                        if (0.75..0.99965).contains(&d) {
                            smooth_nbs.insert(rj);
                        }
                    }
                } else {
                    let d = dot64(*rnrm, tri_normals[nb]);
                    if (0.75..0.99965).contains(&d) {
                        smooth_reg_flags[ri] = true;
                    }
                }
            }
        }
        // A cylindrical facet strip always touches smooth-angle neighbors on both sides (or >= 1 smooth neighbor + small width)
        if smooth_nbs.len() >= 2 {
            smooth_reg_flags[ri] = true;
        }
    }

    let mut cyl_candidate_tris: HashSet<usize> = non_planar_tris.iter().copied().collect();
    for (ri, is_smooth) in smooth_reg_flags.iter().enumerate() {
        if *is_smooth {
            for &ti in &planar_regions[ri].0 {
                cyl_candidate_tris.insert(ti);
            }
        }
    }

    let mut cyl_visited: HashSet<usize> = HashSet::new();
    let mut consumed_by_cyl: HashSet<usize> = HashSet::new();
    let mut cylinders: Vec<CylinderFace> = Vec::new();
    let mut freeform_tris: Vec<usize> = Vec::new();

    let mut ordered_cands: Vec<usize> = cyl_candidate_tris.iter().copied().collect();
    ordered_cands.sort_unstable();
    for start in ordered_cands {
        if cyl_visited.contains(&start) {
            continue;
        }
        let mut cluster = Vec::new();
        let mut q = VecDeque::new();
        cyl_visited.insert(start);
        q.push_back(start);
        while let Some(cur) = q.pop_front() {
            cluster.push(cur);
            for &nb in &neighbors[cur] {
                if !cyl_candidate_tris.contains(&nb) || cyl_visited.contains(&nb) {
                    continue;
                }
                if dot64(tri_normals[cur], tri_normals[nb]) >= 0.75 {
                    cyl_visited.insert(nb);
                    q.push_back(nb);
                }
            }
        }
        if let Some(cyl) = try_fit_cylinder(&cluster, tris, &tri_normals) {
            for &ti in &cluster {
                consumed_by_cyl.insert(ti);
            }
            cylinders.push(cyl);
        }
    }

    for &ti in &non_planar_tris {
        if !consumed_by_cyl.contains(&ti) {
            freeform_tris.push(ti);
        }
    }
    let mut kept_planar_regions: Vec<(Vec<usize>, [f64; 3], [f64; 3])> = Vec::new();
    for reg in planar_regions {
        if !reg.0.iter().all(|ti| consumed_by_cyl.contains(ti)) {
            kept_planar_regions.push(reg);
        }
    }

    // 4. Build PlanarFaces (extract clean polygon outer/inner boundary loops)
    let mut planar_faces: Vec<PlanarFace> = Vec::new();
    for (reg_tris, nrm, origin) in kept_planar_regions {
        if let Some((outer, inners)) = extract_loops_from_region(&reg_tris, tris, nrm, origin) {
            planar_faces.push(PlanarFace {
                origin,
                normal: nrm,
                outer_loop: outer,
                inner_loops: inners,
            });
        } else {
            freeform_tris.extend(reg_tris);
        }
    }

    // 5. Serialize true ISO-10303-21 AP242 Analytic B-Rep STEP!
    let mut s = String::with_capacity(65_536);
    let now_secs = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);
    let ts = crate::timestamp::utc_timestamp(now_secs);
    let _ = writeln!(s, "ISO-10303-21;");
    let _ = writeln!(s, "HEADER;");
    let _ = writeln!(
        s,
        "FILE_DESCRIPTION(('Solid Studio Analytic B-Rep AP242 ({} planar, {} cylindrical, {} freeform faces)'),'2;1');",
        planar_faces.len(),
        cylinders.len(),
        freeform_tris.len()
    );
    let _ = writeln!(
        s,
        "FILE_NAME('{label}_brep.step','{ts}',('Solid Studio'),('Solid Studio'),'solid-geometry 3.0 analytic-brep','Solid Studio','');"
    );
    let _ = writeln!(
        s,
        "FILE_SCHEMA(('AP242_MANAGED_MODEL_BASED_3D_ENGINEERING_MIM_LF {{ 1 0 10303 442 1 1 4 }}'));"
    );
    let _ = writeln!(s, "ENDSEC;");
    let _ = writeln!(s, "DATA;");

    // Boilerplate AP242 product + SI mm context
    let _ = writeln!(s, "#1=APPLICATION_CONTEXT('automotive_design');");
    let _ = writeln!(s, "#2=APPLICATION_PROTOCOL_DEFINITION('international standard','ap242_managed_model_based_3d_engineering',2014,#1);");
    let _ = writeln!(s, "#3=PRODUCT_CONTEXT('',#1,'mechanical');");
    let _ = writeln!(s, "#4=PRODUCT('{label}','{label}','Analytic B-Rep Solid',(#3));");
    let _ = writeln!(s, "#5=PRODUCT_DEFINITION_FORMATION('1','Phase 7 Analytic B-Rep',#4);");
    let _ = writeln!(s, "#6=PRODUCT_DEFINITION_CONTEXT('part definition',#1,'design');");
    let _ = writeln!(s, "#7=PRODUCT_DEFINITION('design','',#5,#6);");
    let _ = writeln!(s, "#8=PRODUCT_DEFINITION_SHAPE('','',#7);");
    let _ = writeln!(s, "#9=(LENGTH_UNIT()NAMED_UNIT(*)SI_UNIT(.MILLI.,.METRE.));");
    let _ = writeln!(s, "#10=(NAMED_UNIT(*)PLANE_ANGLE_UNIT()SI_UNIT($,.RADIAN.));");
    let _ = writeln!(s, "#11=(NAMED_UNIT(*)SOLID_ANGLE_UNIT()SI_UNIT($,.STERADIAN.));");
    let _ = writeln!(s, "#12=UNCERTAINTY_MEASURE_WITH_UNIT(LENGTH_MEASURE(0.005),#9,'distance_accuracy_value','');");
    let _ = writeln!(s, "#13=(GEOMETRIC_REPRESENTATION_CONTEXT(3)GLOBAL_UNCERTAINTY_ASSIGNED_CONTEXT((#12))GLOBAL_UNIT_ASSIGNED_CONTEXT((#9,#10,#11))REPRESENTATION_CONTEXT('Context3D','3D'));");
    let _ = writeln!(s, "#14=CARTESIAN_POINT('Origin',(0.,0.,0.));");
    let _ = writeln!(s, "#15=DIRECTION('Z',(0.,0.,1.));");
    let _ = writeln!(s, "#16=DIRECTION('X',(1.,0.,0.));");
    let _ = writeln!(s, "#17=AXIS2_PLACEMENT_3D('World',#14,#15,#16);");

    let mut eid: usize = 20;
    let mut alloc = || {
        let id = eid;
        eid += 1;
        id
    };

    let mut adv_faces: Vec<usize> = Vec::with_capacity(planar_faces.len() + cylinders.len() + freeform_tris.len());

    // Helper: emit a polygon EDGE_LOOP from 3D points
    let emit_poly_loop = |out: &mut String, alloc_id: &mut dyn FnMut() -> usize, pts: &[[f64; 3]]| -> Option<usize> {
        if pts.len() < 3 {
            return None;
        }
        let mut verts = Vec::with_capacity(pts.len());
        for p in pts {
            let cp = alloc_id();
            let vp = alloc_id();
            let _ = writeln!(out, "#{cp}=CARTESIAN_POINT('',({:.6},{:.6},{:.6}));", p[0], p[1], p[2]);
            let _ = writeln!(out, "#{vp}=VERTEX_POINT('',#{cp});");
            verts.push((cp, vp, *p));
        }
        let mut oriented = Vec::with_capacity(verts.len());
        for i in 0..verts.len() {
            let (cp0, vp0, p0) = verts[i];
            let (_, vp1, p1) = verts[(i + 1) % verts.len()];
            let d = [p1[0] - p0[0], p1[1] - p0[1], p1[2] - p0[2]];
            let Some(u) = unit3(d) else { continue };
            let dir_id = alloc_id();
            let vec_id = alloc_id();
            let line_id = alloc_id();
            let ec_id = alloc_id();
            let oe_id = alloc_id();
            let _ = writeln!(out, "#{dir_id}=DIRECTION('',({:.6},{:.6},{:.6}));", u[0], u[1], u[2]);
            let _ = writeln!(out, "#{vec_id}=VECTOR('',#{dir_id},1.);");
            let _ = writeln!(out, "#{line_id}=LINE('',#{cp0},#{vec_id});");
            let _ = writeln!(out, "#{ec_id}=EDGE_CURVE('',#{vp0},#{vp1},#{line_id},.T.);");
            let _ = writeln!(out, "#{oe_id}=ORIENTED_EDGE('',*,*,#{ec_id},.T.);");
            oriented.push(oe_id);
        }
        if oriented.len() < 3 {
            return None;
        }
        let loop_id = alloc_id();
        let list = oriented.iter().map(|id| format!("#{id}")).collect::<Vec<_>>().join(",");
        let _ = writeln!(out, "#{loop_id}=EDGE_LOOP('',({list}));");
        Some(loop_id)
    };

    // 5A. Emit Analytic PLANE ADVANCED_FACEs (outer + hole inner bounds)
    for pf in &planar_faces {
        let Some(outer_loop_id) = emit_poly_loop(&mut s, &mut alloc, &pf.outer_loop) else {
            continue;
        };
        let outer_bound = alloc();
        let _ = writeln!(s, "#{outer_bound}=FACE_OUTER_BOUND('',#{outer_loop_id},.T.);");
        let mut bounds_ids = vec![outer_bound];
        for inner in &pf.inner_loops {
            if let Some(in_loop_id) = emit_poly_loop(&mut s, &mut alloc, inner) {
                let fb = alloc();
                let _ = writeln!(s, "#{fb}=FACE_BOUND('',#{in_loop_id},.T.);");
                bounds_ids.push(fb);
            }
        }
        let (rx, _) = ortho_frame(pf.normal);
        let cp = alloc();
        let dz = alloc();
        let dx = alloc();
        let ax = alloc();
        let pl = alloc();
        let af = alloc();
        let _ = writeln!(s, "#{cp}=CARTESIAN_POINT('',({:.6},{:.6},{:.6}));", pf.origin[0], pf.origin[1], pf.origin[2]);
        let _ = writeln!(s, "#{dz}=DIRECTION('',({:.6},{:.6},{:.6}));", pf.normal[0], pf.normal[1], pf.normal[2]);
        let _ = writeln!(s, "#{dx}=DIRECTION('',({:.6},{:.6},{:.6}));", rx[0], rx[1], rx[2]);
        let _ = writeln!(s, "#{ax}=AXIS2_PLACEMENT_3D('',#{cp},#{dz},#{dx});");
        let _ = writeln!(s, "#{pl}=PLANE('',#{ax});");
        let bstr = bounds_ids.iter().map(|id| format!("#{id}")).collect::<Vec<_>>().join(",");
        let _ = writeln!(s, "#{af}=ADVANCED_FACE('',({bstr}),#{pl},.T.);");
        adv_faces.push(af);
    }

    // 5B. Emit Analytic CYLINDRICAL_SURFACE ADVANCED_FACEs with true CIRCLE bounds!
    let mut rec_cyls = Vec::with_capacity(cylinders.len());
    for (ci, cyl) in cylinders.iter().enumerate() {
        let p_bot = cyl.origin_bottom;
        let p_top = [
            p_bot[0] + cyl.axis[0] * cyl.height,
            p_bot[1] + cyl.axis[1] * cyl.height,
            p_bot[2] + cyl.axis[2] * cyl.height,
        ];
        let seam_bot = [
            p_bot[0] + cyl.ref_x[0] * cyl.radius,
            p_bot[1] + cyl.ref_x[1] * cyl.radius,
            p_bot[2] + cyl.ref_x[2] * cyl.radius,
        ];
        let seam_top = [
            p_top[0] + cyl.ref_x[0] * cyl.radius,
            p_top[1] + cyl.ref_x[1] * cyl.radius,
            p_top[2] + cyl.ref_x[2] * cyl.radius,
        ];

        let cp_bot = alloc();
        let cp_top = alloc();
        let dz = alloc();
        let dx = alloc();
        let ax_bot = alloc();
        let ax_top = alloc();
        let surf = alloc();
        let circ_bot = alloc();
        let circ_top = alloc();
        let cp_sb = alloc();
        let vp_sb = alloc();
        let cp_st = alloc();
        let vp_st = alloc();
        let ec_bot = alloc();
        let ec_top = alloc();
        let vec_seam = alloc();
        let line_seam = alloc();
        let ec_seam = alloc();
        let oe1 = alloc();
        let oe2 = alloc();
        let oe3 = alloc();
        let oe4 = alloc();
        let el = alloc();
        let fb = alloc();
        let af = alloc();

        let _ = writeln!(s, "#{cp_bot}=CARTESIAN_POINT('',({:.6},{:.6},{:.6}));", p_bot[0], p_bot[1], p_bot[2]);
        let _ = writeln!(s, "#{cp_top}=CARTESIAN_POINT('',({:.6},{:.6},{:.6}));", p_top[0], p_top[1], p_top[2]);
        let _ = writeln!(s, "#{dz}=DIRECTION('',({:.6},{:.6},{:.6}));", cyl.axis[0], cyl.axis[1], cyl.axis[2]);
        let _ = writeln!(s, "#{dx}=DIRECTION('',({:.6},{:.6},{:.6}));", cyl.ref_x[0], cyl.ref_x[1], cyl.ref_x[2]);
        let _ = writeln!(s, "#{ax_bot}=AXIS2_PLACEMENT_3D('',#{cp_bot},#{dz},#{dx});");
        let _ = writeln!(s, "#{ax_top}=AXIS2_PLACEMENT_3D('',#{cp_top},#{dz},#{dx});");
        let _ = writeln!(s, "#{surf}=CYLINDRICAL_SURFACE('',#{ax_bot},{:.6});", cyl.radius);
        let _ = writeln!(s, "#{circ_bot}=CIRCLE('',#{ax_bot},{:.6});", cyl.radius);
        let _ = writeln!(s, "#{circ_top}=CIRCLE('',#{ax_top},{:.6});", cyl.radius);
        let _ = writeln!(s, "#{cp_sb}=CARTESIAN_POINT('',({:.6},{:.6},{:.6}));", seam_bot[0], seam_bot[1], seam_bot[2]);
        let _ = writeln!(s, "#{vp_sb}=VERTEX_POINT('',#{cp_sb});");
        let _ = writeln!(s, "#{cp_st}=CARTESIAN_POINT('',({:.6},{:.6},{:.6}));", seam_top[0], seam_top[1], seam_top[2]);
        let _ = writeln!(s, "#{vp_st}=VERTEX_POINT('',#{cp_st});");
        let _ = writeln!(s, "#{ec_bot}=EDGE_CURVE('',#{vp_sb},#{vp_sb},#{circ_bot},.T.);");
        let _ = writeln!(s, "#{ec_top}=EDGE_CURVE('',#{vp_st},#{vp_st},#{circ_top},.T.);");
        let _ = writeln!(s, "#{vec_seam}=VECTOR('',#{dz},1.);");
        let _ = writeln!(s, "#{line_seam}=LINE('',#{cp_sb},#{vec_seam});");
        let _ = writeln!(s, "#{ec_seam}=EDGE_CURVE('',#{vp_sb},#{vp_st},#{line_seam},.T.);");
        let _ = writeln!(s, "#{oe1}=ORIENTED_EDGE('',*,*,#{ec_bot},.T.);");
        let _ = writeln!(s, "#{oe2}=ORIENTED_EDGE('',*,*,#{ec_seam},.T.);");
        let _ = writeln!(s, "#{oe3}=ORIENTED_EDGE('',*,*,#{ec_top},.F.);");
        let _ = writeln!(s, "#{oe4}=ORIENTED_EDGE('',*,*,#{ec_seam},.F.);");
        let _ = writeln!(s, "#{el}=EDGE_LOOP('',(#{oe1},#{oe2},#{oe3},#{oe4}));");
        let _ = writeln!(s, "#{fb}=FACE_OUTER_BOUND('',#{el},.T.);");
        let same_sense = if cyl.is_hole { ".F." } else { ".T." };
        let _ = writeln!(s, "#{af}=ADVANCED_FACE('',(#{fb}),#{surf},{same_sense});");
        adv_faces.push(af);

        rec_cyls.push(RecognizedCylinder {
            id: ci + 1,
            is_hole: cyl.is_hole,
            axis: cyl.axis.map(|x| (x * 1000.0).round() / 1000.0),
            center_mm: [
                ((p_bot[0] + p_top[0]) * 500.0).round() / 1000.0,
                ((p_bot[1] + p_top[1]) * 500.0).round() / 1000.0,
                ((p_bot[2] + p_top[2]) * 500.0).round() / 1000.0,
            ],
            radius_mm: (cyl.radius * 1000.0).round() / 1000.0,
            diameter_mm: (cyl.radius * 2000.0).round() / 1000.0,
            height_mm: (cyl.height * 1000.0).round() / 1000.0,
            source_triangles: cyl.source_triangles,
        });
    }

    // 5C. Emit remaining genuine freeform triangles as clean planar ADVANCED_FACEs (budget-safe)
    let freeform_limit = 6_000usize;
    let ff_stride = (freeform_tris.len() / freeform_limit).max(1);
    let mut emitted_ff = 0usize;
    for &ti in freeform_tris.iter().step_by(ff_stride) {
        let t = tris[ti];
        let pts = [
            [t[0][0] as f64, t[0][1] as f64, t[0][2] as f64],
            [t[1][0] as f64, t[1][1] as f64, t[1][2] as f64],
            [t[2][0] as f64, t[2][1] as f64, t[2][2] as f64],
        ];
        let Some(loop_id) = emit_poly_loop(&mut s, &mut alloc, &pts) else {
            continue;
        };
        let nrm = tri_normals[ti];
        let (rx, _) = ortho_frame(nrm);
        let fb = alloc();
        let cp = alloc();
        let dz = alloc();
        let dx = alloc();
        let ax = alloc();
        let pl = alloc();
        let af = alloc();
        let _ = writeln!(s, "#{fb}=FACE_OUTER_BOUND('',#{loop_id},.T.);");
        let _ = writeln!(s, "#{cp}=CARTESIAN_POINT('',({:.6},{:.6},{:.6}));", pts[0][0], pts[0][1], pts[0][2]);
        let _ = writeln!(s, "#{dz}=DIRECTION('',({:.6},{:.6},{:.6}));", nrm[0], nrm[1], nrm[2]);
        let _ = writeln!(s, "#{dx}=DIRECTION('',({:.6},{:.6},{:.6}));", rx[0], rx[1], rx[2]);
        let _ = writeln!(s, "#{ax}=AXIS2_PLACEMENT_3D('',#{cp},#{dz},#{dx});");
        let _ = writeln!(s, "#{pl}=PLANE('',#{ax});");
        let _ = writeln!(s, "#{af}=ADVANCED_FACE('',(#{fb}),#{pl},.T.);");
        adv_faces.push(af);
        emitted_ff += 1;
    }

    let shell = alloc();
    let brep = alloc();
    let shape = alloc();
    let sdr = alloc();
    let f_list = adv_faces.iter().map(|id| format!("#{id}")).collect::<Vec<_>>().join(",");
    let _ = writeln!(s, "#{shell}=CLOSED_SHELL('',({f_list}));");
    let _ = writeln!(s, "#{brep}=MANIFOLD_SOLID_BREP('{label}',#{shell});");
    let _ = writeln!(s, "#{shape}=ADVANCED_BREP_SHAPE_REPRESENTATION('{label}',(#17,#{brep}),#13);");
    let _ = writeln!(s, "#{sdr}=SHAPE_DEFINITION_REPRESENTATION(#8,#{shape});");
    let _ = writeln!(s, "ENDSEC;");
    let _ = writeln!(s, "END-ISO-10303-21;");

    let sha = format!("{:x}", Sha256::digest(s.as_bytes()));
    let total_faces = adv_faces.len();
    let ratio = if total_faces > 0 {
        ((tris.len() as f64 / total_faces as f64) * 100.0).round() / 100.0
    } else {
        1.0
    };

    Ok(AnalyticBrepReport {
        part_name: label,
        input_triangle_count: tris.len(),
        planar_face_count: planar_faces.len(),
        cylindrical_face_count: rec_cyls.len(),
        freeform_face_count: emitted_ff,
        total_advanced_faces: total_faces,
        compression_ratio: ratio,
        recognized_cylinders: rec_cyls,
        step_size_bytes: s.len(),
        step_sha256: sha,
        step_content: s,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::cad_ops::{apply_cad_ops, CadOp};

    fn make_box_tris(sx: f32, sy: f32, sz: f32) -> Vec<Triangle> {
        let hx = sx * 0.5;
        let hy = sy * 0.5;
        let v = [
            [-hx, -hy, 0.0],
            [hx, -hy, 0.0],
            [hx, hy, 0.0],
            [-hx, hy, 0.0],
            [-hx, -hy, sz],
            [hx, -hy, sz],
            [hx, hy, sz],
            [-hx, hy, sz],
        ];
        let faces = [
            [0, 2, 1], [0, 3, 2],
            [4, 5, 6], [4, 6, 7],
            [0, 1, 5], [0, 5, 4],
            [2, 3, 7], [2, 7, 6],
            [0, 4, 7], [0, 7, 3],
            [1, 2, 6], [1, 6, 5],
        ];
        faces.into_iter().map(|f| [v[f[0]], v[f[1]], v[f[2]]]).collect()
    }

    #[test]
    fn analytic_brep_step_compresses_box_and_recognizes_drilled_cylinder_bore() {
        // 1. Box compresses 12 tris -> exact 6 PLANE ADVANCED_FACEs, 0 freeform!
        let bx = make_box_tris(60.0, 40.0, 10.0);
        let rep_box = export_analytic_brep_step(&bx, "test_plate").unwrap();
        assert_eq!(rep_box.planar_face_count, 6);
        assert_eq!(rep_box.cylindrical_face_count, 0);
        assert_eq!(rep_box.freeform_face_count, 0);
        assert!(rep_box.step_content.contains("MANIFOLD_SOLID_BREP('test_plate'"));
        assert!(rep_box.step_content.contains("ADVANCED_BREP_SHAPE_REPRESENTATION"));
        assert!(rep_box.step_content.ends_with("END-ISO-10303-21;\n"));

        // 2. Parametric feature tree: AddPlate + Drill Ø8mm hole -> recognizes true CYLINDRICAL_SURFACE + CIRCLE!
        let mut tree = PartFeatureTree::new("drilled_plate");
        let f1 = tree.push(
            "add_plate",
            "+2mm top plate",
            vec![CadOp::AddPlate {
                face: "top".into(),
                thickness_mm: 2.0,
                inset_mm: 0.0,
                span_u_mm: None,
                span_v_mm: None,
            }],
        );
        let _f2 = tree.push(
            "drill_hole",
            "Ø8mm center through hole",
            vec![CadOp::DrillHole {
                center_mm: Some([0.0, 0.0, 6.0]),
                centers_mm: Vec::new(),
                axis: "z".into(),
                diameter_mm: 8.0,
                depth_mm: None,
                counterbore_diameter_mm: None,
                counterbore_depth_mm: None,
                entry_side: "max".into(),
                segments: 24,
            }],
        );
        let drilled = tree.replay(&bx).unwrap();
        let rep_hole = export_analytic_brep_step(&drilled, "drilled_plate").unwrap();
        assert!(
            rep_hole.cylindrical_face_count >= 1,
            "Expected >=1 recognized cylinder bore, got {:?}",
            rep_hole
        );
        let cyl = &rep_hole.recognized_cylinders[0];
        assert!(cyl.is_hole, "Expected hole inward normal");
        assert!((cyl.diameter_mm - 8.0).abs() < 0.25, "dia={}", cyl.diameter_mm);
        assert!(rep_hole.step_content.contains("CYLINDRICAL_SURFACE"));
        assert!(rep_hole.step_content.contains("CIRCLE("));
        assert!(rep_hole.step_content.contains("FACE_BOUND("));

        // 3. Suppressing feature f1 replays cleanly without the +2mm plate!
        assert!(tree.set_suppressed(f1, true));
        let replayed_no_plate = tree.replay(&bx).unwrap();
        let (_, hi) = crate::bounds(&replayed_no_plate).unwrap();
        assert!((hi[2] - 10.0).abs() < 0.1, "Expected height 10mm after suppressing +2mm plate, got {}", hi[2]);

        // 4. Phase 8: Unsuppress f1, tweak +3mm -> 15mm total height, and remove f2!
        assert!(tree.set_suppressed(f1, false));
        let lbl = tree.tweak_primary_param(f1, 3.0).unwrap();
        assert!(lbl.contains("5.0"), "label={lbl}");
        let thicker = tree.replay(&bx).unwrap();
        let (_, hi2) = crate::bounds(&thicker).unwrap();
        assert!((hi2[2] - 15.0).abs() < 0.2, "Expected height 10+5=15mm, got {}", hi2[2]);
        assert!(tree.remove(_f2));
        assert_eq!(tree.nodes.len(), 1);
        let _ = apply_cad_ops; // keep import clean
    }
}
