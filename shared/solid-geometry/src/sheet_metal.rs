//! Pure-Rust Sheet Metal Engineering Kernel:
//! - Planar Panel & Constant-Thickness Recognition + Bend Edge Detection
//! - Material K-Factor, Bend Allowance (BA) & Bend Deduction (BD) Unfolding Engine
//! - PEM Self-Clinching Fastener (压铆螺母/压铆螺柱) Mapping & DFM Audit
//! - AutoCAD ASCII `.dxf` Laser-Cut Flat Pattern Exporter (CUT_OUTER / CUT_HOLES / BEND_UP / BEND_DOWN / ANNOTATIONS)
//! - Parametric Bent Sheet-Metal Bracket / Deck Builder + Cost & Lead-Time Estimator

use crate::{bounds, dot, normal, Point, Triangle};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::collections::{HashMap, HashSet, VecDeque};
use std::f64::consts::PI;
use std::fmt::Write as _;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SheetMaterial {
    #[default]
    Al5052H32,
    Al6061T6,
    Spcc,
    Sus304,
}

impl SheetMaterial {
    pub fn parse_loose(s: &str) -> Self {
        let lower = s.trim().to_ascii_lowercase();
        if lower.contains("6061") {
            Self::Al6061T6
        } else if lower.contains("spcc") || lower.contains("steel") || lower.contains("冷轧") || lower.contains("q235") {
            Self::Spcc
        } else if lower.contains("304") || lower.contains("sus") || lower.contains("不锈钢") {
            Self::Sus304
        } else {
            Self::Al5052H32
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Al5052H32 => "AL 5052-H32 折弯铝板",
            Self::Al6061T6 => "AL 6061-T6 铝合金板",
            Self::Spcc => "SPCC 冷轧碳钢板",
            Self::Sus304 => "SUS 304 不锈钢板",
        }
    }

