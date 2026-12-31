//! Pure-Rust CNC 3D Automatic Feature Recognition (AFR), Multi-Op CAM Toolpath
//! Generation (Face Milling, Z-Level Contour Roughing/Finishing, G83 Peck Drilling),
//! and ISO Fanuc / GRBL G-Code Post-Processor.
//!
//! Operates universally on any 3D triangle mesh in millimetres with zero external dependencies.

use crate::{bounds, dfm, dot, minus, normal, Point, Triangle};
use makepad_csg_math::dvec3;
use makepad_csg_mesh::bvh::Bvh;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::collections::{HashMap, VecDeque};
use std::f64::consts::PI;
use std::fmt::Write as _;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CncMaterial {
    #[default]
    Al6061T6,
    Al7075T6,
    Sus304,
    Pom,
    BrassC360,
}

impl CncMaterial {
    pub fn parse_loose(s: &str) -> Self {
        let lower = s.trim().to_ascii_lowercase();
        if lower.contains("7075") {
            Self::Al7075T6
        } else if lower.contains("304") || lower.contains("steel") || lower.contains("sus") {
            Self::Sus304
        } else if lower.contains("pom") || lower.contains("delrin") || lower.contains("acetal") {
            Self::Pom
        } else if lower.contains("brass") || lower.contains("c360") || lower.contains("铜") {
            Self::BrassC360
        } else {
            Self::Al6061T6
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Al6061T6 => "AL 6061-T6 铝合金",
            Self::Al7075T6 => "AL 7075-T6 航空铝",
            Self::Sus304 => "SUS 304 不锈钢",
            Self::Pom => "POM 赛钢",
            Self::BrassC360 => "C360 黄铜",
        }
    }

