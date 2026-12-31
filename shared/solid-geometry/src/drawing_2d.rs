//! Pure-Rust ISO 128 / ISO 1101 2D Engineering Drawing Engine:
//! - True 3-View Orthographic Projections (Front XZ, Top XY, Right YZ) with feature-edge extraction
//! - Real Cross-Section View A-A (exact mesh-plane slice + 45° even-odd clipped ISO section hatching)
//! - Interactive GD&T Feature Control Frames (Flatness/Parallelism/Perpendicularity/Position/Concentricity/Runout)
//!   & Surface Roughness (`Ra`) callouts
//! - Dual Vector Export: Pure-Rust ISO A3 PDF 1.4 (`%PDF-1.4 ... %%EOF`) + AutoCAD ASCII `.dxf`

use crate::{bounds, cnc_cam, dot, normal, Point, Triangle};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::collections::HashMap;
use std::fmt::Write as _;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum GdtSymbol {
    Flatness,
    Parallelism,
    Perpendicularity,
    Position,
    Concentricity,
    Runout,
    Profile,
}

impl GdtSymbol {
    pub fn parse_loose(s: &str) -> Self {
        let lower = s.trim().to_ascii_lowercase();
        if lower.contains("flat") || lower.contains("平面") {
            Self::Flatness
        } else if lower.contains("para") || lower.contains("平行") {
            Self::Parallelism
        } else if lower.contains("perp") || lower.contains("垂直") {
            Self::Perpendicularity
        } else if lower.contains("pos") || lower.contains("位置") {
            Self::Position
        } else if lower.contains("conc") || lower.contains("同轴") {
            Self::Concentricity
        } else if lower.contains("run") || lower.contains("跳动") {
            Self::Runout
        } else {
            Self::Profile
        }
    }