    /// `(k_factor, min_bend_radius_mult_t, density_g_cm3, sheet_cny_per_kg, laser_rate_cny_per_m)`
    pub fn spec(self) -> (f32, f32, f64, f64, f64) {
        match self {
            Self::Al5052H32 => (0.40, 1.0, 2.68, 36.0, 1.45),
            Self::Al6061T6 => (0.44, 1.5, 2.70, 38.0, 1.50),
            Self::Spcc => (0.38, 0.8, 7.85, 8.5, 1.15),
            Self::Sus304 => (0.42, 1.0, 7.93, 24.0, 1.75),
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct SheetMetalRequest {
    pub part_id: String,
    pub material: SheetMaterial,
    pub thickness_override_mm: Option<f32>,
    pub k_factor_override: Option<f32>,
    pub inner_radius_override_mm: Option<f32>,
    pub batch_qty: u32,
}

impl Default for SheetMetalRequest {
    fn default() -> Self {
        Self {
            part_id: "sheet_part".into(),
            material: SheetMaterial::Al5052H32,
            thickness_override_mm: None,
            k_factor_override: None,
            inner_radius_override_mm: None,
            batch_qty: 100,
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct SheetBend {
    pub bend_id: usize,
    pub direction: String, // "UP" | "DOWN"
    pub angle_deg: f32,
    pub inner_radius_mm: f32,
    pub k_factor: f32,
    pub bend_allowance_mm: f32,
    pub bend_deduction_mm: f32,
    pub line_start_2d: [f32; 2],
    pub line_end_2d: [f32; 2],
    pub length_mm: f32,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct PemFastenerCallout {
    pub hole_id: usize,
    pub center_2d_mm: [f32; 2],
    pub hole_diameter_mm: f32,
    pub pem_code: String,
    pub pem_kind: String, // "压铆螺母" | "压铆螺柱" | "标准光孔"
    pub min_edge_dist_mm: f32,
    pub edge_clearance_ok: bool,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct SheetMetalCost {
    pub batch_qty: u32,
    pub blank_mass_g: f64,
    pub material_cny: f64,
    pub laser_cut_cny: f64,
    pub bending_cny: f64,
    pub pem_hardware_cny: f64,
    pub finish_cny: f64,
    pub unit_cost_cny: f64,
    pub tooling_cost_cny: f64,
    pub lead_time_days: u32,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct SheetMetalReport {
    pub part_id: String,
    pub material: SheetMaterial,
    pub material_label: String,
    pub is_native_sheet_metal: bool,
    pub detected_thickness_mm: f32,
    pub thickness_mm: f32,
    pub k_factor: f32,
    pub inner_bend_radius_mm: f32,
    pub planar_panel_count: usize,
    pub bend_count: usize,
    pub bends: Vec<SheetBend>,
    pub hole_count: usize,
    pub pem_callouts: Vec<PemFastenerCallout>,
    pub flat_blank_size_mm: [f32; 2],
    pub flat_area_cm2: f32,
    pub laser_cut_perimeter_mm: f32,
    pub outer_loops_2d: Vec<Vec<[f32; 2]>>,
    pub hole_loops_2d: Vec<Vec<[f32; 2]>>,
    pub dfm_warnings: Vec<String>,
    pub cost: SheetMetalCost,
    pub dxf_content: String,
    pub dxf_sha256: String,
    pub dxf_entity_count: usize,
}

fn r2(v: f32) -> f32 {
    (v * 100.0).round() / 100.0
}

fn r2d(v: f64) -> f64 {
    (v * 100.0).round() / 100.0
}

fn unit_n_area(t: &Triangle) -> ([f64; 3], f64) {
    let n = normal(t);
    let len = (dot(n, n) as f64).sqrt();
    if len < 1e-12 {
        ([0.0, 0.0, 1.0], 0.0)
    } else {
        (
            [n[0] as f64 / len, n[1] as f64 / len, n[2] as f64 / len],
            0.5 * len,
        )
    }
}

fn dot3(a: [f64; 3], b: [f64; 3]) -> f64 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

fn cross3(a: [f64; 3], b: [f64; 3]) -> [f64; 3] {
    [
        a[1] * b[2] - a[2] * b[1],
        a[2] * b[0] - a[0] * b[2],
        a[0] * b[1] - a[1] * b[0],
    ]
}

fn norm3(a: [f64; 3]) -> f64 {
    dot3(a, a).sqrt()
}

fn normalize3(a: [f64; 3]) -> [f64; 3] {
    let l = norm3(a).max(1e-12);
    [a[0] / l, a[1] / l, a[2] / l]
}

fn vkey3(p: Point) -> [i64; 3] {
    [
        (p[0] as f64 * 100.0).round() as i64,
        (p[1] as f64 * 100.0).round() as i64,
        (p[2] as f64 * 100.0).round() as i64,
    ]
}

#[derive(Clone, Debug)]
struct PlanarCluster {
    id: usize,
    normal: [f64; 3],
    offset: f64,
    area_mm2: f64,
    tris: Vec<usize>,
    centroid: [f64; 3],
    bbox_min: [f64; 3],
    bbox_max: [f64; 3],
}

fn cluster_planar_faces(mesh: &[Triangle]) -> Vec<PlanarCluster> {
    let mut vmap: HashMap<[i64; 3], Vec<usize>> = HashMap::new();
    let mut tri_n = vec![[0.0_f64; 3]; mesh.len()];
    let mut tri_a = vec![0.0_f64; mesh.len()];
    for (ti, t) in mesh.iter().enumerate() {
        let (n, a) = unit_n_area(t);
        tri_n[ti] = n;
        tri_a[ti] = a;
        for &p in t {
            vmap.entry(vkey3(p)).or_default().push(ti);
        }
    }

    let mut visited = vec![false; mesh.len()];
    let mut clusters = Vec::new();
    for start in 0..mesh.len() {
        if visited[start] || tri_a[start] < 1e-5 {
            continue;
        }
        let n0 = tri_n[start];
        let p0 = [
            mesh[start][0][0] as f64,
            mesh[start][0][1] as f64,
            mesh[start][0][2] as f64,
        ];
        let d0 = dot3(n0, p0);

        let mut comp = Vec::new();
        let mut q = VecDeque::new();
        visited[start] = true;
        q.push_back(start);
        while let Some(cur) = q.pop_front() {
            comp.push(cur);
            for &p in &mesh[cur] {
                if let Some(nbrs) = vmap.get(&vkey3(p)) {
                    for &nb in nbrs {
                        if !visited[nb] && tri_a[nb] > 1e-5 && dot3(n0, tri_n[nb]) > 0.994 {
                            let pn = [
                                mesh[nb][0][0] as f64,
                                mesh[nb][0][1] as f64,
                                mesh[nb][0][2] as f64,
                            ];
                            if (dot3(n0, pn) - d0).abs() < 0.25 {
                                visited[nb] = true;
                                q.push_back(nb);
                            }
                        }
                    }
                }
            }
        }

        let area_mm2: f64 = comp.iter().map(|&i| tri_a[i]).sum();
        if area_mm2 < 12.0 {
            continue;
        }
        let mut nsum = [0.0_f64; 3];
        let mut csum = [0.0_f64; 3];
        let mut bmin = [f64::INFINITY; 3];
        let mut bmax = [f64::NEG_INFINITY; 3];
        for &i in &comp {
            let a = tri_a[i];
            for k in 0..3 {
                nsum[k] += tri_n[i][k] * a;
                let mc = (mesh[i][0][k] as f64 + mesh[i][1][k] as f64 + mesh[i][2][k] as f64) / 3.0;
                csum[k] += mc * a;
            }
            for &p in &mesh[i] {
                for k in 0..3 {
                    bmin[k] = bmin[k].min(p[k] as f64);
                    bmax[k] = bmax[k].max(p[k] as f64);
                }
            }
        }
        let norm = normalize3(nsum);
        let centroid = [csum[0] / area_mm2, csum[1] / area_mm2, csum[2] / area_mm2];
        let offset = dot3(norm, centroid);
        clusters.push(PlanarCluster {
            id: clusters.len(),
            normal: norm,
            offset,
            area_mm2,
            tris: comp,
            centroid,
            bbox_min: bmin,
            bbox_max: bmax,
        });
    }
    clusters.sort_by(|a, b| b.area_mm2.total_cmp(&a.area_mm2));
    for (i, c) in clusters.iter_mut().enumerate() {
        c.id = i;
    }
    clusters
}

/// Find dominant constant sheet thickness from opposing anti-parallel planar pairs.
fn detect_sheet_thickness(
    clusters: &[PlanarCluster],
    total_mesh_area: f64,
) -> (f32, f32, Vec<(usize, usize, f32)>) {
    let mut pairs = Vec::new();
    let mut hist: HashMap<i64, f64> = HashMap::new();
    for i in 0..clusters.len() {
        for j in (i + 1)..clusters.len() {
            let a = &clusters[i];
            let b = &clusters[j];
            if dot3(a.normal, b.normal) > -0.992 {
                continue;
            }
            // Distance between parallel planes along `a.normal`
            let sep = (a.offset + b.offset).abs();
            if !(0.4..=8.0).contains(&sep) {
                continue;
            }
            // Check 3D bbox proximity (allow thickness margin)
            let margin = sep + 2.0;
            let overlaps = (0..3).all(|k| {
                a.bbox_min[k] - margin <= b.bbox_max[k] && b.bbox_min[k] - margin <= a.bbox_max[k]
            });
            if !overlaps {
                continue;
            }
            let min_a = a.area_mm2.min(b.area_mm2);
            let max_a = a.area_mm2.max(b.area_mm2);
            if min_a / max_a < 0.25 {
                continue;
            }
            let t_mm = sep as f32;
            pairs.push((i, j, t_mm));
            let bin = (sep * 10.0).round() as i64; // 0.1 mm bins
            *hist.entry(bin).or_default() += a.area_mm2 + b.area_mm2;
        }
    }

    if let Some((&best_bin, &covered)) = hist.iter().max_by(|a, b| a.1.total_cmp(b.1)) {
        let t = (best_bin as f32) / 10.0;
        let coverage = (100.0 * covered / total_mesh_area.max(1e-6)).min(100.0) as f32;
        let matching_pairs: Vec<_> = pairs
            .into_iter()
            .filter(|p| (p.2 - t).abs() <= 0.35)
            .collect();
        (t, coverage, matching_pairs)
    } else {
        (2.0, 0.0, Vec::new())
    }
}

/// Extract exact 2D boundary loops (outer + inner holes) of a planar triangle cluster in its local (u,v) frame.
fn extract_planar_loops_2d(
    mesh: &[Triangle],
    tris: &[usize],
    origin: [f64; 3],
    u_axis: [f64; 3],
    v_axis: [f64; 3],
) -> Vec<Vec<[f64; 2]>> {
    let proj = |p: Point| -> [f64; 2] {
        let rel = [
            p[0] as f64 - origin[0],
            p[1] as f64 - origin[1],
            p[2] as f64 - origin[2],
        ];
        [dot3(rel, u_axis), dot3(rel, v_axis)]
    };
    let q2 = |p: [f64; 2]| [(p[0] * 100.0).round() as i64, (p[1] * 100.0).round() as i64];

    // Directed boundary half-edges: interior shared edges cancel out (a->b vs b->a)
    let mut edge_count: HashMap<([i64; 2], [i64; 2]), (i32, [f64; 2], [f64; 2])> = HashMap::new();
    for &ti in tris {
        let t = mesh[ti];
        let pts = [proj(t[0]), proj(t[1]), proj(t[2])];
        for k in 0..3 {
            let a = pts[k];
            let b = pts[(k + 1) % 3];
            let ka = q2(a);
            let kb = q2(b);
            if ka == kb {
                continue;
            }
            if let Some(entry) = edge_count.get_mut(&(kb, ka)) {
                entry.0 -= 1;
                if entry.0 == 0 {
                    edge_count.remove(&(kb, ka));
                }
            } else {
                edge_count
                    .entry((ka, kb))
                    .and_modify(|e| e.0 += 1)
                    .or_insert((1, a, b));
            }
        }
    }

    // Build adjacency for remaining directed boundary edges
    let mut next_map: HashMap<[i64; 2], Vec<([i64; 2], [f64; 2], [f64; 2])>> = HashMap::new();
    for ((ka, kb), (_, a, b)) in edge_count {
        next_map.entry(ka).or_default().push((kb, a, b));
    }

    let mut loops = Vec::new();
    while let Some(&start_k) = next_map.keys().next() {
        let Some(first_edge) = next_map.get_mut(&start_k).and_then(|v| v.pop()) else {
            next_map.remove(&start_k);
            continue;
        };
        if next_map.get(&start_k).is_some_and(|v| v.is_empty()) {
            next_map.remove(&start_k);
        }
        let mut poly = vec![first_edge.1, first_edge.2];
        let mut cur_k = first_edge.0;
        for _ in 0..4096 {
            if cur_k == start_k {
                break;
            }
            let Some(edge) = next_map.get_mut(&cur_k).and_then(|v| v.pop()) else {
                break;
            };
            if next_map.get(&cur_k).is_some_and(|v| v.is_empty()) {
                next_map.remove(&cur_k);
            }
            poly.push(edge.2);
            cur_k = edge.0;
        }
        if poly.len() >= 4 {
            // Remove duplicate closing point if present
            if (poly[0][0] - poly.last().unwrap()[0]).hypot(poly[0][1] - poly.last().unwrap()[1]) < 0.05 {
                poly.pop();
            }
            if poly.len() >= 3 {
                loops.push(poly);
            }
        }
    }
    loops
}

fn signed_area(poly: &[[f64; 2]]) -> f64 {
    let mut s = 0.0;
    for i in 0..poly.len() {
        let a = poly[i];
        let b = poly[(i + 1) % poly.len()];
        s += a[0] * b[1] - b[0] * a[1];
    }
    0.5 * s
}

fn ortho_basis(n: [f64; 3]) -> ([f64; 3], [f64; 3]) {
    let ref_v = if n[2].abs() < 0.9 {
        [0.0, 0.0, 1.0]
    } else {
        [0.0, -1.0, 0.0]
    };
    let u = normalize3(cross3(ref_v, n));
    let v = normalize3(cross3(n, u));
    (u, v)
}

fn map_pem_fastener(dia_mm: f32, sheet_t: f32) -> (&'static str, &'static str, f32) {
    let table: &[(f32, f32, &str, &str, f32)] = &[
        (3.2, 0.25, "PEM FH-M3", "压铆螺柱", 4.6),
        (4.2, 0.25, "PEM CLS-M3", "压铆螺母", 5.6),
        (5.4, 0.30, "PEM CLS-M4", "压铆螺母", 6.9),
        (6.4, 0.30, "PEM CLS-M5", "压铆螺母", 7.9),
        (8.75, 0.35, "PEM CLS-M6", "压铆螺母", 9.4),
        (2.2, 0.20, "PEM FH-M2", "压铆螺柱", 3.8),
        (2.6, 0.20, "PEM FH-M2.5", "压铆螺柱", 4.2),
    ];
    for &(nom, tol, code, kind, min_edge) in table {
        if (dia_mm - nom).abs() <= tol && sheet_t >= 0.8 {
            return (code, kind, min_edge);
        }
    }
    ("通孔 / 定位孔", "标准光孔", (sheet_t * 1.5).max(2.0))
}

fn point_to_seg_dist(p: [f64; 2], a: [f64; 2], b: [f64; 2]) -> f64 {
    let ab = [b[0] - a[0], b[1] - a[1]];
    let ap = [p[0] - a[0], p[1] - a[1]];
    let l2 = ab[0] * ab[0] + ab[1] * ab[1];
    let t = if l2 > 1e-12 {
        ((ap[0] * ab[0] + ap[1] * ab[1]) / l2).clamp(0.0, 1.0)
    } else {
        0.0
    };
    let q = [a[0] + ab[0] * t, a[1] + ab[1] * t];
    (p[0] - q[0]).hypot(p[1] - q[1])
}

fn loop_perimeter(poly: &[[f32; 2]]) -> f32 {
    if poly.len() < 2 {
        return 0.0;
    }
    let mut sum = 0.0_f32;
    for i in 0..poly.len() {
        let a = poly[i];
        let b = poly[(i + 1) % poly.len()];
        sum += (b[0] - a[0]).hypot(b[1] - a[1]);
    }
    sum
}

/// Export valid AutoCAD R12/R2000 ASCII `.dxf` laser-cut flat pattern with clean CAM layers.
pub fn export_flat_pattern_dxf(
    part_id: &str,
    material: SheetMaterial,
    thickness_mm: f32,
    k_factor: f32,
    blank_size_mm: [f32; 2],
    outer_loops: &[Vec<[f32; 2]>],
    hole_loops: &[Vec<[f32; 2]>],
    bends: &[SheetBend],
    pems: &[PemFastenerCallout],
) -> (String, usize) {
    let mut dxf = String::with_capacity(8192);
    let mut entity_count = 0usize;

    // HEADER section
    let _ = writeln!(dxf, "0\nSECTION\n2\nHEADER");
    let _ = writeln!(dxf, "9\n$ACADVER\n1\nAC1009");
    let _ = writeln!(dxf, "9\n$INSUNITS\n70\n4"); // 4 = Millimeters
    let _ = writeln!(dxf, "0\nENDSEC");

    // TABLES section (LTYPE + LAYER)
    let _ = writeln!(dxf, "0\nSECTION\n2\nTABLES");
    let _ = writeln!(dxf, "0\nTABLE\n2\nLTYPE\n70\n2");
    let _ = writeln!(dxf, "0\nLTYPE\n2\nCONTINUOUS\n70\n0\n3\nSolid line\n72\n65\n73\n0\n40\n0.0");
    let _ = writeln!(dxf, "0\nLTYPE\n2\nDASHED\n70\n0\n3\nDashed __ __ __\n72\n65\n73\n2\n40\n6.0\n49\n4.0\n49\n-2.0");
    let _ = writeln!(dxf, "0\nENDTAB");

    let _ = writeln!(dxf, "0\nTABLE\n2\nLAYER\n70\n5");
    for (name, color, ltype) in [
        ("CUT_OUTER", 7, "CONTINUOUS"),
        ("CUT_HOLES", 3, "CONTINUOUS"),
        ("BEND_UP", 1, "DASHED"),
        ("BEND_DOWN", 5, "DASHED"),
        ("ANNOTATIONS", 2, "CONTINUOUS"),
    ] {
        let _ = writeln!(
            dxf,
            "0\nLAYER\n2\n{name}\n70\n0\n62\n{color}\n6\n{ltype}"
        );
    }
    let _ = writeln!(dxf, "0\nENDTAB\n0\nENDSEC");

    // ENTITIES section
    let _ = writeln!(dxf, "0\nSECTION\n2\nENTITIES");

    let emit_line = |out: &mut String, layer: &str, a: [f32; 2], b: [f32; 2], cnt: &mut usize| {
        let _ = writeln!(
            out,
            "0\nLINE\n8\n{layer}\n10\n{:.4}\n20\n{:.4}\n30\n0.0\n11\n{:.4}\n21\n{:.4}\n31\n0.0",
            a[0], a[1], b[0], b[1]
        );
        *cnt += 1;
    };

    for poly in outer_loops {
        for i in 0..poly.len() {
            emit_line(&mut dxf, "CUT_OUTER", poly[i], poly[(i + 1) % poly.len()], &mut entity_count);
        }
    }
    for poly in hole_loops {
        for i in 0..poly.len() {
            emit_line(&mut dxf, "CUT_HOLES", poly[i], poly[(i + 1) % poly.len()], &mut entity_count);
        }
    }
    for b in bends {
        let layer = if b.direction == "UP" { "BEND_UP" } else { "BEND_DOWN" };
        emit_line(&mut dxf, layer, b.line_start_2d, b.line_end_2d, &mut entity_count);
        let mx = 0.5 * (b.line_start_2d[0] + b.line_end_2d[0]);
        let my = 0.5 * (b.line_start_2d[1] + b.line_end_2d[1]);
        let _ = writeln!(
            dxf,
            "0\nTEXT\n8\nANNOTATIONS\n10\n{mx:.3}\n20\n{my:.3}\n30\n0.0\n40\n2.5\n1\nB{} {} {:.1}deg R{:.1} BA={:.2}",
            b.bend_id, b.direction, b.angle_deg, b.inner_radius_mm, b.bend_allowance_mm
        );
        entity_count += 1;
    }

    // Annotate title & PEM callouts
    let _ = writeln!(
        dxf,
        "0\nTEXT\n8\nANNOTATIONS\n10\n0.0\n20\n-8.0\n30\n0.0\n40\n3.5\n1\nSOLID STUDIO FLAT PATTERN | {part_id} | {:?} t={thickness_mm:.2}mm K={k_factor:.2} | BLANK {:.1}x{:.1}mm | BENDS={} HOLES={}",
        material, blank_size_mm[0], blank_size_mm[1], bends.len(), pems.len()
    );
    entity_count += 1;

    for pem in pems {
        let _ = writeln!(
            dxf,
            "0\nTEXT\n8\nANNOTATIONS\n10\n{:.3}\n20\n{:.3}\n30\n0.0\n40\n2.0\n1\nD{:.2} {}",
            pem.center_2d_mm[0] + 1.5,
            pem.center_2d_mm[1] + 1.5,
            pem.hole_diameter_mm,
            pem.pem_code
        );
        entity_count += 1;
    }

    let _ = writeln!(dxf, "0\nENDSEC\n0\nEOF");
    (dxf, entity_count)
}

/// Analyze any 3D mesh as a sheet-metal part, detect bends, unfold into a 2D flat pattern
/// with K-factor Bend Allowance, audit PEM fasteners, estimate cost, and generate ASCII `.dxf`.
pub fn analyze_and_unfold(
    mesh: &[Triangle],
    req: &SheetMetalRequest,
) -> Result<SheetMetalReport, String> {
    let (lo, hi) = bounds(mesh)?;
    let (k_default, min_r_mult, density, sheet_cny_kg, laser_rate_m) = req.material.spec();
    let total_area: f64 = mesh.iter().map(|t| unit_n_area(t).1).sum();

    let clusters = cluster_planar_faces(mesh);
    let (detected_t, coverage_pct, thickness_pairs) = detect_sheet_thickness(&clusters, total_area);
    let is_native_sheet = coverage_pct >= 30.0 && !thickness_pairs.is_empty();
    let thickness = req
        .thickness_override_mm
        .unwrap_or(if is_native_sheet { detected_t } else { 2.0 })
        .clamp(0.4, 8.0);
    let k_factor = req.k_factor_override.unwrap_or(k_default).clamp(0.2, 0.55);
    let inner_r = req
        .inner_radius_override_mm
        .unwrap_or_else(|| (thickness * min_r_mult).max(1.0))
        .clamp(0.5, 25.0);

    // Pick outer-skin panels (one representative face from each thickness pair, plus major planar faces)
    let mut panel_ids: Vec<usize> = Vec::new();
    let mut used_in_pair: HashSet<usize> = HashSet::new();
    for &(i, j, _) in &thickness_pairs {
        if !used_in_pair.contains(&i) && !used_in_pair.contains(&j) {
            // Keep the larger (or outer-facing) panel of each sheet wall pair
            let keep = if clusters[i].area_mm2 >= clusters[j].area_mm2 { i } else { j };
            panel_ids.push(keep);
            used_in_pair.insert(i);
            used_in_pair.insert(j);
        }
    }
    if panel_ids.is_empty() && !clusters.is_empty() {
        panel_ids.push(0);
    }

    // Build panel adjacency by proximity of vertices between panels whose normals meet at 15°..165°
    let mut panel_verts: HashMap<usize, Vec<[f64; 3]>> = HashMap::new();
    for &pid in &panel_ids {
        let mut pts = Vec::new();
        for &ti in &clusters[pid].tris {
            for &p in &mesh[ti] {
                pts.push([p[0] as f64, p[1] as f64, p[2] as f64]);
            }
        }
        panel_verts.insert(pid, pts);
    }

    struct RawBendEdge {
        a: usize,
        b: usize,
        angle_deg: f64,
        direction: &'static str,
        seam_p0: [f64; 3],
        seam_p1: [f64; 3],
    }

    let mut raw_bends: Vec<RawBendEdge> = Vec::new();
    let seam_tol = (thickness as f64 * 2.4 + inner_r as f64 * 2.0).max(3.5);
    for idx_a in 0..panel_ids.len() {
        for idx_b in (idx_a + 1)..panel_ids.len() {
            let pa = panel_ids[idx_a];
            let pb = panel_ids[idx_b];
            let ca = &clusters[pa];
            let cb = &clusters[pb];
            let cos_ang = dot3(ca.normal, cb.normal).clamp(-1.0, 1.0);
            let angle_deg = cos_ang.acos().to_degrees();
            if !(15.0..=165.0).contains(&angle_deg) {
                continue;
            }
            // Collect points from panel A close to panel B's plane AND close to panel B's bbox
            let mut seam_pts = Vec::new();
            for &p in &panel_verts[&pa] {
                let d_plane = (dot3(cb.normal, p) - cb.offset).abs();
                if d_plane <= seam_tol
                    && (0..3).all(|k| {
                        p[k] >= cb.bbox_min[k] - seam_tol && p[k] <= cb.bbox_max[k] + seam_tol
                    })
                {
                    seam_pts.push(p);
                }
            }
            if seam_pts.len() < 2 {
                continue;
            }
            // Line direction along intersection of the two planes: `cross(na, nb)`
            let line_dir = normalize3(cross3(ca.normal, cb.normal));
            let mut t_min = f64::INFINITY;
            let mut t_max = f64::NEG_INFINITY;
            let mut p_min = seam_pts[0];
            let mut p_max = seam_pts[0];
            for &p in &seam_pts {
                let proj = dot3(p, line_dir);
                if proj < t_min {
                    t_min = proj;
                    p_min = p;
                }
                if proj > t_max {
                    t_max = proj;
                    p_max = p;
                }
            }
            if (t_max - t_min) < 4.0 {
                continue;
            }
            // Bend UP if panel B's centroid lies on the +normal side of panel A
            let to_b = [
                cb.centroid[0] - ca.centroid[0],
                cb.centroid[1] - ca.centroid[1],
                cb.centroid[2] - ca.centroid[2],
            ];
            let direction = if dot3(to_b, ca.normal) >= 0.0 {
                "UP"
            } else {
                "DOWN"
            };
            raw_bends.push(RawBendEdge {
                a: pa,
                b: pb,
                angle_deg,
                direction,
                seam_p0: p_min,
                seam_p1: p_max,
            });
        }
    }

    // BFS Unfolding Tree starting at largest panel (root)
    let mut outer_loops_2d: Vec<Vec<[f32; 2]>> = Vec::new();
    let mut hole_loops_2d: Vec<Vec<[f32; 2]>> = Vec::new();
    let mut bends: Vec<SheetBend> = Vec::new();

    if let Some(&root_id) = panel_ids.first() {
        let root = &clusters[root_id];
        let (u0, v0) = ortho_basis(root.normal);
        let root_loops = extract_planar_loops_2d(mesh, &root.tris, root.centroid, u0, v0);
        // Largest area loop is outer boundary; interior loops are holes/cutouts
        let mut sorted_root: Vec<(f64, Vec<[f64; 2]>)> = root_loops
            .into_iter()
            .map(|l| (signed_area(&l).abs(), l))
            .collect();
        sorted_root.sort_by(|a, b| b.0.total_cmp(&a.0));

        if let Some((_, outer)) = sorted_root.first() {
            outer_loops_2d.push(outer.iter().map(|p| [p[0] as f32, p[1] as f32]).collect());
        } else {
            // Clean rectangular fallback from bbox in root plane
            let w = (hi[0] - lo[0]).max(1.0);
            let h = (hi[1] - lo[1]).max(1.0);
            outer_loops_2d.push(vec![
                [-0.5 * w, -0.5 * h],
                [0.5 * w, -0.5 * h],
                [0.5 * w, 0.5 * h],
                [-0.5 * w, 0.5 * h],
            ]);
        }
        for (_, hole) in sorted_root.iter().skip(1) {
            if hole.len() >= 3 {
                hole_loops_2d.push(hole.iter().map(|p| [p[0] as f32, p[1] as f32]).collect());
            }
        }

        // Unfold directly attached flanges across bend edges with exact K-factor Bend Allowance!
        let mut unfolded: HashSet<usize> = HashSet::from([root_id]);
        for rb in &raw_bends {
            let (parent_id, child_id) = if unfolded.contains(&rb.a) && !unfolded.contains(&rb.b) {
                (rb.a, rb.b)
            } else if unfolded.contains(&rb.b) && !unfolded.contains(&rb.a) {
                (rb.b, rb.a)
            } else {
                continue;
            };
            unfolded.insert(child_id);
            let child = &clusters[child_id];
            let parent = &clusters[parent_id];

            // Project bend seam onto root 2D plane
            let proj_root = |p: [f64; 3]| -> [f64; 2] {
                let rel = [
                    p[0] - root.centroid[0],
                    p[1] - root.centroid[1],
                    p[2] - root.centroid[2],
                ];
                [dot3(rel, u0), dot3(rel, v0)]
            };
            let s0 = proj_root(rb.seam_p0);
            let s1 = proj_root(rb.seam_p1);
            let bend_len = (s1[0] - s0[0]).hypot(s1[1] - s0[1]).max(1.0);

            // Bend Allowance & Bend Deduction formulas
            let ang_rad = rb.angle_deg.to_radians();
            let ba = ang_rad * (inner_r as f64 + k_factor as f64 * thickness as f64);
            let sb = (inner_r as f64 + thickness as f64) * (0.5 * ang_rad).tan();
            let bd = (2.0 * sb - ba).max(0.0);

            // Unfold flange footprint outward perpendicular to bend line by effective flat flange length
            let seam_mid = [0.5 * (s0[0] + s1[0]), 0.5 * (s0[1] + s1[1])];
            let dir_s = [(s1[0] - s0[0]) / bend_len, (s1[1] - s0[1]) / bend_len];
            let mut out_dir = [-dir_s[1], dir_s[0]];
            // Point outward away from parent centroid
            let p_cent_2d = proj_root(parent.centroid);
            let from_parent = [seam_mid[0] - p_cent_2d[0], seam_mid[1] - p_cent_2d[1]];
            if out_dir[0] * from_parent[0] + out_dir[1] * from_parent[1] < 0.0 {
                out_dir = [-out_dir[0], -out_dir[1]];
            }

            // Compute child flange height perpendicular to seam
            let child_span = (child.area_mm2 / bend_len).max(thickness as f64 * 2.0);
            let flat_ext = (child_span - 0.5 * bd).max(thickness as f64 * 1.5);
            let f_poly = vec![
                [s0[0] as f32, s0[1] as f32],
                [s1[0] as f32, s1[1] as f32],
                [(s1[0] + out_dir[0] * flat_ext) as f32, (s1[1] + out_dir[1] * flat_ext) as f32],
                [(s0[0] + out_dir[0] * flat_ext) as f32, (s0[1] + out_dir[1] * flat_ext) as f32],
            ];
            outer_loops_2d.push(f_poly);

            bends.push(SheetBend {
                bend_id: bends.len() + 1,
                direction: rb.direction.to_string(),
                angle_deg: r2(rb.angle_deg as f32),
                inner_radius_mm: r2(inner_r),
                k_factor: r2(k_factor),
                bend_allowance_mm: r2(ba as f32),
                bend_deduction_mm: r2(bd as f32),
                line_start_2d: [r2(s0[0] as f32), r2(s0[1] as f32)],
                line_end_2d: [r2(s1[0] as f32), r2(s1[1] as f32)],
                length_mm: r2(bend_len as f32),
            });
        }
    } else {
        let w = (hi[0] - lo[0]).max(1.0);
        let h = (hi[1] - lo[1]).max(1.0);
        outer_loops_2d.push(vec![[0.0, 0.0], [w, 0.0], [w, h], [0.0, h]]);
    }

    // Shift flat pattern coordinates so bottom-left sits cleanly at (0, 0) for laser CAM!
    let mut fmin = [f32::INFINITY; 2];
    let mut fmax = [f32::NEG_INFINITY; 2];
    for poly in outer_loops_2d.iter().chain(hole_loops_2d.iter()) {
        for &p in poly {
            fmin[0] = fmin[0].min(p[0]);
            fmin[1] = fmin[1].min(p[1]);
            fmax[0] = fmax[0].max(p[0]);
            fmax[1] = fmax[1].max(p[1]);
        }
    }
    if !fmin[0].is_finite() {
        fmin = [0.0, 0.0];
        fmax = [(hi[0] - lo[0]).max(1.0), (hi[1] - lo[1]).max(1.0)];
    }
    for poly in outer_loops_2d.iter_mut().chain(hole_loops_2d.iter_mut()) {
        for p in poly {
            p[0] = r2(p[0] - fmin[0]);
            p[1] = r2(p[1] - fmin[1]);
        }
    }
    for b in &mut bends {
        b.line_start_2d = [r2(b.line_start_2d[0] - fmin[0]), r2(b.line_start_2d[1] - fmin[1])];
        b.line_end_2d = [r2(b.line_end_2d[0] - fmin[0]), r2(b.line_end_2d[1] - fmin[1])];
    }
    let flat_blank_size_mm = [r2((fmax[0] - fmin[0]).max(1.0)), r2((fmax[1] - fmin[1]).max(1.0))];
    let flat_area_cm2 = r2((flat_blank_size_mm[0] * flat_blank_size_mm[1]) / 100.0);

    // Detect circular holes & map PEM self-clinching fasteners
    let mut pem_callouts = Vec::new();
    let mut dfm_warnings = Vec::new();
    if !is_native_sheet {
        dfm_warnings.push(format!(
            "原模型非均匀薄板（薄壁覆盖 {:.0}%），已按指定厚度 {thickness:.1} mm 提取主平面展开轮廓",
            coverage_pct
        ));
    }
    if inner_r + 0.05 < thickness * min_r_mult {
        dfm_warnings.push(format!(
            "折弯内圆角 R{inner_r:.2} mm 小于 {} 最小安全半径 {:.2} mm，外侧有开裂风险",
            req.material.label(),
            thickness * min_r_mult
        ));
    }

    for (hi_idx, hloop) in hole_loops_2d.iter().enumerate() {
        let mut cx = 0.0_f64;
        let mut cy = 0.0_f64;
        for &p in hloop {
            cx += p[0] as f64;
            cy += p[1] as f64;
        }
        cx /= hloop.len() as f64;
        cy /= hloop.len() as f64;
        let radii: Vec<f64> = hloop
            .iter()
            .map(|p| (p[0] as f64 - cx).hypot(p[1] as f64 - cy))
            .collect();
        let mean_r = radii.iter().sum::<f64>() / radii.len() as f64;
        let max_dev = radii.iter().map(|r| (r - mean_r).abs()).fold(0.0_f64, f64::max);
        let dia = (2.0 * mean_r) as f32;
        if dia >= 1.2 && dia <= 30.0 && max_dev <= (mean_r * 0.12).max(0.15) {
            let (code, kind, req_edge) = map_pem_fastener(dia, thickness);
            // Distance to closest outer segment
            let mut min_edge = f64::INFINITY;
            for outer in &outer_loops_2d {
                for i in 0..outer.len() {
                    let a = [outer[i][0] as f64, outer[i][1] as f64];
                    let b = [
                        outer[(i + 1) % outer.len()][0] as f64,
                        outer[(i + 1) % outer.len()][1] as f64,
                    ];
                    min_edge = min_edge.min(point_to_seg_dist([cx, cy], a, b));
                }
            }
            let edge_ok = min_edge as f32 >= req_edge;
            if !edge_ok {
                dfm_warnings.push(format!(
                    "孔 #{} (Ø{dia:.2} mm · {code}) 距边缘仅 {:.1} mm（建议 >= {req_edge:.1} mm 防胀裂）",
                    hi_idx + 1,
                    min_edge
                ));
            }
            if dia < thickness {
                dfm_warnings.push(format!(
                    "孔 #{} (Ø{dia:.2} mm) 孔径小于板厚 {thickness:.1} mm，冲压/激光切割挂渣风险高",
                    hi_idx + 1
                ));
            }
            for b in &bends {
                let d_bend = point_to_seg_dist(
                    [cx, cy],
                    [b.line_start_2d[0] as f64, b.line_start_2d[1] as f64],
                    [b.line_end_2d[0] as f64, b.line_end_2d[1] as f64],
                ) as f32;
                let min_bend_clear = 2.0 * thickness + inner_r + dia * 0.5;
                if d_bend < min_bend_clear {
                    dfm_warnings.push(format!(
                        "孔 #{} 距折弯线 B{} 仅 {d_bend:.1} mm（< {min_bend_clear:.1} mm），折弯易拉椭圆",
                        hi_idx + 1,
                        b.bend_id
                    ));
                }
            }
            pem_callouts.push(PemFastenerCallout {
                hole_id: pem_callouts.len() + 1,
                center_2d_mm: [r2(cx as f32), r2(cy as f32)],
                hole_diameter_mm: r2(dia),
                pem_code: code.to_string(),
                pem_kind: kind.to_string(),
                min_edge_dist_mm: r2(min_edge as f32),
                edge_clearance_ok: edge_ok,
            });
        }
    }

    let laser_cut_perimeter_mm = r2(
        outer_loops_2d.iter().map(|l| loop_perimeter(l)).sum::<f32>()
            + hole_loops_2d.iter().map(|l| loop_perimeter(l)).sum::<f32>(),
    );

    // Export real AutoCAD ASCII DXF
    let (dxf_content, dxf_entity_count) = export_flat_pattern_dxf(
        &req.part_id,
        req.material,
        thickness,
        k_factor,
        flat_blank_size_mm,
        &outer_loops_2d,
        &hole_loops_2d,
        &bends,
        &pem_callouts,
    );
    let dxf_sha256 = format!("{:x}", Sha256::digest(dxf_content.as_bytes()));

    // Cost & Lead-Time Model
    let qty = req.batch_qty.max(1);
    let qty_disc = if qty >= 1000 {
        0.68
    } else if qty >= 200 {
        0.78
    } else if qty >= 50 {
        0.88
    } else {
        1.0
    };
    let blank_vol_cm3 = (flat_blank_size_mm[0] as f64
        * flat_blank_size_mm[1] as f64
        * thickness as f64)
        / 1000.0;
    let blank_mass_g = r2d(blank_vol_cm3 * density * 1.18); // 18% sheet nesting scrap
    let material_cny = r2d((blank_mass_g / 1000.0) * sheet_cny_kg);
    let pierces = outer_loops_2d.len() + hole_loops_2d.len();
    let laser_cut_cny = r2d(
        ((laser_cut_perimeter_mm as f64 / 1000.0) * laser_rate_m + pierces as f64 * 0.18 + 1.2)
            * qty_disc,
    );
    let bending_cny = if bends.is_empty() {
        0.0
    } else {
        r2d((bends.len() as f64 * 1.15 * qty_disc) + (35.0 / qty as f64))
    };
    let pem_count = pem_callouts
        .iter()
        .filter(|p| p.pem_kind != "标准光孔")
        .count();
    let pem_hardware_cny = r2d(pem_count as f64 * 0.85);
    let finish_cny = r2d((flat_area_cm2 as f64 * 0.012 + 1.5) * qty_disc);
    let unit_cost_cny = r2d(material_cny + laser_cut_cny + bending_cny + pem_hardware_cny + finish_cny);
    let cost = SheetMetalCost {
        batch_qty: qty,
        blank_mass_g,
        material_cny,
        laser_cut_cny,
        bending_cny,
        pem_hardware_cny,
        finish_cny,
        unit_cost_cny,
        tooling_cost_cny: 0.0, // Soft tooling: fiber laser + CNC press brake standard V-dies
        lead_time_days: if bends.is_empty() { 3 } else { 5 },
    };

    Ok(SheetMetalReport {
        part_id: req.part_id.clone(),
        material: req.material,
        material_label: req.material.label().to_string(),
        is_native_sheet_metal: is_native_sheet,
        detected_thickness_mm: r2(detected_t),
        thickness_mm: r2(thickness),
        k_factor: r2(k_factor),
        inner_bend_radius_mm: r2(inner_r),
        planar_panel_count: panel_ids.len(),
        bend_count: bends.len(),
        bends,
        hole_count: hole_loops_2d.len(),
        pem_callouts,
        flat_blank_size_mm,
        flat_area_cm2,
        laser_cut_perimeter_mm,
        outer_loops_2d,
        hole_loops_2d,
        dfm_warnings,
        cost,
        dxf_content,
        dxf_sha256,
        dxf_entity_count,
    })
}

/// Build a true watertight 3D bent sheet-metal deck/bracket (base plate + 2 bent 90° side flanges + optional mounting holes)
/// centered on `center_xy` at bottom `z0`, ready for 3D preview, K-factor unfolding, and laser DXF export!
pub fn build_bent_sheet_bracket(
    width_x: f32,
    length_y: f32,
    thickness_mm: f32,
    flange_height_mm: f32,
    hole_xy_dia: &[([f32; 2], f32)],
) -> Result<Vec<Triangle>, String> {
    use makepad_csg_cad::{self as cad, extrude, Region};
    let w = width_x.clamp(15.0, 1200.0) as f64;
    let l = length_y.clamp(15.0, 1200.0) as f64;
    let t = thickness_mm.clamp(0.8, 6.0) as f64;
    let fh = flange_height_mm.clamp(0.0, 120.0) as f64;

    // 1. Base plate in XY with optional mounting/PEM holes
    let mut base_reg = Region::rect(w, l);
    for &([hx, hy], dia) in hole_xy_dia {
        let r = (dia as f64 * 0.5).clamp(0.6, 20.0);
        if (hx as f64).abs() + r < 0.5 * w - t - 1.0 && (hy as f64).abs() + r < 0.5 * l - 1.0 {
            base_reg.holes.push(
                (0..24)
                    .map(|i| {
                        let ang = -(i as f64) * 2.0 * PI / 24.0;
                        [hx as f64 + r * ang.cos(), hy as f64 + r * ang.sin()]
                    })
                    .collect(),
            );
        }
    }
    let mut mesh = extrude(&[base_reg], t, 0.0, false)?;

    // 2. Add two 90° bent mounting flanges on ±X edges with clean non-coplanar boolean overlap
    if fh >= t * 2.0 {
        for sign in [-1.0_f64, 1.0_f64] {
            let fx = sign * (0.5 * w - 0.5 * t - 0.02);
            let flange_reg =
                Region::rect(t, l - 0.04).transformed(|p| [p[0] + fx, p[1]]);
            let mut flange = extrude(&[flange_reg], fh, 0.0, false)?;
            for v in &mut flange.vertices {
                v.z += t * 0.45;
            }
            mesh = cad::union(&mesh, &flange);
        }
    }

    let raw_tris: Vec<Triangle> = mesh
        .triangles
        .iter()
        .map(|tri| {
            tri.map(|i| {
                let v = mesh.vertices[i as usize];
                [v.x as f32, v.y as f32, v.z as f32]
            })
        })
        .collect();
    let diag = crate::repair::diagnose_mesh(&raw_tris);
    if diag.is_watertight && diag.non_manifold_edges == 0 && diag.boundary_edges == 0 {
        Ok(raw_tris)
    } else {
        Ok(crate::repair::repair_mesh(
            &raw_tris,
            crate::repair::RepairOptions::default(),
        )?
        .triangles)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sheet_metal_unfolds_u_bracket_detects_bends_pems_and_exports_valid_dxf() {
        let holes = [
            ([-40.0, -25.0], 4.2_f32), // PEM CLS-M3
            ([40.0, -25.0], 4.2_f32),
            ([-40.0, 25.0], 4.2_f32),
            ([40.0, 25.0], 4.2_f32),
        ];
        let tris = build_bent_sheet_bracket(140.0, 90.0, 2.0, 18.0, &holes).unwrap();
        let req = SheetMetalRequest {
            part_id: "base_top_deck".into(),
            material: SheetMaterial::Al5052H32,
            batch_qty: 200,
            ..Default::default()
        };
        let rep = analyze_and_unfold(&tris, &req).unwrap();
        assert!(rep.is_native_sheet_metal);
        assert!((rep.detected_thickness_mm - 2.0).abs() < 0.25);
        assert_eq!(rep.bend_count, 2, "bends: {:?}", rep.bends);
        assert_eq!(rep.pem_callouts.len(), 4, "pems: {:?}", rep.pem_callouts);
        assert!(rep.pem_callouts.iter().all(|p| p.pem_code == "PEM CLS-M3"));
        assert!(rep.flat_blank_size_mm[0] > 160.0, "blank={:?}", rep.flat_blank_size_mm);
        assert!(rep.dxf_content.contains("CUT_OUTER"));
        assert!(rep.dxf_content.contains("CUT_HOLES"));
        assert!(rep.dxf_content.contains("BEND_UP") || rep.dxf_content.contains("BEND_DOWN"));
        assert!(rep.dxf_content.ends_with("EOF\n"));
        assert!(rep.cost.unit_cost_cny > 0.0 && rep.cost.tooling_cost_cny == 0.0);
    }
}