    /// Surface cutting speed Vc (m/min), chip load fz (mm/tooth), min safe wall (mm), density (g/cm³), cost factor.
    pub fn cutting_spec(self) -> (f64, f64, f32, f64, f64) {
        match self {
            Self::Al6061T6 => (240.0, 0.055, 0.8, 2.70, 1.00),
            Self::Al7075T6 => (210.0, 0.048, 0.8, 2.81, 1.25),
            Self::Sus304 => (75.0, 0.030, 1.2, 7.93, 2.15),
            Self::Pom => (280.0, 0.070, 1.2, 1.41, 0.80),
            Self::BrassC360 => (190.0, 0.050, 0.9, 8.50, 1.45),
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PostProcessor {
    #[default]
    Fanuc,
    Grbl,
}

impl PostProcessor {
    pub fn parse_loose(s: &str) -> Self {
        if s.trim().to_ascii_lowercase().contains("grbl") {
            Self::Grbl
        } else {
            Self::Fanuc
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct CncHoleFeature {
    pub id: usize,
    pub axis: String,
    pub center_mm: [f32; 3],
    pub diameter_mm: f32,
    pub depth_mm: f32,
    pub ld_ratio: f32,
    pub through: bool,
    pub deep_hole_warning: bool,
    pub undersize_for_mill: bool,
    pub fastener_match: Option<String>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct CncPocketFeature {
    pub id: usize,
    pub kind: String, // "pocket" | "slot" | "step_ledge"
    pub floor_z_mm: f32,
    pub depth_mm: f32,
    pub width_mm: f32,
    pub length_mm: f32,
    pub area_cm2: f32,
    pub center_mm: [f32; 3],
    pub deep_pocket_warning: bool,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct CncAfrReport {
    pub material: CncMaterial,
    pub material_label: String,
    pub tool_diameter_mm: f32,
    pub bbox_size_mm: [f32; 3],
    pub stock_size_mm: [f32; 3],
    pub part_volume_cm3: f64,
    pub stock_volume_cm3: f64,
    pub material_removal_pct: f64,
    pub holes: Vec<CncHoleFeature>,
    pub pockets: Vec<CncPocketFeature>,
    pub sharp_internal_corner_count: usize,
    pub min_internal_radius_mm: Option<f32>,
    pub min_wall_mm: f32,
    pub thin_wall_face_count: usize,
    pub undercut_face_count: usize,
    pub undercut_area_cm2: f32,
    pub oblique_area_pct: f32,
    pub recommended_setups: u8,
    pub recommended_machine: String,
    pub dfm_warnings: Vec<String>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct CncCamRequest {
    pub part_id: String,
    pub material: CncMaterial,
    pub rough_tool_dia_mm: f32,
    pub finish_tool_dia_mm: f32,
    pub stock_xy_margin_mm: f32,
    pub stock_top_margin_mm: f32,
    pub finish_allowance_mm: f32,
    pub stepdown_mm: f32,
    pub post_processor: PostProcessor,
}

impl Default for CncCamRequest {
    fn default() -> Self {
        Self {
            part_id: "part".into(),
            material: CncMaterial::Al6061T6,
            rough_tool_dia_mm: 6.0,
            finish_tool_dia_mm: 3.0,
            stock_xy_margin_mm: 3.0,
            stock_top_margin_mm: 1.5,
            finish_allowance_mm: 0.25,
            stepdown_mm: 2.5,
            post_processor: PostProcessor::Fanuc,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ToolpathMoveKind {
    Rapid,
    Face,
    Rough,
    Finish,
    Drill,
}

#[derive(Clone, Copy, Debug, Serialize, Deserialize)]
pub struct CncToolpathSegment {
    pub start: [f32; 3],
    pub end: [f32; 3],
    pub kind: ToolpathMoveKind,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct CncOpSummary {
    pub op_index: usize,
    pub name: String,
    pub tool_number: u8,
    pub tool_desc: String,
    pub spindle_rpm: u32,
    pub feed_mm_min: u32,
    pub cut_length_mm: f64,
    pub est_time_min: f64,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct CncCamResult {
    pub part_id: String,
    pub material: CncMaterial,
    pub post_processor: PostProcessor,
    pub afr: CncAfrReport,
    pub operations: Vec<CncOpSummary>,
    pub segments: Vec<CncToolpathSegment>,
    pub gcode: String,
    pub gcode_sha256: String,
    pub gcode_line_count: usize,
    pub cutting_length_mm: f64,
    pub rapid_length_mm: f64,
    pub est_cycle_time_min: f64,
    pub est_unit_cost_cny: f64,
}

fn r2(v: f64) -> f64 {
    (v * 100.0).round() / 100.0
}

fn r3f(v: f32) -> f32 {
    (v * 1000.0).round() / 1000.0
}

fn match_metric_fastener(dia_mm: f32) -> Option<String> {
    let table: &[(f32, f32, &str)] = &[
        (1.6, 0.12, "M2 螺纹底孔"),
        (2.2, 0.15, "M2 通孔"),
        (2.05, 0.12, "M2.5 螺纹底孔"),
        (2.7, 0.15, "M2.5 通孔"),
        (2.5, 0.12, "M3 螺纹底孔"),
        (3.2, 0.22, "M3 标准通孔"),
        (3.3, 0.12, "M4 螺纹底孔"),
        (4.3, 0.25, "M4 标准通孔"),
        (4.2, 0.12, "M5 螺纹底孔"),
        (5.3, 0.25, "M5 标准通孔"),
        (5.0, 0.15, "M6 螺纹底孔"),
        (6.4, 0.25, "M6 标准通孔"),
        (8.4, 0.30, "M8 标准通孔"),
        (10.5, 0.35, "M10 标准通孔"),
    ];
    for &(nom, tol, lbl) in table {
        if (dia_mm - nom).abs() <= tol {
            return Some(lbl.to_string());
        }
    }
    None
}

/// Algebraic Kåsa circle fit in 2D: returns `(cx, cy, radius, rms_residual)`.
fn fit_circle_2d(pts: &[[f64; 2]]) -> Option<(f64, f64, f64, f64)> {
    if pts.len() < 6 {
        return None;
    }
    let n = pts.len() as f64;
    let mx = pts.iter().map(|p| p[0]).sum::<f64>() / n;
    let my = pts.iter().map(|p| p[1]).sum::<f64>() / n;

    let mut suu = 0.0;
    let mut suv = 0.0;
    let mut svv = 0.0;
    let mut suuu = 0.0;
    let mut svvv = 0.0;
    let mut suvv = 0.0;
    let mut svuu = 0.0;
    for p in pts {
        let u = p[0] - mx;
        let v = p[1] - my;
        let uu = u * u;
        let vv = v * v;
        suu += uu;
        suv += u * v;
        svv += vv;
        suuu += uu * u;
        svvv += vv * v;
        suvv += u * vv;
        svuu += v * uu;
    }
    let det = suu * svv - suv * suv;
    if det.abs() < 1e-10 {
        return None;
    }
    let b1 = 0.5 * (suuu + suvv);
    let b2 = 0.5 * (svvv + svuu);
    let uc = (b1 * svv - b2 * suv) / det;
    let vc = (suu * b2 - suv * b1) / det;
    let r2_val = uc * uc + vc * vc + (suu + svv) / n;
    if !r2_val.is_finite() || r2_val <= 1e-6 {
        return None;
    }
    let rad = r2_val.sqrt();
    let cx = mx + uc;
    let cy = my + vc;
    let rms = (pts
        .iter()
        .map(|p| {
            let d = (p[0] - cx).hypot(p[1] - cy) - rad;
            d * d
        })
        .sum::<f64>()
        / n)
        .sqrt();
    Some((cx, cy, rad, rms))
}

fn tri_unit_normal(t: &Triangle) -> ([f64; 3], f64) {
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

fn tri_centroid(t: &Triangle) -> [f64; 3] {
    [
        (t[0][0] as f64 + t[1][0] as f64 + t[2][0] as f64) / 3.0,
        (t[0][1] as f64 + t[1][1] as f64 + t[2][1] as f64) / 3.0,
        (t[0][2] as f64 + t[1][2] as f64 + t[2][2] as f64) / 3.0,
    ]
}

fn vkey(p: Point) -> [i64; 3] {
    [
        (p[0] as f64 * 200.0).round() as i64,
        (p[1] as f64 * 200.0).round() as i64,
        (p[2] as f64 * 200.0).round() as i64,
    ]
}

/// Recognize cylindrical bores along Z, X, and Y axes on arbitrary 3D meshes.
fn detect_cylindrical_holes(
    mesh: &[Triangle],
    bvh: &Bvh,
    lo: Point,
    hi: Point,
    tool_dia_mm: f32,
) -> Vec<CncHoleFeature> {
    let mut holes = Vec::<CncHoleFeature>::new();

    // Precompute vertex-to-face adjacency using 0.005 mm quantized vertex keys
    let mut vert_faces: HashMap<[i64; 3], Vec<usize>> = HashMap::new();
    for (ti, t) in mesh.iter().enumerate() {
        for &p in t {
            vert_faces.entry(vkey(p)).or_default().push(ti);
        }
    }

    let axes: [(usize, &str, [f64; 3]); 3] = [
        (2, "Z", [0.0, 0.0, 1.0]),
        (0, "X", [1.0, 0.0, 0.0]),
        (1, "Y", [0.0, 1.0, 0.0]),
    ];

    for (ax, ax_name, ax_vec) in axes {
        let u_ax = (ax + 1) % 3;
        let v_ax = (ax + 2) % 3;

        // Mark triangles whose normal is nearly perpendicular to `ax` (vertical cylinder walls)
        let mut is_wall = vec![false; mesh.len()];
        let mut normals = vec![[0.0_f64; 3]; mesh.len()];
        for (ti, t) in mesh.iter().enumerate() {
            let (n, area) = tri_unit_normal(t);
            normals[ti] = n;
            if area > 1e-5 && n[ax].abs() < 0.14 {
                is_wall[ti] = true;
            }
        }

        // BFS connected components among wall triangles whose normals vary smoothly (curved walls)
        let mut visited = vec![false; mesh.len()];
        for start in 0..mesh.len() {
            if !is_wall[start] || visited[start] {
                continue;
            }
            let mut comp = Vec::new();
            let mut queue = VecDeque::new();
            visited[start] = true;
            queue.push_back(start);

            while let Some(cur) = queue.pop_front() {
                comp.push(cur);
                let nc = normals[cur];
                for &p in &mesh[cur] {
                    if let Some(nbrs) = vert_faces.get(&vkey(p)) {
                        for &nb in nbrs {
                            if !visited[nb] && is_wall[nb] {
                                // Smooth transition across cylinder facets (up to 48 deg per facet)
                                let dp = nc[0] * normals[nb][0]
                                    + nc[1] * normals[nb][1]
                                    + nc[2] * normals[nb][2];
                                if dp > 0.66 {
                                    visited[nb] = true;
                                    queue.push_back(nb);
                                }
                            }
                        }
                    }
                }
            }

            if comp.len() < 8 {
                continue;
            }

            // Deduplicate projected 2D points in the perpendicular (u, v) plane
            let mut uv_map: HashMap<[i64; 2], [f64; 2]> = HashMap::new();
            let mut ax_min = f64::INFINITY;
            let mut ax_max = f64::NEG_INFINITY;
            for &ti in &comp {
                for &p in &mesh[ti] {
                    let u = p[u_ax] as f64;
                    let v = p[v_ax] as f64;
                    let w = p[ax] as f64;
                    ax_min = ax_min.min(w);
                    ax_max = ax_max.max(w);
                    let k = [(u * 100.0).round() as i64, (v * 100.0).round() as i64];
                    uv_map.entry(k).or_insert([u, v]);
                }
            }
            let depth = ax_max - ax_min;
            if depth < 0.8 || uv_map.len() < 8 {
                continue;
            }
            let pts: Vec<[f64; 2]> = uv_map.into_values().collect();
            let Some((cu, cv, rad, rms)) = fit_circle_2d(&pts) else {
                continue;
            };
            let dia = 2.0 * rad;
            if !(1.2..=80.0).contains(&dia) {
                continue;
            }
            if rms > (rad * 0.045).max(0.08) {
                continue;
            }

            // Verify angular coverage (>= 220 deg) so flat/slight fillets aren't misclassified as holes
            let mut angles: Vec<f64> = pts
                .iter()
                .map(|p| (p[1] - cv).atan2(p[0] - cu))
                .collect();
            angles.sort_by(|a, b| a.total_cmp(b));
            let mut max_gap = (angles[0] + 2.0 * PI) - *angles.last().unwrap();
            for w in angles.windows(2) {
                max_gap = max_gap.max(w[1] - w[0]);
            }
            let span_deg = (2.0 * PI - max_gap).to_degrees();
            if span_deg < 220.0 {
                continue;
            }

            // Verify normals point INWARD toward cylinder center (true internal bore, not outer boss!)
            let mut inward_votes = 0usize;
            for &ti in &comp {
                let c = tri_centroid(&mesh[ti]);
                let to_center_u = cu - c[u_ax];
                let to_center_v = cv - c[v_ax];
                let len = to_center_u.hypot(to_center_v).max(1e-9);
                let dp = (to_center_u * normals[ti][u_ax] + to_center_v * normals[ti][v_ax]) / len;
                if dp > 0.55 {
                    inward_votes += 1;
                }
            }
            if inward_votes * 10 < comp.len() * 7 {
                continue;
            }

            let mut center = [0.0_f32; 3];
            center[u_ax] = cu as f32;
            center[v_ax] = cv as f32;
            center[ax] = (0.5 * (ax_min + ax_max)) as f32;

            // Deduplicate coaxial overlapping detections
            if holes.iter().any(|h| {
                h.axis == ax_name
                    && (h.center_mm[u_ax] - center[u_ax])
                        .hypot(h.center_mm[v_ax] - center[v_ax])
                        < (dia as f32 * 0.35).max(1.0)
                    && (h.center_mm[ax] - center[ax]).abs() < (depth as f32 * 0.6).max(2.0)
            }) {
                continue;
            }

            // Check through vs blind via centerline raycasts along ±axis
            let c_d = dvec3(center[0] as f64, center[1] as f64, center[2] as f64);
            let dir = dvec3(ax_vec[0], ax_vec[1], ax_vec[2]);
            let max_span = (hi[ax] - lo[ax]) as f64 + 5.0;
            let hit_pos = bvh.ray(c_d, dir, max_span, None).is_some();
            let hit_neg = bvh.ray(c_d, dir * -1.0, max_span, None).is_some();
            let through = !hit_pos && !hit_neg;

            let ld = (depth / dia) as f32;
            holes.push(CncHoleFeature {
                id: holes.len() + 1,
                axis: ax_name.to_string(),
                center_mm: center.map(r3f),
                diameter_mm: r3f(dia as f32),
                depth_mm: r3f(depth as f32),
                ld_ratio: r3f(ld),
                through,
                deep_hole_warning: ld > 4.0,
                undersize_for_mill: (dia as f32) + 0.02 < tool_dia_mm,
                fastener_match: match_metric_fastener(dia as f32),
            });
        }
    }

    holes.sort_by(|a, b| {
        a.axis
            .cmp(&b.axis)
            .then_with(|| a.diameter_mm.total_cmp(&b.diameter_mm))
    });
    for (i, h) in holes.iter_mut().enumerate() {
        h.id = i + 1;
    }
    holes
}

/// Detect horizontal recessed pockets, slots, and step ledges below the top face.
fn detect_pockets(mesh: &[Triangle], lo: Point, hi: Point, tool_dia_mm: f32) -> Vec<CncPocketFeature> {
    let top_z = hi[2];
    let total_h = (hi[2] - lo[2]).max(1.0);
    let mut z_buckets: HashMap<i64, Vec<usize>> = HashMap::new();
    for (ti, t) in mesh.iter().enumerate() {
        let (n, area) = tri_unit_normal(t);
        if n[2] > 0.96 && area > 1e-4 {
            let cz = ((t[0][2] + t[1][2] + t[2][2]) / 3.0) as f64;
            if top_z as f64 - cz > 0.6 && cz - lo[2] as f64 > 0.2 {
                let key = (cz * 5.0).round() as i64; // 0.2 mm Z quantization
                z_buckets.entry(key).or_default().push(ti);
            }
        }
    }

    let mut pockets = Vec::new();
    for (_zkey, tris) in z_buckets {
        let mut area_mm2 = 0.0;
        let mut min_x = f32::INFINITY;
        let mut max_x = f32::NEG_INFINITY;
        let mut min_y = f32::INFINITY;
        let mut max_y = f32::NEG_INFINITY;
        let mut z_sum = 0.0;
        for &ti in &tris {
            let (_, a) = tri_unit_normal(&mesh[ti]);
            area_mm2 += a;
            for &p in &mesh[ti] {
                min_x = min_x.min(p[0]);
                max_x = max_x.max(p[0]);
                min_y = min_y.min(p[1]);
                max_y = max_y.max(p[1]);
                z_sum += p[2] as f64;
            }
        }
        if area_mm2 < 16.0 {
            continue;
        }
        let floor_z = (z_sum / (tris.len() * 3) as f64) as f32;
        let depth = (top_z - floor_z).max(0.0);
        let dx = (max_x - min_x).max(0.1);
        let dy = (max_y - min_y).max(0.1);
        let (w, l) = if dx <= dy { (dx, dy) } else { (dy, dx) };
        let touches_outer = (min_x - lo[0]).abs() < 1.0
            || (hi[0] - max_x).abs() < 1.0
            || (min_y - lo[1]).abs() < 1.0
            || (hi[1] - max_y).abs() < 1.0;
        let kind = if touches_outer {
            "step_ledge"
        } else if l / w >= 2.6 {
            "slot"
        } else {
            "pocket"
        };
        let deep = depth > 4.0 * tool_dia_mm || (depth / w.max(0.5) > 2.5 && depth > 0.25 * total_h);
        pockets.push(CncPocketFeature {
            id: 0,
            kind: kind.to_string(),
            floor_z_mm: r3f(floor_z),
            depth_mm: r3f(depth),
            width_mm: r3f(w),
            length_mm: r3f(l),
            area_cm2: r3f((area_mm2 / 100.0) as f32),
            center_mm: [
                r3f(0.5 * (min_x + max_x)),
                r3f(0.5 * (min_y + max_y)),
                r3f(floor_z),
            ],
            deep_pocket_warning: deep,
        });
    }
    pockets.sort_by(|a, b| b.area_cm2.total_cmp(&a.area_cm2));
    pockets.truncate(16);
    for (i, p) in pockets.iter_mut().enumerate() {
        p.id = i + 1;
    }
    pockets
}

/// Perform full 3D CNC Automatic Feature Recognition on any triangle mesh.
pub fn recognize_cnc_features(
    mesh: &[Triangle],
    tool_diameter_mm: f32,
    material: CncMaterial,
) -> Result<CncAfrReport, String> {
    let (lo, hi) = bounds(mesh)?;
    let tool_dia = tool_diameter_mm.clamp(1.0, 25.0);
    let size = [hi[0] - lo[0], hi[1] - lo[1], hi[2] - lo[2]];
    let stock = [size[0] + 6.0, size[1] + 6.0, size[2] + 3.0];
    let stock_vol_cm3 = (stock[0] as f64 * stock[1] as f64 * stock[2] as f64) / 1000.0;

    let tri_mesh = dfm::indexed(mesh)?;
    let bvh = Bvh::build(&tri_mesh);

    let vol_mm3 = dfm::volume_mm3(mesh).unwrap_or_else(|_| {
        // Fallback positive volume estimate if slightly imperfect
        mesh.iter()
            .map(|t| {
                let a = dvec3(t[0][0] as f64, t[0][1] as f64, t[0][2] as f64);
                let b = dvec3(t[1][0] as f64, t[1][1] as f64, t[1][2] as f64);
                let c = dvec3(t[2][0] as f64, t[2][1] as f64, t[2][2] as f64);
                a.dot(b.cross(c)) / 6.0
            })
            .sum::<f64>()
            .abs()
    });
    let part_vol_cm3 = (vol_mm3 / 1000.0).max(0.01);
    let removal_pct = (100.0 * (stock_vol_cm3 - part_vol_cm3).max(0.0) / stock_vol_cm3.max(0.01))
        .clamp(0.0, 99.5);

    // 1. Cylindrical holes (3-axis)
    let holes = detect_cylindrical_holes(mesh, &bvh, lo, hi, tool_dia);

    // 2. Recessed pockets / slots / step ledges
    let pockets = detect_pockets(mesh, lo, hi, tool_dia);

    // 3. Sharp internal vertical corners & minimum internal fillet radius
    let corners = dfm::corners(mesh).unwrap_or_default();
    let sharp_internal_corner_count = corners.sharp.len();
    let min_internal_radius_mm = corners
        .fillets
        .iter()
        .map(|r| r.radius_mm)
        .fold(None::<f32>, |acc, r| Some(acc.map_or(r, |m| m.min(r))));

    // 4. Thin walls + 3-axis undercut & oblique area scan
    let (_, _, min_safe_wall, _, _) = material.cutting_spec();
    let mut total_area = 0.0_f64;
    let mut oblique_area = 0.0_f64;
    let mut undercut_area = 0.0_f64;
    let mut undercut_faces = 0usize;
    let mut min_wall = f32::INFINITY;
    let mut thin_wall_faces = 0usize;

    let step = (mesh.len() / 600).max(1);
    let span = (size[0].max(size[1]).max(size[2]) as f64).max(1.0);
    let eps = (span * 1e-4).clamp(0.005, 0.05);

    for (ti, t) in mesh.iter().enumerate() {
        let (n, area) = tri_unit_normal(t);
        if area < 1e-6 {
            continue;
        }
        total_area += area;
        if n[2].abs() > 0.08 && n[2].abs() < 0.96 {
            oblique_area += area;
        }
        if ti % step != 0 {
            continue;
        }
        let c = tri_centroid(t);
        let c_v = dvec3(c[0], c[1], c[2]);
        let n_v = dvec3(n[0], n[1], n[2]);

        // Inward opposing wall thickness sample
        let in_orig = c_v - n_v * eps;
        if let Some((dist, _)) = bvh.ray(in_orig, n_v * -1.0, span * 1.5, Some(ti as u32)) {
            let w = (dist + eps) as f32;
            if w > 0.15 {
                min_wall = min_wall.min(w);
                if w < min_safe_wall {
                    thin_wall_faces += step;
                }
            }
        }

        // 3-Axis top/bottom accessibility screen (blocked along both +Z and -Z)
        let out_orig = c_v + n_v * eps;
        let blocked_up = n[2] < -0.05
            || bvh
                .ray(out_orig, dvec3(0.0, 0.0, 1.0), span * 2.0, Some(ti as u32))
                .is_some();
        let blocked_down = n[2] > 0.05
            || bvh
                .ray(out_orig, dvec3(0.0, 0.0, -1.0), span * 2.0, Some(ti as u32))
                .is_some();
        if blocked_up && blocked_down {
            undercut_faces += step;
            undercut_area += area * step as f64;
        }
    }
    if !min_wall.is_finite() {
        min_wall = size[0].min(size[1]).min(size[2]);
    }
    let oblique_area_pct = if total_area > 1e-6 {
        (100.0 * oblique_area / total_area) as f32
    } else {
        0.0
    };
    let undercut_area_cm2 = (undercut_area / 100.0) as f32;

    let side_holes = holes.iter().filter(|h| h.axis != "Z").count();
    let (recommended_setups, recommended_machine) = if undercut_area_cm2 > 0.8 || side_holes >= 2 {
        (1, "5 轴联动 / 3+2 定位加工（含侧孔或倒扣）".to_string())
    } else if side_holes == 1 || oblique_area_pct > 25.0 {
        (2, "3 轴 2 次装夹（或 5 轴一次成型）".to_string())
    } else {
        (2, "3 轴立式加工中心（正反 2 次装夹）".to_string())
    };

    let mut dfm_warnings = Vec::new();
    let deep_holes = holes.iter().filter(|h| h.deep_hole_warning).count();
    if deep_holes > 0 {
        dfm_warnings.push(format!(
            "{deep_holes} 处深孔（深径比 L/D > 4），需 G83 分级啄钻与加长钻头"
        ));
    }
    let small_holes = holes.iter().filter(|h| h.undersize_for_mill).count();
    if small_holes > 0 {
        dfm_warnings.push(format!(
            "{small_holes} 处孔径小于 Ø{tool_dia:.1} 铣刀，已自动规划独立钻头工序"
        ));
    }
    if sharp_internal_corner_count > 0 {
        dfm_warnings.push(format!(
            "{sharp_internal_corner_count} 处竖向内尖角无法由 Ø{tool_dia:.1} 铣刀直切，建议放宽至 R{:.1} mm 或清根",
            tool_dia * 0.5 + 0.5
        ));
    }
    if let Some(mr) = min_internal_radius_mm {
        if mr + 0.05 < tool_dia * 0.5 {
            dfm_warnings.push(format!(
                "最小内圆角 R{mr:.2} mm 小于当前刀具半径 R{:.2} mm，需换小刀清角",
                tool_dia * 0.5
            ));
        }
    }
    if min_wall < min_safe_wall {
        dfm_warnings.push(format!(
            "检测到薄壁 {min_wall:.2} mm（< {:.1} mm 建议安全值），切削存在震刀变形风险",
            min_safe_wall
        ));
    }
    if pockets.iter().any(|p| p.deep_pocket_warning) {
        dfm_warnings.push("存在深腔/窄槽特征，建议加大内 R 角并采用螺旋下刀分层开粗".into());
    }
    if undercut_area_cm2 > 0.8 {
        dfm_warnings.push(format!(
            "检出约 {undercut_area_cm2:.2} cm² 三轴不可达倒扣面，建议五轴或侧装夹"
        ));
    }

    Ok(CncAfrReport {
        material,
        material_label: material.label().to_string(),
        tool_diameter_mm: tool_dia,
        bbox_size_mm: size.map(r3f),
        stock_size_mm: stock.map(r3f),
        part_volume_cm3: r2(part_vol_cm3),
        stock_volume_cm3: r2(stock_vol_cm3),
        material_removal_pct: r2(removal_pct),
        holes,
        pockets,
        sharp_internal_corner_count,
        min_internal_radius_mm: min_internal_radius_mm.map(r3f),
        min_wall_mm: r3f(min_wall),
        thin_wall_face_count: thin_wall_faces,
        undercut_face_count: undercut_faces,
        undercut_area_cm2: r3f(undercut_area_cm2),
        oblique_area_pct: r3f(oblique_area_pct),
        recommended_setups,
        recommended_machine,
        dfm_warnings,
    })
}

/// Slice triangle mesh with horizontal plane `z` and return raw 2D segments.
fn slice_mesh_z(mesh: &[Triangle], z: f32) -> Vec<([f32; 2], [f32; 2])> {
    let mut segs = Vec::new();
    for t in mesh {
        let mut pts = [[0.0_f32; 2]; 3];
        let mut cnt = 0usize;
        for i in 0..3 {
            let a = t[i];
            let b = t[(i + 1) % 3];
            let da = a[2] - z;
            let db = b[2] - z;
            if (da <= 0.0 && db > 0.0) || (da > 0.0 && db <= 0.0) {
                let frac = da / (da - db);
                if cnt < 3 {
                    pts[cnt] = [a[0] + frac * (b[0] - a[0]), a[1] + frac * (b[1] - a[1])];
                    cnt += 1;
                }
            }
        }
        if cnt >= 2 {
            let dx = pts[1][0] - pts[0][0];
            let dy = pts[1][1] - pts[0][1];
            if dx * dx + dy * dy > 1e-6 {
                segs.push((pts[0], pts[1]));
            }
        }
    }
    segs
}

/// Chain 2D slice segments into closed (or simplified) polygons and return outer-offset loops.
fn chain_slice_loops(segs: &[([f32; 2], [f32; 2])]) -> Vec<Vec<[f64; 2]>> {
    if segs.is_empty() {
        return Vec::new();
    }
    let q = |p: [f32; 2]| [(p[0] * 50.0).round() as i64, (p[1] * 50.0).round() as i64];
    let mut adj: HashMap<[i64; 2], Vec<(usize, [f32; 2])>> = HashMap::new();
    for (idx, &(a, b)) in segs.iter().enumerate() {
        adj.entry(q(a)).or_default().push((idx, b));
        adj.entry(q(b)).or_default().push((idx, a));
    }
    let mut used = vec![false; segs.len()];
    let mut loops = Vec::new();

    for start in 0..segs.len() {
        if used[start] {
            continue;
        }
        used[start] = true;
        let (a, b) = segs[start];
        let mut chain = vec![[a[0] as f64, a[1] as f64], [b[0] as f64, b[1] as f64]];
        let mut cur = b;
        for _ in 0..4096 {
            let k = q(cur);
            let next = adj
                .get(&k)
                .and_then(|list| list.iter().find(|&&(i, _)| !used[i]).copied());
            let Some((ni, nxt)) = next else {
                break;
            };
            used[ni] = true;
            cur = nxt;
            chain.push([nxt[0] as f64, nxt[1] as f64]);
            if q(nxt) == q(a) {
                break;
            }
        }
        if chain.len() >= 4 {
            loops.push(chain);
        }
    }
    loops
}

fn signed_area_2d(poly: &[[f64; 2]]) -> f64 {
    let mut s = 0.0;
    for i in 0..poly.len() {
        let a = poly[i];
        let b = poly[(i + 1) % poly.len()];
        s += a[0] * b[1] - b[0] * a[1];
    }
    0.5 * s
}

/// Outward offset of a 2D closed polygon by `dist` mm using miter-clamped vertex normals.
fn offset_polygon_outward(poly: &[[f64; 2]], dist: f64) -> Vec<[f64; 2]> {
    let mut clean: Vec<[f64; 2]> = Vec::with_capacity(poly.len());
    for &p in poly {
        if clean.last().is_none_or(|q| (p[0] - q[0]).hypot(p[1] - q[1]) > 0.05) {
            clean.push(p);
        }
    }
    if clean.len() >= 2
        && (clean[0][0] - clean.last().unwrap()[0])
            .hypot(clean[0][1] - clean.last().unwrap()[1])
            < 0.05
    {
        clean.pop();
    }
    if clean.len() < 3 {
        return Vec::new();
    }
    // Ensure CCW winding so outward normal of edge (a->b) is (dy, -dx)
    if signed_area_2d(&clean) < 0.0 {
        clean.reverse();
    }
    // Decimate dense tessellations to ~1.5 mm chord spacing for clean G-code
    let mut dec: Vec<[f64; 2]> = Vec::with_capacity(clean.len());
    for &p in &clean {
        if dec.last().is_none_or(|q| (p[0] - q[0]).hypot(p[1] - q[1]) >= 1.2) {
            dec.push(p);
        }
    }
    if dec.len() < 3 {
        dec = clean;
    }

    let n = dec.len();
    let mut out = Vec::with_capacity(n + 1);
    for i in 0..n {
        let prev = dec[(i + n - 1) % n];
        let curr = dec[i];
        let next = dec[(i + 1) % n];
        let e1 = [curr[0] - prev[0], curr[1] - prev[1]];
        let e2 = [next[0] - curr[0], next[1] - curr[1]];
        let l1 = e1[0].hypot(e1[1]).max(1e-9);
        let l2 = e2[0].hypot(e2[1]).max(1e-9);
        let n1 = [e1[1] / l1, -e1[0] / l1];
        let n2 = [e2[1] / l2, -e2[0] / l2];
        let bx = n1[0] + n2[0];
        let by = n1[1] + n2[1];
        let bl = bx.hypot(by);
        let shift = if bl > 1e-4 {
            let ux = bx / bl;
            let uy = by / bl;
            let denom = (ux * n1[0] + uy * n1[1]).clamp(0.45, 1.0);
            let miter = (dist / denom).min(dist * 2.2);
            [ux * miter, uy * miter]
        } else {
            [n1[0] * dist, n1[1] * dist]
        };
        out.push([curr[0] + shift[0], curr[1] + shift[1]]);
    }
    if let Some(&first) = out.first() {
        out.push(first);
    }
    out
}

/// Generate real multi-operation CNC CAM toolpaths (Face + Z-Level Rough + Contour Finish + G83 Drill)
/// and ISO Fanuc / GRBL `.nc` G-Code directly from any 3D mesh.
pub fn generate_cnc_gcode(
    mesh: &[Triangle],
    req: &CncCamRequest,
) -> Result<CncCamResult, String> {
    let (lo, hi) = bounds(mesh)?;
    let rough_dia = req.rough_tool_dia_mm.clamp(2.0, 20.0);
    let finish_dia = req.finish_tool_dia_mm.clamp(1.0, rough_dia);
    let afr = recognize_cnc_features(mesh, rough_dia, req.material)?;

    let (vc, fz, _, _, mat_factor) = req.material.cutting_spec();
    let rpm_rough = ((1000.0 * vc) / (PI * rough_dia as f64)).clamp(3000.0, 18000.0) as u32;
    let feed_rough = ((rpm_rough as f64) * 3.0 * fz).clamp(180.0, 3200.0) as u32;
    let plunge_rough = ((feed_rough as f64) * 0.35).max(80.0) as u32;

    let rpm_finish = ((1000.0 * vc * 1.1) / (PI * finish_dia as f64)).clamp(4000.0, 20000.0) as u32;
    let feed_finish = ((rpm_finish as f64) * 3.0 * (fz * 0.75)).clamp(150.0, 2400.0) as u32;
    let plunge_finish = ((feed_finish as f64) * 0.35).max(70.0) as u32;

    let stock_min = [
        lo[0] - req.stock_xy_margin_mm,
        lo[1] - req.stock_xy_margin_mm,
        lo[2] - 1.5,
    ];
    let stock_max = [
        hi[0] + req.stock_xy_margin_mm,
        hi[1] + req.stock_xy_margin_mm,
        hi[2] + req.stock_top_margin_mm,
    ];
    let safe_z = stock_max[2] + 10.0;
    let rapid_feed_mm_min = 6000.0_f64;

    let mut gcode = String::with_capacity(16384);
    struct PathTracker {
        cur_pos: [f32; 3],
        segments: Vec<CncToolpathSegment>,
        total_cut_len: f64,
        total_rapid_len: f64,
    }
    impl PathTracker {
        fn move_to(&mut self, next: [f32; 3], kind: ToolpathMoveKind, op_cut: &mut f64) {
            let d = minus(next, self.cur_pos);
            let dist = (dot(d, d) as f64).sqrt();
            if dist > 1e-4 {
                self.segments.push(CncToolpathSegment {
                    start: self.cur_pos,
                    end: next,
                    kind,
                });
                if kind == ToolpathMoveKind::Rapid {
                    self.total_rapid_len += dist;
                } else {
                    self.total_cut_len += dist;
                    *op_cut += dist;
                }
                self.cur_pos = next;
            }
        }
        fn retract(&mut self, safe_z: f32, op_cut: &mut f64) {
            let next = [self.cur_pos[0], self.cur_pos[1], safe_z];
            self.move_to(next, ToolpathMoveKind::Rapid, op_cut);
        }
    }
    let mut tracker = PathTracker {
        cur_pos: [stock_min[0], stock_min[1], safe_z],
        segments: Vec::new(),
        total_cut_len: 0.0,
        total_rapid_len: 0.0,
    };
    let mut operations = Vec::<CncOpSummary>::new();

    // Program Header (Fanuc / GRBL)
    if req.post_processor == PostProcessor::Fanuc {
        let _ = writeln!(gcode, "%");
        let _ = writeln!(gcode, "O1001 ({})", req.part_id.to_ascii_uppercase());
    }
    let _ = writeln!(gcode, "(SOLID STUDIO PURE-RUST CAM POST-PROCESSOR)");
    let _ = writeln!(
        gcode,
        "(PART: {} | MATERIAL: {} | POST: {:?})",
        req.part_id,
        req.material.label(),
        req.post_processor
    );
    let _ = writeln!(
        gcode,
        "(STOCK: {:.2} x {:.2} x {:.2} mm | PART: {:.2} x {:.2} x {:.2} mm)",
        stock_max[0] - stock_min[0],
        stock_max[1] - stock_min[1],
        stock_max[2] - stock_min[2],
        hi[0] - lo[0],
        hi[1] - lo[1],
        hi[2] - lo[2]
    );
    let _ = writeln!(gcode, "G21 G90 G17 G40 G49 G80");
    let _ = writeln!(gcode, "G54");

    // -------------------------------------------------------------------------
    // Op 1: Face Milling (Top Stock Plane -> Part Max Z)
    // -------------------------------------------------------------------------
    let mut op1_cut = 0.0_f64;
    let _ = writeln!(gcode, "\n(OP1: FACE MILLING - T1 D{rough_dia:.1} FLAT ENDMILL)");
    let _ = writeln!(gcode, "T1 M6");
    let _ = writeln!(gcode, "S{rpm_rough} M3");
    let _ = writeln!(gcode, "M8");
    let _ = writeln!(gcode, "G0 Z{safe_z:.3}");

    let face_step = (rough_dia * 0.65).max(2.0);
    let face_z = hi[2];
    let x0 = stock_min[0] - rough_dia * 0.55;
    let x1 = stock_max[0] + rough_dia * 0.55;
    let mut y = stock_min[1] + rough_dia * 0.25;
    let mut dir_pos = true;

    let first_pt = [x0, y, safe_z];
    let _ = writeln!(gcode, "G0 X{:.3} Y{:.3}", first_pt[0], first_pt[1]);
    tracker.move_to(first_pt, ToolpathMoveKind::Rapid, &mut op1_cut);
    let _ = writeln!(gcode, "G1 Z{face_z:.3} F{plunge_rough}");
    tracker.move_to([x0, y, face_z], ToolpathMoveKind::Face, &mut op1_cut);

    while y <= stock_max[1] + 0.1 {
        let tx = if dir_pos { x1 } else { x0 };
        let _ = writeln!(gcode, "G1 X{tx:.3} Y{y:.3} F{feed_rough}");
        tracker.move_to([tx, y, face_z], ToolpathMoveKind::Face, &mut op1_cut);
        y += face_step;
        if y <= stock_max[1] + 0.1 {
            let _ = writeln!(gcode, "G1 Y{y:.3}");
            tracker.move_to([tx, y, face_z], ToolpathMoveKind::Face, &mut op1_cut);
        }
        dir_pos = !dir_pos;
    }
    let _ = writeln!(gcode, "G0 Z{safe_z:.3}");
    tracker.retract(safe_z, &mut op1_cut);
    operations.push(CncOpSummary {
        op_index: 1,
        name: "顶面光刀铣削 (Face Mill)".into(),
        tool_number: 1,
        tool_desc: format!("Ø{rough_dia:.1} 三刃平底立铣刀"),
        spindle_rpm: rpm_rough,
        feed_mm_min: feed_rough,
        cut_length_mm: r2(op1_cut),
        est_time_min: r2(op1_cut / feed_rough as f64),
    });

    // -------------------------------------------------------------------------
    // Op 2: Z-Level Contour Roughing (Sliced from real 3D mesh!)
    // -------------------------------------------------------------------------
    let mut op2_cut = 0.0_f64;
    let _ = writeln!(
        gcode,
        "\n(OP2: Z-LEVEL CONTOUR ROUGHING - T1 D{rough_dia:.1}, ALLOWANCE {:.2} mm)",
        req.finish_allowance_mm
    );
    let height = (hi[2] - lo[2]).max(0.5);
    let stepdown = req.stepdown_mm.clamp(0.5, (height / 2.0).max(0.5));
    let rough_levels = ((height / stepdown).ceil() as usize).clamp(2, 16);
    let dz_rough = height / rough_levels as f32;
    let rough_offset = (rough_dia * 0.5 + req.finish_allowance_mm) as f64;

    for lv in 1..=rough_levels {
        let z = (hi[2] - dz_rough * lv as f32).max(lo[2] + 0.05);
        let segs = slice_mesh_z(mesh, z + 0.01);
        let loops = chain_slice_loops(&segs);
        // Pick largest outer contour(s) at this Z level
        let mut ranked: Vec<(f64, Vec<[f64; 2]>)> = loops
            .into_iter()
            .map(|l| (signed_area_2d(&l).abs(), l))
            .filter(|(a, _)| *a > 4.0)
            .collect();
        ranked.sort_by(|a, b| b.0.total_cmp(&a.0));
        ranked.truncate(3);

        // Fallback to part XY bbox contour if a thin horizontal slice had no diagonal crossings
        if ranked.is_empty() {
            ranked.push((
                ((hi[0] - lo[0]) * (hi[1] - lo[1])) as f64,
                vec![
                    [lo[0] as f64, lo[1] as f64],
                    [hi[0] as f64, lo[1] as f64],
                    [hi[0] as f64, hi[1] as f64],
                    [lo[0] as f64, hi[1] as f64],
                ],
            ));
        }

        let _ = writeln!(gcode, "(ROUGH Z={z:.3})");
        for (_, poly) in ranked {
            // Two radial passes: outer stock clearance + near-net contour pass
            for extra in [rough_dia as f64 * 0.55, 0.0] {
                let path = offset_polygon_outward(&poly, rough_offset + extra);
                if path.len() < 3 {
                    continue;
                }
                let p0 = [path[0][0] as f32, path[0][1] as f32, safe_z];
                let _ = writeln!(gcode, "G0 X{:.3} Y{:.3}", p0[0], p0[1]);
                tracker.move_to(p0, ToolpathMoveKind::Rapid, &mut op2_cut);
                let _ = writeln!(gcode, "G1 Z{z:.3} F{plunge_rough}");
                tracker.move_to([p0[0], p0[1], z], ToolpathMoveKind::Rough, &mut op2_cut);
                let _ = writeln!(gcode, "F{feed_rough}");
                for pt in &path[1..] {
                    let nxt = [pt[0] as f32, pt[1] as f32, z];
                    let _ = writeln!(gcode, "G1 X{:.3} Y{:.3}", nxt[0], nxt[1]);
                    tracker.move_to(nxt, ToolpathMoveKind::Rough, &mut op2_cut);
                }
                let _ = writeln!(gcode, "G0 Z{safe_z:.3}");
                tracker.retract(safe_z, &mut op2_cut);
            }
        }
    }
    operations.push(CncOpSummary {
        op_index: 2,
        name: format!("等高分层开粗 ({rough_levels} 层)"),
        tool_number: 1,
        tool_desc: format!("Ø{rough_dia:.1} 三刃平底立铣刀"),
        spindle_rpm: rpm_rough,
        feed_mm_min: feed_rough,
        cut_length_mm: r2(op2_cut),
        est_time_min: r2(op2_cut / feed_rough as f64),
    });

    // -------------------------------------------------------------------------
    // Op 3: Waterline Contour Finishing (T2 Finish Endmill)
    // -------------------------------------------------------------------------
    let mut op3_cut = 0.0_f64;
    let _ = writeln!(
        gcode,
        "\n(OP3: WATERLINE CONTOUR FINISHING - T2 D{finish_dia:.1} FINISH ENDMILL)"
    );
    let _ = writeln!(gcode, "T2 M6");
    let _ = writeln!(gcode, "S{rpm_finish} M3");
    let _ = writeln!(gcode, "M8");
    let _ = writeln!(gcode, "G0 Z{safe_z:.3}");

    let fin_levels = (rough_levels * 2).clamp(4, 24);
    let dz_fin = height / fin_levels as f32;
    let fin_offset = (finish_dia * 0.5) as f64;

    for lv in 1..=fin_levels {
        let z = (hi[2] - dz_fin * lv as f32).max(lo[2] + 0.02);
        let segs = slice_mesh_z(mesh, z + 0.01);
        let loops = chain_slice_loops(&segs);
        let mut ranked: Vec<(f64, Vec<[f64; 2]>)> = loops
            .into_iter()
            .map(|l| (signed_area_2d(&l).abs(), l))
            .filter(|(a, _)| *a > 4.0)
            .collect();
        ranked.sort_by(|a, b| b.0.total_cmp(&a.0));
        ranked.truncate(2);
        if ranked.is_empty() {
            continue;
        }
        let _ = writeln!(gcode, "(FINISH Z={z:.3})");
        for (_, poly) in ranked {
            let path = offset_polygon_outward(&poly, fin_offset);
            if path.len() < 3 {
                continue;
            }
            let p0 = [path[0][0] as f32, path[0][1] as f32, safe_z];
            let _ = writeln!(gcode, "G0 X{:.3} Y{:.3}", p0[0], p0[1]);
            tracker.move_to(p0, ToolpathMoveKind::Rapid, &mut op3_cut);
            let _ = writeln!(gcode, "G1 Z{z:.3} F{plunge_finish}");
            tracker.move_to([p0[0], p0[1], z], ToolpathMoveKind::Finish, &mut op3_cut);
            let _ = writeln!(gcode, "F{feed_finish}");
            for pt in &path[1..] {
                let nxt = [pt[0] as f32, pt[1] as f32, z];
                let _ = writeln!(gcode, "G1 X{:.3} Y{:.3}", nxt[0], nxt[1]);
                tracker.move_to(nxt, ToolpathMoveKind::Finish, &mut op3_cut);
            }
            let _ = writeln!(gcode, "G0 Z{safe_z:.3}");
            tracker.retract(safe_z, &mut op3_cut);
        }
    }
    operations.push(CncOpSummary {
        op_index: 3,
        name: format!("轮廓等高清精 ({fin_levels} 层)"),
        tool_number: 2,
        tool_desc: format!("Ø{finish_dia:.1} 精铣立铣刀"),
        spindle_rpm: rpm_finish,
        feed_mm_min: feed_finish,
        cut_length_mm: r2(op3_cut),
        est_time_min: r2(op3_cut / feed_finish as f64),
    });

    // -------------------------------------------------------------------------
    // Op 4: G83 Peck Drilling for Recognized Z-Axis Holes
    // -------------------------------------------------------------------------
    let z_holes: Vec<&CncHoleFeature> = afr
        .holes
        .iter()
        .filter(|h| h.axis == "Z" && h.diameter_mm >= 1.5 && h.depth_mm >= 0.8)
        .collect();
    if !z_holes.is_empty() {
        let mut op4_cut = 0.0_f64;
        let drill_dia = z_holes[0].diameter_mm;
        let rpm_drill = ((1000.0 * vc * 0.45) / (PI * drill_dia as f64)).clamp(1200.0, 9000.0) as u32;
        let feed_drill = ((rpm_drill as f64) * 0.06).clamp(60.0, 600.0) as u32;
        let r_plane = hi[2] + 2.0;
        let peck_q = (drill_dia * 0.8).clamp(1.0, 4.0);

        let _ = writeln!(
            gcode,
            "\n(OP4: PECK DRILLING G83 - T3 D{drill_dia:.2} CARBIDE DRILL, {} HOLES)",
            z_holes.len()
        );
        let _ = writeln!(gcode, "T3 M6");
        let _ = writeln!(gcode, "S{rpm_drill} M3");
        let _ = writeln!(gcode, "M8");
        let _ = writeln!(gcode, "G0 Z{safe_z:.3}");

        for (i, h) in z_holes.iter().enumerate() {
            let z_bot = (h.center_mm[2] - h.depth_mm * 0.5 - if h.through { 1.5 } else { 0.0 })
                .max(lo[2] - 2.0);
            if i == 0 {
                let _ = writeln!(
                    gcode,
                    "G98 G83 X{:.3} Y{:.3} Z{z_bot:.3} R{r_plane:.3} Q{peck_q:.2} F{feed_drill}",
                    h.center_mm[0], h.center_mm[1]
                );
            } else {
                let _ = writeln!(gcode, "X{:.3} Y{:.3} Z{z_bot:.3}", h.center_mm[0], h.center_mm[1]);
            }
            tracker.move_to(
                [h.center_mm[0], h.center_mm[1], safe_z],
                ToolpathMoveKind::Rapid,
                &mut op4_cut,
            );
            tracker.move_to(
                [h.center_mm[0], h.center_mm[1], z_bot],
                ToolpathMoveKind::Drill,
                &mut op4_cut,
            );
            tracker.move_to(
                [h.center_mm[0], h.center_mm[1], safe_z],
                ToolpathMoveKind::Rapid,
                &mut op4_cut,
            );
        }
        let _ = writeln!(gcode, "G80");
        operations.push(CncOpSummary {
            op_index: 4,
            name: format!("G83 分级啄钻 ({} 孔)", z_holes.len()),
            tool_number: 3,
            tool_desc: format!("Ø{drill_dia:.2} 整体硬质合金麻花钻"),
            spindle_rpm: rpm_drill,
            feed_mm_min: feed_drill,
            cut_length_mm: r2(op4_cut),
            est_time_min: r2(op4_cut / feed_drill as f64 + z_holes.len() as f64 * 0.08),
        });
    }

    // Program Footer
    let _ = writeln!(gcode, "\nM9");
    let _ = writeln!(gcode, "M5");
    let _ = writeln!(gcode, "G0 Z{:.3}", safe_z + 15.0);
    let _ = writeln!(gcode, "M30");
    if req.post_processor == PostProcessor::Fanuc {
        let _ = writeln!(gcode, "%");
    }

    let cut_time_min: f64 = operations.iter().map(|o| o.est_time_min).sum();
    let rapid_time_min = tracker.total_rapid_len / rapid_feed_mm_min;
    let tool_change_min = operations.len() as f64 * 0.45;
    let est_cycle_time_min = r2(cut_time_min + rapid_time_min + tool_change_min + 2.5);
    let est_unit_cost_cny = r2(
        afr.stock_volume_cm3 * 0.14 * mat_factor
            + est_cycle_time_min * 1.65 * mat_factor
            + afr.recommended_setups as f64 * 8.0,
    );

    let gcode_sha256 = format!("{:x}", Sha256::digest(gcode.as_bytes()));
    let gcode_line_count = gcode.lines().count();

    Ok(CncCamResult {
        part_id: req.part_id.clone(),
        material: req.material,
        post_processor: req.post_processor,
        afr,
        operations,
        segments: tracker.segments,
        gcode,
        gcode_sha256,
        gcode_line_count,
        cutting_length_mm: r2(tracker.total_cut_len),
        rapid_length_mm: r2(tracker.total_rapid_len),
        est_cycle_time_min,
        est_unit_cost_cny,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use makepad_csg_cad::{extrude, Region};

    fn drilled_plate() -> Vec<Triangle> {
        let mut reg = Region::rect(80.0, 50.0);
        for (cx, cy, r) in [(-25.0, 0.0, 2.15), (25.0, 0.0, 2.15)] {
            reg.holes.push(
                (0..32)
                    .map(|i| {
                        let t = -(i as f64) * std::f64::consts::TAU / 32.0;
                        [cx + r * t.cos(), cy + r * t.sin()]
                    })
                    .collect(),
            );
        }
        let m = extrude(&[reg], 12.0, 0.0, false).unwrap();
        m.triangles
            .iter()
            .map(|t| {
                t.map(|i| {
                    let v = m.vertices[i as usize];
                    [v.x as f32, v.y as f32, v.z as f32]
                })
            })
            .collect()
    }

    #[test]
    fn cnc_afr_and_gcode_detects_m4_holes_and_emits_valid_fanuc_program() {
        let mesh = drilled_plate();
        let req = CncCamRequest {
            part_id: "bracket_plate".into(),
            ..Default::default()
        };
        let cam = generate_cnc_gcode(&mesh, &req).unwrap();
        assert_eq!(cam.afr.holes.len(), 2, "holes: {:?}", cam.afr.holes);
        for h in &cam.afr.holes {
            assert_eq!(h.axis, "Z");
            assert!((h.diameter_mm - 4.3).abs() < 0.15, "dia={}", h.diameter_mm);
            assert!(h.through);
            assert!(h.fastener_match.as_deref().unwrap_or("").contains("M4"));
        }
        assert!(cam.gcode.contains("G21 G90 G17"));
        assert!(cam.gcode.contains("G83"));
        assert!(cam.gcode.contains("M30"));
        assert!(cam.operations.len() == 4);
        assert!(cam.cutting_length_mm > 200.0);
        assert!(!cam.segments.is_empty());
    }
}