    /// Clean ASCII/ISO tag safe across WinAnsi PDF Type1 Helvetica and AutoCAD R12 DXF.
    pub fn code(self) -> &'static str {
        match self {
            Self::Flatness => "FLAT",
            Self::Parallelism => "//",
            Self::Perpendicularity => "_|_",
            Self::Position => "(+)",
            Self::Concentricity => "(O)",
            Self::Runout => "/^",
            Self::Profile => "PROF",
        }
    }

    pub fn label_zh(self) -> &'static str {
        match self {
            Self::Flatness => "平面度",
            Self::Parallelism => "平行度",
            Self::Perpendicularity => "垂直度",
            Self::Position => "位置度",
            Self::Concentricity => "同轴度",
            Self::Runout => "圆跳动",
            Self::Profile => "轮廓度",
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct GdtCallout {
    pub symbol: GdtSymbol,
    pub tolerance_mm: f32,
    #[serde(default)]
    pub diameter_zone: bool,
    #[serde(default)]
    pub datum_ref: String,
    #[serde(default)]
    pub feature_note: String,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Drawing2dRequest {
    pub part_id: String,
    pub material_label: String,
    pub process_label: String,
    pub general_tolerance: String, // e.g. "ISO 2768-mK"
    pub surface_ra_um: f32,        // e.g. 1.6, 3.2, 6.3
    pub section_axis: String,      // "x" | "y" | "z"
    pub section_ratio: f32,        // 0.1..0.9 (default 0.5)
    pub gdt_callouts: Vec<GdtCallout>,
}

impl Default for Drawing2dRequest {
    fn default() -> Self {
        Self {
            part_id: "part".into(),
            material_label: "AL 6061-T6".into(),
            process_label: "CNC".into(),
            general_tolerance: "ISO 2768-mK".into(),
            surface_ra_um: 3.2,
            section_axis: "y".into(),
            section_ratio: 0.5,
            gdt_callouts: Vec::new(),
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct ProjectedView2d {
    pub name: String,
    pub width_mm: f32,
    pub height_mm: f32,
    pub edges: Vec<([f32; 2], [f32; 2])>,
    pub hatch_lines: Vec<([f32; 2], [f32; 2])>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Drawing2dReport {
    pub part_id: String,
    pub bbox_size_mm: [f32; 3],
    pub material_label: String,
    pub process_label: String,
    pub general_tolerance: String,
    pub surface_ra_um: f32,
    pub section_label: String,
    pub section_coord_mm: f32,
    pub detected_hole_count: usize,
    pub gdt_callouts: Vec<GdtCallout>,
    pub views: Vec<String>,
    pub total_vector_segments: usize,
    pub section_hatch_count: usize,
    pub pdf_bytes: Vec<u8>,
    pub pdf_sha256: String,
    pub dxf_content: String,
    pub dxf_sha256: String,
}

fn r2(v: f32) -> f32 {
    (v * 100.0).round() / 100.0
}

fn unit_normal(t: &Triangle) -> [f32; 3] {
    let n = normal(t);
    let l = dot(n, n).sqrt();
    if l < 1e-8 {
        [0.0, 0.0, 1.0]
    } else {
        [n[0] / l, n[1] / l, n[2] / l]
    }
}

fn vkey(p: Point) -> [i64; 3] {
    [
        (p[0] as f64 * 100.0).round() as i64,
        (p[1] as f64 * 100.0).round() as i64,
        (p[2] as f64 * 100.0).round() as i64,
    ]
}

/// Extract sharp crease & view-dependent silhouette edges for orthographic projection along `view_dir`.
fn project_orthographic_view(
    mesh: &[Triangle],
    name: &str,
    u_axis: usize,
    v_axis: usize,
    view_axis: usize,
    lo: Point,
    hi: Point,
) -> ProjectedView2d {
    let mut edge_normals: HashMap<([i64; 3], [i64; 3]), ([Point; 2], Vec<[f32; 3]>)> =
        HashMap::with_capacity(mesh.len());
    for t in mesh {
        let n = unit_normal(t);
        for k in 0..3 {
            let a = t[k];
            let b = t[(k + 1) % 3];
            let ka = vkey(a);
            let kb = vkey(b);
            if ka == kb {
                continue;
            }
            let key = if ka <= kb { (ka, kb) } else { (kb, ka) };
            edge_normals
                .entry(key)
                .and_modify(|e| e.1.push(n))
                .or_insert(([a, b], vec![n]));
        }
    }

    let u0 = lo[u_axis];
    let v0 = lo[v_axis];
    let w = (hi[u_axis] - lo[u_axis]).max(0.1);
    let h = (hi[v_axis] - lo[v_axis]).max(0.1);

    let mut edges = Vec::new();
    let cos_sharp = 22.0_f32.to_radians().cos();
    let mut seen_2d: HashMap<([i64; 2], [i64; 2]), ()> = HashMap::new();

    for ([a, b], ns) in edge_normals.values() {
        let keep = if ns.len() == 1 {
            true
        } else {
            let mut sharp = false;
            let mut silhouette = false;
            let n0 = ns[0];
            for &n1 in &ns[1..] {
                if dot(n0, n1) < cos_sharp {
                    sharp = true;
                }
                if (n0[view_axis] >= 0.0) != (n1[view_axis] >= 0.0) {
                    silhouette = true;
                }
            }
            sharp || silhouette
        };
        if !keep {
            continue;
        }
        let p0 = [a[u_axis] - u0, a[v_axis] - v0];
        let p1 = [b[u_axis] - u0, b[v_axis] - v0];
        let d2 = (p1[0] - p0[0]).hypot(p1[1] - p0[1]);
        if d2 < 0.08 {
            continue;
        }
        let q0 = [(p0[0] * 10.0).round() as i64, (p0[1] * 10.0).round() as i64];
        let q1 = [(p1[0] * 10.0).round() as i64, (p1[1] * 10.0).round() as i64];
        let k2 = if q0 <= q1 { (q0, q1) } else { (q1, q0) };
        if seen_2d.insert(k2, ()).is_none() {
            edges.push((p0, p1));
        }
    }

    // Cap overly dense organic meshes cleanly by keeping longest structural segments
    if edges.len() > 2600 {
        edges.sort_by(|a, b| {
            let la = (a.1[0] - a.0[0]).hypot(a.1[1] - a.0[1]);
            let lb = (b.1[0] - b.0[0]).hypot(b.1[1] - b.0[1]);
            lb.total_cmp(&la)
        });
        edges.truncate(2600);
    }

    ProjectedView2d {
        name: name.to_string(),
        width_mm: r2(w),
        height_mm: r2(h),
        edges,
        hatch_lines: Vec::new(),
    }
}

/// Real Cross-Section A-A: slices triangle mesh on plane `axis = coord_mm` and generates
/// 45° ISO 128 diagonal hatch lines clipped strictly inside the cut solid cross-section!
fn build_section_view_aa(
    mesh: &[Triangle],
    axis: usize,
    coord: f32,
    lo: Point,
    hi: Point,
) -> ProjectedView2d {
    let (u_ax, v_ax) = match axis {
        0 => (1, 2), // X-slice -> YZ section
        1 => (0, 2), // Y-slice -> XZ section
        _ => (0, 1), // Z-slice -> XY section
    };
    let u0 = lo[u_ax];
    let v0 = lo[v_ax];
    let w = (hi[u_ax] - lo[u_ax]).max(0.1);
    let h = (hi[v_ax] - lo[v_ax]).max(0.1);

    let mut cut_segs: Vec<([f32; 2], [f32; 2])> = Vec::new();
    for t in mesh {
        let mut pts = [[0.0_f32; 2]; 3];
        let mut cnt = 0usize;
        for i in 0..3 {
            let a = t[i];
            let b = t[(i + 1) % 3];
            let da = a[axis] - coord;
            let db = b[axis] - coord;
            if (da <= 0.0 && db > 0.0) || (da > 0.0 && db <= 0.0) {
                let frac = da / (da - db);
                if cnt < 3 {
                    pts[cnt] = [
                        (a[u_ax] + frac * (b[u_ax] - a[u_ax])) - u0,
                        (a[v_ax] + frac * (b[v_ax] - a[v_ax])) - v0,
                    ];
                    cnt += 1;
                }
            }
        }
        if cnt >= 2 && (pts[1][0] - pts[0][0]).hypot(pts[1][1] - pts[0][1]) > 0.05 {
            cut_segs.push((pts[0], pts[1]));
        }
    }

    // Generate 45° ISO 128 section hatch lines (`v - u = c`, i.e., slope +1) via exact even-odd clipping!
    let mut hatch_lines = Vec::new();
    if !cut_segs.is_empty() {
        let pitch = ((w.max(h)) / 24.0).clamp(2.0, 12.0);
        let c_min = -w;
        let c_max = h;
        let mut c = c_min + pitch * 0.5;
        while c < c_max {
            // Intersect line `v = u + c` with every cross-section boundary segment
            let mut ts = Vec::new();
            for &(a, b) in &cut_segs {
                let fa = a[1] - a[0] - c;
                let fb = b[1] - b[0] - c;
                if (fa <= 0.0 && fb > 0.0) || (fa > 0.0 && fb <= 0.0) {
                    let frac = fa / (fa - fb);
                    let u_hit = a[0] + frac * (b[0] - a[0]);
                    ts.push(u_hit);
                }
            }
            ts.sort_by(|a, b| a.total_cmp(b));
            for pair in ts.chunks_exact(2) {
                let u_a = pair[0];
                let u_b = pair[1];
                if u_b - u_a > 0.35 {
                    hatch_lines.push(([u_a, u_a + c], [u_b, u_b + c]));
                }
            }
            c += pitch;
        }
    }

    ProjectedView2d {
        name: "SECTION A-A".to_string(),
        width_mm: r2(w),
        height_mm: r2(h),
        edges: cut_segs,
        hatch_lines,
    }
}

fn pdf_escape(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for ch in s.chars() {
        let b = if ch.is_ascii() { ch } else { '?' };
        match b {
            '\\' => out.push_str("\\\\"),
            '(' => out.push_str("\\("),
            ')' => out.push_str("\\)"),
            c if c.is_ascii_control() => out.push(' '),
            c => out.push(c),
        }
    }
    out
}

/// Build an ISO A3 landscape vector PDF 1.4 (`1190.55 x 841.89 pt`) containing all 4 views,
/// dimensions, 45° hatched Section A-A, ISO 1101 GD&T Feature Control Frames, Ra callout & Title Block.
fn build_a3_pdf(
    req: &Drawing2dRequest,
    bbox: [f32; 3],
    front: &ProjectedView2d,
    top: &ProjectedView2d,
    right: &ProjectedView2d,
    section: &ProjectedView2d,
    section_label: &str,
    gdts: &[GdtCallout],
    hole_count: usize,
    mesh_hash: &str,
) -> Vec<u8> {
    let w_pt = 1190.55_f64;
    let h_pt = 841.89_f64;
    let mut st = String::with_capacity(65_536);

    // White sheet background + round line caps
    let _ = writeln!(st, "1 1 1 rg 0 0 {w_pt:.2} {h_pt:.2} re f 1 J 1 j");

    let draw_line = |s: &mut String, x0: f64, y0: f64, x1: f64, y1: f64, lw: f64, rgb: [f64; 3], dash: Option<&str>| {
        if let Some(d) = dash {
            let _ = write!(s, "[{d}] 0 d ");
        } else {
            let _ = write!(s, "[] 0 d ");
        }
        let _ = writeln!(
            s,
            "{:.3} {:.3} {:.3} RG {:.2} w {:.2} {:.2} m {:.2} {:.2} l S",
            rgb[0], rgb[1], rgb[2], lw, x0, y0, x1, y1
        );
    };
    let draw_rect = |s: &mut String, x: f64, y: f64, w: f64, h: f64, lw: f64, rgb: [f64; 3]| {
        let _ = writeln!(
            s,
            "[] 0 d {:.3} {:.3} {:.3} RG {:.2} w {:.2} {:.2} {:.2} {:.2} re S",
            rgb[0], rgb[1], rgb[2], lw, x, y, w, h
        );
    };
    let draw_text = |s: &mut String, x: f64, y: f64, sz: f64, bold: bool, rgb: [f64; 3], txt: &str| {
        let f = if bold { "/F2" } else { "/F1" };
        let _ = writeln!(
            s,
            "BT {f} {sz:.1} Tf {:.3} {:.3} {:.3} rg {x:.2} {y:.2} Td ({}) Tj ET",
            rgb[0],
            rgb[1],
            rgb[2],
            pdf_escape(txt)
        );
    };

    // ISO A3 Border & Zone Grid
    let blk = [0.08, 0.10, 0.14];
    let blue = [0.07, 0.25, 0.55];
    let red = [0.72, 0.12, 0.14];
    let hatch_col = [0.35, 0.42, 0.52];
    draw_rect(&mut st, 22.0, 22.0, w_pt - 44.0, h_pt - 44.0, 1.4, blk);
    draw_rect(&mut st, 32.0, 32.0, w_pt - 64.0, h_pt - 64.0, 0.7, blk);

    // 4 Viewports arranged cleanly in 2×2 quadrants (leaving bottom-right for GD&T + Title Block)
    let draw_view = |s: &mut String,
                     view: &ProjectedView2d,
                     bx: f64,
                     by: f64,
                     bw: f64,
                     bh: f64,
                     title: &str,
                     dim_x_lbl: &str,
                     dim_y_lbl: &str,
                     section_cut_line: bool| {
        let pad = 34.0;
        let uw = (bw - 2.0 * pad).max(40.0);
        let uh = (bh - 2.0 * pad - 18.0).max(40.0);
        let scale = (uw / view.width_mm.max(1.0) as f64)
            .min(uh / view.height_mm.max(1.0) as f64);
        let dw = view.width_mm as f64 * scale;
        let dh = view.height_mm as f64 * scale;
        let ox = bx + (bw - dw) * 0.5;
        let oy = by + (bh - dh) * 0.5 + 4.0;

        // Subtle view frame + heading
        draw_rect(s, bx, by, bw, bh, 0.35, [0.80, 0.84, 0.90]);
        draw_text(s, bx + 8.0, by + bh - 15.0, 9.0, true, blue, title);

        // Hatch lines first (45° thin lines)
        for &(a, b) in &view.hatch_lines {
            draw_line(
                s,
                ox + a[0] as f64 * scale,
                oy + a[1] as f64 * scale,
                ox + b[0] as f64 * scale,
                oy + b[1] as f64 * scale,
                0.45,
                hatch_col,
                None,
            );
        }
        // Visible / cut edges
        let lw = if view.hatch_lines.is_empty() { 0.85 } else { 1.35 };
        for &(a, b) in &view.edges {
            draw_line(
                s,
                ox + a[0] as f64 * scale,
                oy + a[1] as f64 * scale,
                ox + b[0] as f64 * scale,
                oy + b[1] as f64 * scale,
                lw,
                blk,
                None,
            );
        }
        // Optional Section A-A cutting plane indicator on Top view
        if section_cut_line {
            let cy = oy + dh * req.section_ratio.clamp(0.1, 0.9) as f64;
            draw_line(s, ox - 16.0, cy, ox + dw + 16.0, cy, 1.1, red, Some("8 3 2 3"));
            draw_text(s, ox - 24.0, cy + 4.0, 9.5, true, red, "A");
            draw_text(s, ox + dw + 18.0, cy + 4.0, 9.5, true, red, "A");
        }
        // Overall horizontal & vertical dimensions
        let y_dim = oy - 16.0;
        draw_line(s, ox, oy - 3.0, ox, y_dim - 3.0, 0.4, blue, None);
        draw_line(s, ox + dw, oy - 3.0, ox + dw, y_dim - 3.0, 0.4, blue, None);
        draw_line(s, ox, y_dim, ox + dw, y_dim, 0.55, blue, None);
        draw_text(s, ox + dw * 0.5 - 18.0, y_dim + 3.0, 8.0, true, blue, dim_x_lbl);

        let x_dim = ox + dw + 15.0;
        draw_line(s, ox + dw + 3.0, oy, x_dim + 3.0, oy, 0.4, blue, None);
        draw_line(s, ox + dw + 3.0, oy + dh, x_dim + 3.0, oy + dh, 0.4, blue, None);
        draw_line(s, x_dim, oy, x_dim, oy + dh, 0.55, blue, None);
        draw_text(s, x_dim + 3.0, oy + dh * 0.5, 8.0, true, blue, dim_y_lbl);
    };

    // Quadrant 1 (Top-Left): Front View (XZ)
    draw_view(
        &mut st,
        front,
        44.0,
        435.0,
        545.0,
        365.0,
        "FRONT VIEW (X-Z)",
        &format!("{:.2}", bbox[0]),
        &format!("{:.2}", bbox[2]),
        false,
    );
    // Quadrant 2 (Top-Right): Right Side View (YZ)
    draw_view(
        &mut st,
        right,
        602.0,
        435.0,
        545.0,
        365.0,
        "RIGHT VIEW (Y-Z)",
        &format!("{:.2}", bbox[1]),
        &format!("{:.2}", bbox[2]),
        false,
    );
    // Quadrant 3 (Bottom-Left): Top View (XY) with Section A-A cut line
    draw_view(
        &mut st,
        top,
        44.0,
        48.0,
        440.0,
        374.0,
        "TOP VIEW (X-Y) · CUT A-A",
        &format!("{:.2}", bbox[0]),
        &format!("{:.2}", bbox[1]),
        true,
    );
    // Quadrant 4 (Bottom-Center): Cross-Section View A-A with 45° ISO Hatching!
    draw_view(
        &mut st,
        section,
        496.0,
        198.0,
        365.0,
        224.0,
        section_label,
        &format!("{:.2}", section.width_mm),
        &format!("{:.2}", section.height_mm),
        false,
    );

    // GD&T Feature Control Frames & Surface Finish Ra Table (Right Panel above Title Block)
    let gx = 874.0;
    let gy = 198.0;
    let gw = 273.0;
    let gh = 224.0;
    draw_rect(&mut st, gx, gy, gw, gh, 0.8, blk);
    draw_text(&mut st, gx + 8.0, gy + gh - 16.0, 9.0, true, blue, "GD&T (ISO 1101) & SURFACE FINISH");
    draw_line(&mut st, gx, gy + gh - 22.0, gx + gw, gy + gh - 22.0, 0.6, blk, None);

    // Surface Roughness Tick Symbol + Ra value
    let ry = gy + gh - 42.0;
    draw_line(&mut st, gx + 10.0, ry + 5.0, gx + 16.0, ry - 2.0, 0.9, blk, None);
    draw_line(&mut st, gx + 16.0, ry - 2.0, gx + 26.0, ry + 12.0, 0.9, blk, None);
    draw_line(&mut st, gx + 26.0, ry + 12.0, gx + 48.0, ry + 12.0, 0.9, blk, None);
    draw_text(
        &mut st,
        gx + 54.0,
        ry + 2.0,
        8.5,
        true,
        blk,
        &format!("ALL SURFACES: Ra {:.1} um | {}", req.surface_ra_um, req.general_tolerance),
    );
    draw_text(
        &mut st,
        gx + 10.0,
        ry - 15.0,
        7.8,
        false,
        [0.25, 0.30, 0.38],
        &format!("DETECTED HOLES: {} | DATUM A: PRIMARY PLANE", hole_count),
    );

    // Draw each ISO 1101 Feature Control Frame [ SYM | TOL | DATUM ]
    let mut fy = ry - 44.0;
    for g in gdts.iter().take(6) {
        draw_rect(&mut st, gx + 10.0, fy, 42.0, 18.0, 0.7, blk);
        draw_rect(&mut st, gx + 52.0, fy, 54.0, 18.0, 0.7, blk);
        draw_rect(&mut st, gx + 106.0, fy, 46.0, 18.0, 0.7, blk);
        draw_text(&mut st, gx + 14.0, fy + 5.0, 8.0, true, red, g.symbol.code());
        let tol_str = if g.diameter_zone {
            format!("D{:.2}", g.tolerance_mm)
        } else {
            format!("{:.2}", g.tolerance_mm)
        };
        draw_text(&mut st, gx + 57.0, fy + 5.0, 8.0, true, blk, &tol_str);
        let dref = if g.datum_ref.is_empty() { "-" } else { &g.datum_ref };
        draw_text(&mut st, gx + 112.0, fy + 5.0, 8.0, true, blue, dref);
        draw_text(&mut st, gx + 158.0, fy + 5.0, 7.2, false, blk, &g.feature_note);
        fy -= 23.0;
    }

    // Bottom-Right ISO Title Block
    let tx = 496.0;
    let ty = 48.0;
    let tw = 651.0;
    let th = 138.0;
    draw_rect(&mut st, tx, ty, tw, th, 1.2, blk);
    draw_line(&mut st, tx, ty + 96.0, tx + tw, ty + 96.0, 0.7, blk, None);
    draw_line(&mut st, tx, ty + 52.0, tx + tw, ty + 52.0, 0.7, blk, None);
    draw_line(&mut st, tx + 320.0, ty, tx + 320.0, ty + th, 0.7, blk, None);
    draw_text(&mut st, tx + 10.0, ty + 112.0, 12.0, true, blk, &format!("PART: {}", req.part_id));
    draw_text(&mut st, tx + 330.0, ty + 112.0, 10.0, true, blue, "SOLID STUDIO · ISO 128 / 1101 A3");
    draw_text(&mut st, tx + 10.0, ty + 68.0, 8.5, false, blk, &format!("MATERIAL: {}", req.material_label));
    draw_text(&mut st, tx + 330.0, ty + 68.0, 8.5, false, blk, &format!("PROCESS: {} | UNITS: mm", req.process_label));
    draw_text(
        &mut st,
        tx + 10.0,
        ty + 22.0,
        8.0,
        false,
        blk,
        &format!("BBOX: {:.2} x {:.2} x {:.2} mm | GEN TOL: {}", bbox[0], bbox[1], bbox[2], req.general_tolerance),
    );
    draw_text(
        &mut st,
        tx + 330.0,
        ty + 22.0,
        8.0,
        false,
        blk,
        &format!("MESH SHA256: {} | REV: 1.0", &mesh_hash[..mesh_hash.len().min(12)]),
    );

    // Assemble valid PDF 1.4 binary with exact byte-offset xref table
    let mut pdf = Vec::<u8>::with_capacity(st.len() + 2048);
    pdf.extend_from_slice(b"%PDF-1.4\n%\xE2\xE3\xCF\xD3\n");
    let mut offsets = vec![0usize];
    let push_obj = |buf: &mut Vec<u8>, offs: &mut Vec<usize>, id: usize, body: &str| {
        offs.push(buf.len());
        buf.extend_from_slice(format!("{id} 0 obj\n{body}\nendobj\n").as_bytes());
    };
    push_obj(&mut pdf, &mut offsets, 1, "<< /Type /Catalog /Pages 2 0 R >>");
    push_obj(&mut pdf, &mut offsets, 2, "<< /Type /Pages /Kids [3 0 R] /Count 1 >>");
    push_obj(
        &mut pdf,
        &mut offsets,
        3,
        &format!(
            "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 {w_pt:.2} {h_pt:.2}] \
             /Resources << /Font << /F1 4 0 R /F2 5 0 R >> >> /Contents 6 0 R >>"
        ),
    );
    push_obj(&mut pdf, &mut offsets, 4, "<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>");
    push_obj(&mut pdf, &mut offsets, 5, "<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica-Bold >>");
    push_obj(
        &mut pdf,
        &mut offsets,
        6,
        &format!("<< /Length {} >>\nstream\n{st}endstream", st.len()),
    );

    let xref_pos = pdf.len();
    pdf.extend_from_slice(format!("xref\n0 {}\n0000000000 65535 f \n", offsets.len()).as_bytes());
    for off in offsets.iter().skip(1) {
        pdf.extend_from_slice(format!("{off:010} 00000 n \n").as_bytes());
    }
    pdf.extend_from_slice(
        format!(
            "trailer\n<< /Size {} /Root 1 0 R >>\nstartxref\n{xref_pos}\n%%EOF\n",
            offsets.len()
        )
        .as_bytes(),
    );
    pdf
}

/// Export all 4 views (Front + Top + Right + Hatched Section A-A), dimensions & GD&T callouts to AutoCAD `.dxf`.
fn build_drawing_dxf(
    req: &Drawing2dRequest,
    bbox: [f32; 3],
    front: &ProjectedView2d,
    top: &ProjectedView2d,
    right: &ProjectedView2d,
    section: &ProjectedView2d,
    section_label: &str,
    gdts: &[GdtCallout],
) -> String {
    let mut dxf = String::with_capacity(32_768);
    let _ = writeln!(dxf, "0\nSECTION\n2\nHEADER\n9\n$ACADVER\n1\nAC1009\n9\n$INSUNITS\n70\n4\n0\nENDSEC");
    let _ = writeln!(dxf, "0\nSECTION\n2\nTABLES\n0\nTABLE\n2\nLAYER\n70\n6");
    for (name, color) in [
        ("VISIBLE", 7),
        ("SECTION_CUT", 1),
        ("HATCH", 8),
        ("DIMENSIONS", 5),
        ("GDT", 2),
        ("TITLEBLOCK", 3),
    ] {
        let _ = writeln!(dxf, "0\nLAYER\n2\n{name}\n70\n0\n62\n{color}\n6\nCONTINUOUS");
    }
    let _ = writeln!(dxf, "0\nENDTAB\n0\nENDSEC\n0\nSECTION\n2\nENTITIES");

    let emit_line = |out: &mut String, layer: &str, x0: f32, y0: f32, x1: f32, y1: f32| {
        let _ = writeln!(
            out,
            "0\nLINE\n8\n{layer}\n10\n{x0:.3}\n20\n{y0:.3}\n30\n0.0\n11\n{x1:.3}\n21\n{y1:.3}\n31\n0.0"
        );
    };
    let emit_text = |out: &mut String, layer: &str, x: f32, y: f32, h: f32, txt: &str| {
        let _ = writeln!(
            out,
            "0\nTEXT\n8\n{layer}\n10\n{x:.3}\n20\n{y:.3}\n30\n0.0\n40\n{h:.2}\n1\n{txt}"
        );
    };

    let gap = (bbox[0].max(bbox[1]).max(bbox[2]) * 0.35).max(25.0);
    let placements = [
        (front, 0.0, top.height_mm + gap, "VISIBLE", "FRONT VIEW (X-Z)"),
        (right, front.width_mm + gap, top.height_mm + gap, "VISIBLE", "RIGHT VIEW (Y-Z)"),
        (top, 0.0, 0.0, "VISIBLE", "TOP VIEW (X-Y)"),
        (section, front.width_mm + gap, 0.0, "SECTION_CUT", section_label),
    ];

    for (v, ox, oy, layer, title) in placements {
        for &(a, b) in &v.edges {
            emit_line(&mut dxf, layer, ox + a[0], oy + a[1], ox + b[0], oy + b[1]);
        }
        for &(a, b) in &v.hatch_lines {
            emit_line(&mut dxf, "HATCH", ox + a[0], oy + a[1], ox + b[0], oy + b[1]);
        }
        emit_text(&mut dxf, "DIMENSIONS", ox, oy - 8.0, 3.5, title);
    }

    // GD&T & Title Block notes
    let tx = front.width_mm + right.width_mm + gap * 1.5;
    let mut ty = top.height_mm + front.height_mm;
    emit_text(
        &mut dxf,
        "TITLEBLOCK",
        tx,
        ty,
        4.5,
        &format!("PART: {} | {} | {}", req.part_id, req.material_label, req.process_label),
    );
    ty -= 9.0;
    emit_text(
        &mut dxf,
        "GDT",
        tx,
        ty,
        3.5,
        &format!("GEN TOL: {} | SURFACE FINISH: Ra {:.1} um", req.general_tolerance, req.surface_ra_um),
    );
    for g in gdts {
        ty -= 7.5;
        let z = if g.diameter_zone { "D" } else { "" };
        emit_text(
            &mut dxf,
            "GDT",
            tx,
            ty,
            3.2,
            &format!("[ {} | {z}{:.2} | {} ] {}", g.symbol.code(), g.tolerance_mm, g.datum_ref, g.feature_note),
        );
    }

    let _ = writeln!(dxf, "0\nENDSEC\n0\nEOF");
    dxf
}

/// Generate a complete 2D ISO 128/1101 engineering drawing (Front + Top + Right + Hatched Section A-A
/// + GD&T + Ra) exported simultaneously as pure-Rust A3 PDF 1.4 and AutoCAD ASCII `.dxf`.
pub fn generate_2d_drawing(
    mesh: &[Triangle],
    req: &Drawing2dRequest,
) -> Result<Drawing2dReport, String> {
    let (lo, hi) = bounds(mesh)?;
    let bbox = [r2(hi[0] - lo[0]), r2(hi[1] - lo[1]), r2(hi[2] - lo[2])];
    let mesh_hash = crate::dfm::digest(mesh);

    let front = project_orthographic_view(mesh, "FRONT", 0, 2, 1, lo, hi);
    let top = project_orthographic_view(mesh, "TOP", 0, 1, 2, lo, hi);
    let right = project_orthographic_view(mesh, "RIGHT", 1, 2, 0, lo, hi);

    let (sec_axis, sec_axis_lbl) = match req.section_axis.trim().to_ascii_lowercase().as_str() {
        "x" => (0usize, "X"),
        "z" => (2usize, "Z"),
        _ => (1usize, "Y"),
    };
    let ratio = req.section_ratio.clamp(0.1, 0.9);
    let sec_coord = lo[sec_axis] + (hi[sec_axis] - lo[sec_axis]) * ratio;
    let section = build_section_view_aa(mesh, sec_axis, sec_coord, lo, hi);
    let section_label = format!("SECTION A-A ({sec_axis_lbl}={sec_coord:.1} mm)");

    // Auto-detect holes for default GD&T callouts if user didn't pass custom callouts
    let afr = cnc_cam::recognize_cnc_features(mesh, 6.0, cnc_cam::CncMaterial::Al6061T6).ok();
    let hole_count = afr.as_ref().map_or(0, |a| a.holes.len());

    let mut gdts = req.gdt_callouts.clone();
    if gdts.is_empty() {
        let is_precision = req.process_label.to_ascii_lowercase().contains("cnc")
            || req.process_label.contains("钣金");
        gdts.push(GdtCallout {
            symbol: GdtSymbol::Flatness,
            tolerance_mm: if is_precision { 0.05 } else { 0.15 },
            diameter_zone: false,
            datum_ref: "A".into(),
            feature_note: "PRIMARY MOUNTING DATUM A".into(),
        });
        gdts.push(GdtCallout {
            symbol: GdtSymbol::Perpendicularity,
            tolerance_mm: if is_precision { 0.08 } else { 0.20 },
            diameter_zone: false,
            datum_ref: "A".into(),
            feature_note: "MATING SIDE WALL TO DATUM A".into(),
        });
        if hole_count > 0 {
            gdts.push(GdtCallout {
                symbol: GdtSymbol::Position,
                tolerance_mm: if is_precision { 0.10 } else { 0.25 },
                diameter_zone: true,
                datum_ref: "A|B".into(),
                feature_note: format!("{hole_count}x MOUNTING HOLES TRUE POSITION"),
            });
        }
        gdts.push(GdtCallout {
            symbol: GdtSymbol::Profile,
            tolerance_mm: if is_precision { 0.15 } else { 0.30 },
            diameter_zone: false,
            datum_ref: "A".into(),
            feature_note: "GENERAL OUTER CONTOUR PROFILE".into(),
        });
    }

    let pdf_bytes = build_a3_pdf(
        req,
        bbox,
        &front,
        &top,
        &right,
        &section,
        &section_label,
        &gdts,
        hole_count,
        &mesh_hash,
    );
    let pdf_sha256 = format!("{:x}", Sha256::digest(&pdf_bytes));

    let dxf_content = build_drawing_dxf(
        req,
        bbox,
        &front,
        &top,
        &right,
        &section,
        &section_label,
        &gdts,
    );
    let dxf_sha256 = format!("{:x}", Sha256::digest(dxf_content.as_bytes()));

    let total_vector_segments = front.edges.len()
        + top.edges.len()
        + right.edges.len()
        + section.edges.len()
        + section.hatch_lines.len();

    Ok(Drawing2dReport {
        part_id: req.part_id.clone(),
        bbox_size_mm: bbox,
        material_label: req.material_label.clone(),
        process_label: req.process_label.clone(),
        general_tolerance: req.general_tolerance.clone(),
        surface_ra_um: req.surface_ra_um,
        section_label,
        section_coord_mm: r2(sec_coord),
        detected_hole_count: hole_count,
        gdt_callouts: gdts,
        views: vec![
            "FRONT (X-Z)".into(),
            "TOP (X-Y)".into(),
            "RIGHT (Y-Z)".into(),
            "SECTION A-A (HATCHED)".into(),
        ],
        total_vector_segments,
        section_hatch_count: section.hatch_lines.len(),
        pdf_bytes,
        pdf_sha256,
        dxf_content,
        dxf_sha256,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::sheet_metal::build_bent_sheet_bracket;

    #[test]
    fn drawing_2d_generates_hatched_section_aa_gdt_pdf_and_dxf() {
        let tris = build_bent_sheet_bracket(
            100.0,
            60.0,
            3.0,
            18.0,
            &[([-25.0, 0.0], 4.2), ([25.0, 0.0], 4.2)],
        )
        .unwrap();
        let req = Drawing2dRequest {
            part_id: "bracket_a3".into(),
            material_label: "AL 5052-H32".into(),
            process_label: "CNC / Sheet Metal".into(),
            surface_ra_um: 1.6,
            ..Default::default()
        };
        let rep = generate_2d_drawing(&tris, &req).unwrap();
        assert_eq!(rep.views.len(), 4);
        assert!(rep.section_hatch_count > 5, "hatch={}", rep.section_hatch_count);
        assert!(rep.pdf_bytes.starts_with(b"%PDF-1.4"));
        assert!(rep.pdf_bytes.ends_with(b"%%EOF\n"));
        assert!(rep.dxf_content.contains("HATCH"));
        assert!(rep.dxf_content.contains("GDT"));
        assert!(rep.dxf_content.ends_with("EOF\n"));
        assert!(rep.gdt_callouts.len() >= 3);
    }
}
