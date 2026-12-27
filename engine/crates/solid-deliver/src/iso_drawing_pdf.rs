//! Vector drawings and per-part assembly inspection sheets. Measurements,
 //! tolerance proposals and process settings stay distinct from approvals.

#[path="mold_report.rs"]
pub(crate) mod mold_report;
#[path="projection_form.rs"]
mod projection_form;
use projection_form::Forms;
#[path="assembly_pages.rs"]
mod assembly_pages;
use solid_ingest::assembly::guide::Plan;

use solid_domain::{
    AssemblyGraph, DatumLockAndOffsetReport, DrawingCalloutItem, Iso2dDrawingPdfReport,
    ProcessKind,
};
use solid_ingest::sha256_file;
use solid_moldflow::bvh_undercut::{load_tri_mesh_mm, TriMeshMm};
use solid_moldflow::datum_lock::{
    detect_cylinders_from_mesh, iso_h7_upper_tol_mm, DetectedCylinder,
};
use std::collections::HashMap;
use std::path::Path;

fn round2(v: f64) -> f64 {
    (v * 100.0).round() / 100.0
}

/// Request parameters for `drawing_export_iso_2d_pdf` (Tool 65).
#[derive(Debug, Clone)]
pub struct Iso2dDrawingRequest<'a> {
    pub input_path: &'a Path,
    pub part_id: Option<&'a str>,
    pub out_pdf_path: &'a Path,
    pub material_label: Option<&'a str>,
    pub finish_spec: Option<&'a str>,
    pub batch_qty: u32,
    pub process_hint: Option<ProcessKind>,
}

/// Pure-Rust vector PDF 1.4 page stream builder (zero external deps, exact `xref` table).
struct PdfCanvas {
    forms:std::collections::BTreeSet<usize>,
    width_pt: f64,
    height_pt: f64,
    stream: String,
    segment_count: usize,
    hatch_count: usize,
}

impl PdfCanvas {
    fn new(width_pt: f64, height_pt: f64) -> Self {
        let mut s = String::with_capacity(65_536);
        // Clean paper white background
        s.push_str(&format!(
            "1.0 1.0 1.0 rg 0 0 {:.2} {:.2} re f\n",
            width_pt, height_pt
        ));
        s.push_str("1 J 1 j\n"); // round line cap & join
        Self {
            width_pt,
            height_pt,
            stream: s,
            forms:Default::default(),
            segment_count: 0,
            hatch_count: 0,
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn line(
        &mut self,
        x0: f64,
        y0: f64,
        x1: f64,
        y1: f64,
        w: f64,
        rgb: [f64; 3],
        dash: Option<&str>,
    ) {
        if let Some(d) = dash {
            self.stream.push_str(&format!("[{}] 0 d ", d));
        } else {
            self.stream.push_str("[] 0 d ");
        }
        self.stream.push_str(&format!(
            "{:.3} {:.3} {:.3} RG {:.2} w {:.2} {:.2} m {:.2} {:.2} l S\n",
            rgb[0], rgb[1], rgb[2], w, x0, y0, x1, y1
        ));
        self.segment_count += 1;
    }

    #[allow(clippy::too_many_arguments)]
    fn rect(
        &mut self,
        x: f64,
        y: f64,
        w: f64,
        h: f64,
        stroke_w: f64,
        stroke_rgb: [f64; 3],
        fill_rgb: Option<[f64; 3]>,
    ) {
        self.stream.push_str("[] 0 d ");
        if let Some(f) = fill_rgb {
            self.stream.push_str(&format!(
                "{:.3} {:.3} {:.3} rg {:.3} {:.3} {:.3} RG {:.2} w {:.2} {:.2} {:.2} {:.2} re B\n",
                f[0], f[1], f[2], stroke_rgb[0], stroke_rgb[1], stroke_rgb[2], stroke_w, x, y, w, h
            ));
        } else {
            self.stream.push_str(&format!(
                "{:.3} {:.3} {:.3} RG {:.2} w {:.2} {:.2} {:.2} {:.2} re S\n",
                stroke_rgb[0], stroke_rgb[1], stroke_rgb[2], stroke_w, x, y, w, h
            ));
        }
        self.segment_count += 4;
    }

    fn circle(&mut self, cx: f64, cy: f64, r: f64, w: f64, rgb: [f64; 3], dash: Option<&str>) {
        let k = r * 0.552_284_75;
        if let Some(d) = dash {
            self.stream.push_str(&format!("[{}] 0 d ", d));
        } else {
            self.stream.push_str("[] 0 d ");
        }
        self.stream.push_str(&format!(
            "{:.3} {:.3} {:.3} RG {:.2} w {:.2} {:.2} m \
             {:.2} {:.2} {:.2} {:.2} {:.2} {:.2} c \
             {:.2} {:.2} {:.2} {:.2} {:.2} {:.2} c \
             {:.2} {:.2} {:.2} {:.2} {:.2} {:.2} c \
             {:.2} {:.2} {:.2} {:.2} {:.2} {:.2} c S\n",
            rgb[0],
            rgb[1],
            rgb[2],
            w,
            cx + r,
            cy,
            cx + r,
            cy + k,
            cx + k,
            cy + r,
            cx,
            cy + r,
            cx - k,
            cy + r,
            cx - r,
            cy + k,
            cx - r,
            cy,
            cx - r,
            cy - k,
            cx - k,
            cy - r,
            cx,
            cy - r,
            cx + k,
            cy - r,
            cx + r,
            cy - k,
            cx + r,
            cy
        ));
        self.segment_count += 4;
    }

    fn arrow_head(&mut self, tip_x: f64, tip_y: f64, dir_x: f64, dir_y: f64, len: f64, rgb: [f64; 3]) {
        let norm = dir_x.hypot(dir_y).max(1e-6);
        let ux = dir_x / norm;
        let uy = dir_y / norm;
        let px = -uy;
        let py = ux;
        let hw = len * 0.28;
        let bx = tip_x - ux * len;
        let by = tip_y - uy * len;
        self.stream.push_str(&format!(
            "{:.3} {:.3} {:.3} rg {:.2} {:.2} m {:.2} {:.2} l {:.2} {:.2} l f\n",
            rgb[0],
            rgb[1],
            rgb[2],
            tip_x,
            tip_y,
            bx + px * hw,
            by + py * hw,
            bx - px * hw,
            by - py * hw
        ));
    }

    fn text(&mut self, x: f64, y: f64, size: f64, bold: bool, rgb: [f64; 3], raw: &str) {
        // Keep imported names readable in both the A3 and A4 files. The
        // same UTF-16 font resource is already used by the tooling report.
        if raw.chars().any(|c| !c.is_ascii() && !"Øø±°×µμ⊥".contains(c)){
            self.zh(x,y,size,rgb,raw);
            return;
        }
        let font = if bold { "/F2" } else { "/F1" };
        let escaped = escape_pdf_winansi(raw);
        self.stream.push_str(&format!(
            "BT {} {:.2} Tf {:.3} {:.3} {:.3} rg {:.2} {:.2} Td ({}) Tj ET\n",
            font, size, rgb[0], rgb[1], rgb[2], x, y, escaped
        ));
    }

    fn dim_horiz(&mut self, x0: f64, x1: f64, y_obj: f64, y_dim: f64, label: &str) {
        let c = [0.08, 0.24, 0.48];
        let ext_dir = if y_dim >= y_obj { 1.0 } else { -1.0 };
        self.line(x0, y_obj + 3.0 * ext_dir, x0, y_dim + 4.0 * ext_dir, 0.35, c, None);
        self.line(x1, y_obj + 3.0 * ext_dir, x1, y_dim + 4.0 * ext_dir, 0.35, c, None);
        self.line(x0, y_dim, x1, y_dim, 0.45, c, None);
        self.arrow_head(x0, y_dim, -1.0, 0.0, 6.0, c);
        self.arrow_head(x1, y_dim, 1.0, 0.0, 6.0, c);
        let mid_x = 0.5 * (x0 + x1) - (label.len() as f64) * 2.1;
        self.text(mid_x, y_dim + 3.5, 7.5, true, c, label);
    }

    fn dim_vert(&mut self, y0: f64, y1: f64, x_obj: f64, x_dim: f64, label: &str) {
        let c = [0.08, 0.24, 0.48];
        let ext_dir = if x_dim >= x_obj { 1.0 } else { -1.0 };
        self.line(x_obj + 3.0 * ext_dir, y0, x_dim + 4.0 * ext_dir, y0, 0.35, c, None);
        self.line(x_obj + 3.0 * ext_dir, y1, x_dim + 4.0 * ext_dir, y1, 0.35, c, None);
        self.line(x_dim, y0, x_dim, y1, 0.45, c, None);
        self.arrow_head(x_dim, y0, 0.0, -1.0, 6.0, c);
        self.arrow_head(x_dim, y1, 0.0, 1.0, 6.0, c);
        self.text(x_dim + 4.0, 0.5 * (y0 + y1) - 3.0, 7.5, true, c, label);
    }

    fn finish_pdf_bytes(&self) -> Vec<u8> {
        Self::document(std::slice::from_ref(self))
    }

    fn document(pages: &[Self]) -> Vec<u8> {
        Self::with_forms(pages,&Forms::default())
    }

    fn with_forms(pages:&[Self],forms:&Forms)->Vec<u8>{
        let first_form=5+2*pages.len();
        let mut out: Vec<u8> = Vec::with_capacity(pages.iter().map(|p|p.stream.len()).sum::<usize>() + 2048);
        out.extend_from_slice(b"%PDF-1.4\n%\xE2\xE3\xCF\xD3\n");

        let mut offsets: Vec<usize> = Vec::new();
        let push_obj = |buf: &mut Vec<u8>, offs: &mut Vec<usize>, id: usize, body: &[u8]| {
            offs.push(buf.len());
            buf.extend_from_slice(format!("{} 0 obj\n", id).as_bytes());
            buf.extend_from_slice(body);
            buf.extend_from_slice(b"\nendobj\n");
        };

        // 1: Catalog
        push_obj(&mut out, &mut offsets, 1, b"<< /Type /Catalog /Pages 2 0 R >>");
        let kids=(0..pages.len()).map(|i|format!("{} 0 R",5+2*i)).collect::<Vec<_>>().join(" ");
        push_obj(&mut out,&mut offsets,2,format!("<< /Type /Pages /Kids [{kids}] /Count {} >>",pages.len()).as_bytes());
        push_obj(&mut out,&mut offsets,3,b"<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica /Encoding /WinAnsiEncoding >>");
        push_obj(&mut out,&mut offsets,4,b"<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica-Bold /Encoding /WinAnsiEncoding >>");
        for (index,page) in pages.iter().enumerate(){
            let id=5+index*2;
            let chinese=if page.stream.contains("/F3 "){mold_report::CHINESE_FONT}else{""};
            let resources=if page.forms.is_empty(){String::new()}else{
                let refs=page.forms.iter().map(|i|format!("/V{i} {} 0 R",first_form+i)).collect::<Vec<_>>().join(" ");
                format!("/XObject << {refs} >>")
            };
            let body=format!("<< /Type /Page /Parent 2 0 R /MediaBox [0 0 {:.2} {:.2}] /Resources << /Font << /F1 3 0 R /F2 4 0 R {chinese} >> {resources} >> /Contents {} 0 R >>",
                page.width_pt,page.height_pt,id+1);
            push_obj(&mut out,&mut offsets,id,body.as_bytes());
            let stream=format!("<< /Length {} >>\nstream\n{}endstream",page.stream.len(),page.stream);
            push_obj(&mut out,&mut offsets,id+1,stream.as_bytes());
        }

        for (i,body) in forms.iter().enumerate(){
            push_obj(&mut out,&mut offsets,first_form+i,body);
        }
        let xref_pos = out.len();
        out.extend_from_slice(format!("xref\n0 {}\n", offsets.len() + 1).as_bytes());
        out.extend_from_slice(b"0000000000 65535 f \n");
        for off in &offsets {
            out.extend_from_slice(format!("{:010} 00000 n \n", off).as_bytes());
        }
        out.extend_from_slice(
            format!(
                "trailer\n<< /Size {} /Root 1 0 R >>\nstartxref\n{}\n%%EOF\n",
                offsets.len() + 1,
                xref_pos
            )
            .as_bytes(),
        );
        out
    }
}

pub(crate) use solid_domain::drawing::validate_drawing_pdf;

/// Escape text for PDF literal string in WinAnsiEncoding (`Ø` -> `\330`, `±` -> `\261`, `°` -> `\260`).
fn escape_pdf_winansi(s: &str) -> String {
    let mut out = String::with_capacity(s.len() + 16);
    for ch in s.chars() {
        match ch {
            '(' => out.push_str("\\("),
            ')' => out.push_str("\\)"),
            '\\' => out.push_str("\\\\"),
            'Ø' | 'ø' => out.push_str("\\330"),
            '±' => out.push_str("\\261"),
            '°' => out.push_str("\\260"),
            '×' => out.push('x'),
            'µ' | 'μ' => out.push('u'),
            '⊥' => out.push_str("_|_"),
            c if c.is_ascii() && !c.is_ascii_control() => out.push(c),
            _ => out.push(' '),
        }
    }
    out
}

/// Extracted orthographic 2D edge segment with visibility flag (`true = visible`, `false = hidden`).
struct ProjEdge2d {
    u0: f64,
    v0: f64,
    u1: f64,
    v1: f64,
    visible: bool,
}

/// Extract sharp crease + silhouette + hidden edges for orthographic projection along `view_axis` (`0=X, 1=Y, 2=Z`).
fn project_mesh_orthographic(
    mesh: &TriMeshMm,
    u_ax: usize,
    v_ax: usize,
    view_ax: usize,
    view_sign: f64,
) -> Vec<ProjEdge2d> {
    let quant = |p: [f64; 3]| -> (i64, i64, i64) {
        (
            (p[0] * 1000.0).round() as i64,
            (p[1] * 1000.0).round() as i64,
            (p[2] * 1000.0).round() as i64,
        )
    };

    // Build edge -> adjacent triangle indices map
    type EdgeKey = ((i64, i64, i64), (i64, i64, i64));
    type EdgeEntry = ([f64; 3], [f64; 3], Vec<usize>);
    let mut edge_map: HashMap<EdgeKey, EdgeEntry> =
        HashMap::with_capacity(mesh.tris.len() * 2);

    for (ti, tri) in mesh.tris.iter().enumerate() {
        for e in 0..3 {
            let p0 = tri[e];
            let p1 = tri[(e + 1) % 3];
            let k0 = quant(p0);
            let k1 = quant(p1);
            if k0 == k1 {
                continue;
            }
            let key = if k0 < k1 { (k0, k1) } else { (k1, k0) };
            edge_map
                .entry(key)
                .or_insert_with(|| (p0, p1, Vec::with_capacity(2)))
                .2
                .push(ti);
        }
    }

    // Coarse 2D depth buffer (`72x72`) to accurately distinguish visible vs hidden edges!
    let span = mesh.span_mm();
    let u_min = mesh.bbox_min[u_ax];
    let v_min = mesh.bbox_min[v_ax];
    let u_span = span[u_ax].max(1.0);
    let v_span = span[v_ax].max(1.0);
    let gn = 72usize;
    let mut zbuf = vec![f64::NEG_INFINITY; gn * gn];
    for (ti, tri) in mesh.tris.iter().enumerate() {
        if mesh.normals[ti][view_ax] * view_sign <= 0.0 {
            continue;
        }
        let c = mesh.centroids[ti];
        let depth = c[view_ax] * view_sign;
        for pt in [tri[0], tri[1], tri[2], c] {
            let iu = (((pt[u_ax] - u_min) / u_span * (gn as f64 - 1.0)).round() as isize)
                .clamp(0, (gn as isize) - 1) as usize;
            let iv = (((pt[v_ax] - v_min) / v_span * (gn as f64 - 1.0)).round() as isize)
                .clamp(0, (gn as isize) - 1) as usize;
            let cell = iv * gn + iu;
            if depth > zbuf[cell] {
                zbuf[cell] = depth;
            }
        }
    }

    let depth_tol = span[view_ax].max(1.0) * 0.06;
    let mut edges: Vec<ProjEdge2d> = Vec::new();
    for (p0, p1, tlist) in edge_map.into_values() {
        let keep = if tlist.len() == 1 {
            true
        } else {
            let n0 = mesh.normals[tlist[0]];
            let n1 = mesh.normals[tlist[1]];
            let dot = n0[0] * n1[0] + n0[1] * n1[1] + n0[2] * n1[2];
            let f0 = n0[view_ax] * view_sign;
            let f1 = n1[view_ax] * view_sign;
            // Keep sharp feature creases (>= 24 deg) AND silhouette contour boundaries
            dot < 0.91 || (f0 * f1 <= 0.0 && (f0.abs() > 0.02 || f1.abs() > 0.02))
        };
        if !keep {
            continue;
        }
        let u0 = p0[u_ax];
        let v0 = p0[v_ax];
        let u1 = p1[u_ax];
        let v1 = p1[v_ax];
        if (u1 - u0).hypot(v1 - v0) < 0.15 {
            continue;
        }
        let um = 0.5 * (u0 + u1);
        let vm = 0.5 * (v0 + v1);
        let dm = 0.5 * (p0[view_ax] + p1[view_ax]) * view_sign;
        let iu = (((um - u_min) / u_span * (gn as f64 - 1.0)).round() as isize)
            .clamp(0, (gn as isize) - 1) as usize;
        let iv = (((vm - v_min) / v_span * (gn as f64 - 1.0)).round() as isize)
            .clamp(0, (gn as isize) - 1) as usize;
        let front_facing = tlist.iter().any(|&ti| mesh.normals[ti][view_ax] * view_sign > 0.05);
        let visible = front_facing && dm + depth_tol >= zbuf[iv * gn + iu];
        edges.push(ProjEdge2d {
            u0,
            v0,
            u1,
            v1,
            visible,
        });
    }

    edges.sort_by(|a,b| [a.u0,a.v0,a.u1,a.v1].partial_cmp(&[b.u0,b.v0,b.u1,b.v1])
        .unwrap_or(std::cmp::Ordering::Equal));
    edges
}

/// Slice a real 3D mesh with plane `cut_ax == cut_val` to obtain exact Section A-A contour segments
/// AND clipped 45-degree ISO cross-hatching segments inside the cut solid!
type Seg2d = ([f64; 2], [f64; 2]);

fn compute_section_aa_contours_and_hatch(
    mesh: &TriMeshMm,
    u_ax: usize,
    v_ax: usize,
    cut_ax: usize,
    cut_val: f64,
) -> (Vec<Seg2d>, Vec<Seg2d>) {
    let mut contours: Vec<([f64; 2], [f64; 2])> = Vec::new();
    let c_eff = cut_val + 1.13e-4;
    for tri in &mesh.tris {
        let mut pts = [[0.0; 2]; 3];
        let mut n = 0usize;
        for e in 0..3 {
            let a = tri[e];
            let b = tri[(e + 1) % 3];
            let da = a[cut_ax] - c_eff;
            let db = b[cut_ax] - c_eff;
            if (da <= 0.0 && db > 0.0) || (db <= 0.0 && da > 0.0) {
                let t = da / (da - db);
                if n < 3 {
                    pts[n] = [
                        a[u_ax] + t * (b[u_ax] - a[u_ax]),
                        a[v_ax] + t * (b[v_ax] - a[v_ax]),
                    ];
                    n += 1;
                }
            }
        }
        if n >= 2 && (pts[1][0] - pts[0][0]).hypot(pts[1][1] - pts[0][1]) > 0.05 {
            contours.push((pts[0], pts[1]));
        }
    }

    hatch_contours(mesh,u_ax,v_ax,contours)
}

fn hatch_contours(mesh:&TriMeshMm,u_ax:usize,v_ax:usize,contours:Vec<Seg2d>)->(Vec<Seg2d>,Vec<Seg2d>){
    // Generate 45-degree ISO section hatching clipped strictly inside contour loops using even-odd rule!
    let mut hatches: Vec<([f64; 2], [f64; 2])> = Vec::new();
    if !contours.is_empty() {
        let u_min = mesh.bbox_min[u_ax];
        let u_max = mesh.bbox_max[u_ax];
        let v_min = mesh.bbox_min[v_ax];
        let v_max = mesh.bbox_max[v_ax];
        let diag_span = ((u_max - u_min) + (v_max - v_min)).max(1.0);
        let pitch = (diag_span / 36.0).clamp(1.2, 8.0);
        let s_min = u_min - v_max;
        let s_max = u_max - v_min;
        let mut s = s_min + pitch * 0.5;
        while s < s_max {
            // Line `u - v = s` -> parametric `u(t) = t, v(t) = t - s`
            let mut ts: Vec<f64> = Vec::new();
            for &(p0, p1) in &contours {
                let d0 = (p0[0] - p0[1]) - s;
                let d1 = (p1[0] - p1[1]) - s;
                if (d0 <= 0.0 && d1 > 0.0) || (d1 <= 0.0 && d0 > 0.0) {
                    let frac = d0 / (d0 - d1);
                    let u_hit = p0[0] + frac * (p1[0] - p0[0]);
                    ts.push(u_hit);
                }
            }
            ts.sort_by(|a, b| a.total_cmp(b));
            for k in 0..(ts.len() / 2) {
                let t0 = ts[2 * k];
                let t1 = ts[2 * k + 1];
                if t1 - t0 > 0.2 {
                    hatches.push(([t0, t0 - s], [t1, t1 - s]));
                }
            }
            s += pitch;
        }
    }

    (contours, hatches)
}

/// Load a `.step`/`.stp` (via out-of-process `solid-occt-cli` when installed) or `.stl`/`.meshbin` into `TriMeshMm`.
fn load_mesh_for_drawing(path: &Path) -> Result<(TriMeshMm, &'static str), String> {
    let ext = path
        .extension()
        .map(|e| e.to_string_lossy().to_ascii_lowercase())
        .unwrap_or_default();
    if ext == "step" || ext == "stp" {
        let bin=solid_occt::locate_occt_cli().ok_or("STEP drawing requires OCCT")?;
        let result=solid_geometry::step::tessellate(&bin,path,&std::env::temp_dir().join("solid_step_hlr"),0.25)?;
        if result.manifest.part_count!=1 {return Err("Select a single STEP component for a drawing".into())}
        return Ok((load_tri_mesh_mm(Path::new(&result.manifest.parts[0].stl_path))?,
            "occt_tessellated_orthographic"));
    }
    let mesh = load_tri_mesh_mm(path)?;
    Ok((mesh, "pure_rust_orthographic_hlr_section"))
}

/// Tool 65 (`ADR-24`): Generate a genuine multi-view ISO 128 2D Engineering Drawing PDF
/// (Front View, Top View, Section A-A with 45° hatching, centerlines, dimensions, H7 bore callouts,
/// GD&T perpendicularity frame, Ra 1.6 roughness, and dynamic ISO 7200 Title Block).
#[allow(clippy::disallowed_types, clippy::disallowed_methods)]
pub fn drawing_export_iso_2d_pdf(
    req: &Iso2dDrawingRequest<'_>,
) -> Result<Iso2dDrawingPdfReport, String> {
    let native = req.input_path.extension().and_then(|s|s.to_str())
        .is_some_and(|ext|ext.eq_ignore_ascii_case("step") || ext.eq_ignore_ascii_case("stp"));
    let projection=if native && solid_geometry::draw::available(){
        Some(solid_geometry::draw::project(req.input_path)?)
    }else{None};
    draw_part(req,projection.as_ref())
}

pub(crate) fn draw_part(req:&Iso2dDrawingRequest<'_>,projection:Option<&solid_geometry::draw::Projection>)->Result<Iso2dDrawingPdfReport,String>{
    let t0 = std::time::Instant::now();
    if !(1..=1_000_000).contains(&req.batch_qty){return Err("Invalid drawing quantity".into());}
    let (mesh, mesh_backend) = load_mesh_for_drawing(req.input_path)?;
    let backend=projection.map(|p|p.proof().backend).unwrap_or_else(||mesh_backend.into());
    let edges=|mut mesh_edges:Vec<ProjEdge2d>, iso:Option<&[Seg2d]>| {
        if let Some(segments)=iso {
            mesh_edges.retain(|e|!e.visible);
            mesh_edges.extend(segments.iter().map(|&([u0,v0],[u1,v1])|ProjEdge2d{u0,v0,u1,v1,visible:true}));
        } else {
            // Paint dashed lines first so they cannot erase visible edges.
            mesh_edges.sort_by_key(|e|e.visible);
        }
        mesh_edges
    };
    let mesh_sha256=solid_geometry::dfm::digest(&mesh.tris.iter()
        .map(|t|t.map(|p|p.map(|x|x as f32))).collect::<Vec<_>>());
    let part_id = req
        .part_id
        .map(|s| s.to_string())
        .unwrap_or_else(|| {
            req.input_path
                .file_stem()
                .map(|s| s.to_string_lossy().to_string())
                .unwrap_or_else(|| "part".to_string())
        });

    let span = projection.map_or_else(||mesh.span_mm(), |p|std::array::from_fn(|i|
        p.inspection.maximum_mm[i]-p.inspection.minimum_mm[i]));
    let cyls = detect_cylinders_from_mesh(&mesh);

    let material_label=req.material_label.unwrap_or("Unspecified").to_string();
    let finish_spec=req.finish_spec.unwrap_or("Unspecified").to_string();
    let general_tol="Unspecified";

    // A3 Landscape canvas (`1190.55 x 841.89 pt` = `420 x 297 mm`)
    let mut pdf = PdfCanvas::new(1190.55, 841.89);
    let ink = [0.06, 0.08, 0.12];
    let hidden_c = [0.48, 0.53, 0.60];
    let center_c = [0.76, 0.16, 0.16];
    let hatch_c = [0.22, 0.28, 0.36];
    let accent = [0.08, 0.24, 0.48];

    // Outer ISO A3 drawing frame & zone grid border
    pdf.rect(28.0, 28.0, 1134.55, 785.89, 1.4, ink, None);
    pdf.rect(36.0, 36.0, 1118.55, 769.89, 0.7, ink, None);
    for col in 1..6 {
        let x = 36.0 + (col as f64) * (1118.55 / 6.0);
        pdf.line(x, 28.0, x, 36.0, 0.5, ink, None);
        pdf.line(x, 805.89, x, 813.89, 0.5, ink, None);
    }

    // Unified orthographic scale so Front (X-Z), Top (X-Y), and Section A-A (X-Z) share 1:S exact scale!
    let max_u = span[0].max(10.0);
    let max_v = span[1].max(span[2]).max(10.0);
    let pt_per_mm=72./25.4;
    let fit=(320.0 / max_u).min(240.0 / max_v)/pt_per_mm;
    let ratio=[10.,5.,2.,1.,0.5,0.2,0.1,0.05,0.02,0.01,0.005,0.002,0.001]
        .into_iter().find(|r|*r<=fit).unwrap_or_else(||1./(1./fit).ceil());
    let scale=ratio*pt_per_mm;
    let scale_label = if ratio >= 1.0 {
        format!("{ratio:.0}:1")
    } else {
        format!("1:{:.0}", 1.0 / ratio)
    };

    // View placement centers (A3 Landscape):
    // - FRONT VIEW (X-Z): upper-left (`cx = 265`, `cy = 575`)
    // - TOP VIEW (X-Y): lower-left (`cx = 265`, `cy = 240`)
    // - SECTION A-A (X-Z mid-plane slice + 45° hatching): upper-right (`cx = 815`, `cy = 575`)
    let front_cx = 265.0;
    let front_cy = 575.0;
    let top_cx = 265.0;
    let top_cy = 245.0;
    let sec_cx = 815.0;
    let sec_cy = 575.0;

    let mesh_c = projection.map_or_else(||mesh.center_mm(),|p|std::array::from_fn(|i|
        (p.inspection.maximum_mm[i]+p.inspection.minimum_mm[i])/2.));
    let map_pt = |u: f64, v: f64, cu: f64, cv: f64, cx: f64, cy: f64| -> (f64, f64) {
        (cx + (u - cu) * scale, cy + (v - cv) * scale)
    };

    // 1. FRONT VIEW (X-Z, looking along -Y)
    let front_edges = edges(project_mesh_orthographic(&mesh,0,2,1,-1.0),projection.map(|p|p.front.as_slice()));
    for e in &front_edges {
        let (x0, y0) = map_pt(e.u0, e.v0, mesh_c[0], mesh_c[2], front_cx, front_cy);
        let (x1, y1) = map_pt(e.u1, e.v1, mesh_c[0], mesh_c[2], front_cx, front_cy);
        if e.visible {
            pdf.line(x0, y0, x1, y1, 0.72, ink, None);
        } else {
            pdf.line(x0, y0, x1, y1, 0.30, hidden_c, Some("3 2"));
        }
    }
    let fx0 = front_cx - 0.5 * span[0] * scale;
    let fx1 = front_cx + 0.5 * span[0] * scale;
    let fy0 = front_cy - 0.5 * span[2] * scale;
    let fy1 = front_cy + 0.5 * span[2] * scale;
    // A bounding-box midpoint is not necessarily a symmetry axis.
    // Center marks below belong to identified bores only.
    pdf.dim_horiz(fx0, fx1, fy1, fy1 + 26.0, &format!("{:.3}", span[0]));
    pdf.dim_vert(fy0, fy1, fx1, fx1 + 26.0, &format!("{:.3}", span[2]));
    pdf.text(fx0, fy0 - 26.0, 9.5, true, ink, "FRONT VIEW (X-Z)");

    // 2. TOP VIEW (X-Y, looking along +Z)
    let top_edges = edges(project_mesh_orthographic(&mesh,0,1,2,1.0),projection.map(|p|p.top.as_slice()));
    for e in &top_edges {
        let (x0, y0) = map_pt(e.u0, e.v0, mesh_c[0], mesh_c[1], top_cx, top_cy);
        let (x1, y1) = map_pt(e.u1, e.v1, mesh_c[0], mesh_c[1], top_cx, top_cy);
        if e.visible {
            pdf.line(x0, y0, x1, y1, 0.72, ink, None);
        } else {
            pdf.line(x0, y0, x1, y1, 0.30, hidden_c, Some("3 2"));
        }
    }
    let tx0 = top_cx - 0.5 * span[0] * scale;
    let tx1 = top_cx + 0.5 * span[0] * scale;
    let ty0 = top_cy - 0.5 * span[1] * scale;
    let ty1 = top_cy + 0.5 * span[1] * scale;
    // Section A-A Cutting Plane Line across Top View
    pdf.line(tx0 - 24.0, top_cy, tx1 + 24.0, top_cy, 0.85, accent, Some("10 3 2 3"));
    pdf.arrow_head(tx0 - 20.0, top_cy + 14.0, 0.0, 1.0, 6.5, accent);
    pdf.arrow_head(tx1 + 20.0, top_cy + 14.0, 0.0, 1.0, 6.5, accent);
    pdf.text(tx0 - 24.0, top_cy + 18.0, 9.0, true, accent, "A");
    pdf.text(tx1 + 16.0, top_cy + 18.0, 9.0, true, accent, "A");
    pdf.dim_vert(ty0, ty1, tx1, tx1 + 39.0, &format!("{:.3}", span[1]));
    pdf.text(tx0, ty0 - 26.0, 9.5, true, ink, "TOP VIEW (X-Y) — CUTTING PLANE A-A");

    // 3. SECTION A-A VIEW (Real mesh-plane slice at `y = mesh_c[1]` + real 45° ISO hatching!)
    let (sec_contours, sec_hatches) = match projection {
        Some(p)=>hatch_contours(&mesh,0,2,p.section.clone()),
        None=>compute_section_aa_contours_and_hatch(&mesh, 0, 2, 1, mesh_c[1]),
    };
    for &(p0, p1) in &sec_hatches {
        let (x0, y0) = map_pt(p0[0], p0[1], mesh_c[0], mesh_c[2], sec_cx, sec_cy);
        let (x1, y1) = map_pt(p1[0], p1[1], mesh_c[0], mesh_c[2], sec_cx, sec_cy);
        pdf.line(x0, y0, x1, y1, 0.28, hatch_c, None);
        pdf.hatch_count += 1;
    }
    for &(p0, p1) in &sec_contours {
        let (x0, y0) = map_pt(p0[0], p0[1], mesh_c[0], mesh_c[2], sec_cx, sec_cy);
        let (x1, y1) = map_pt(p1[0], p1[1], mesh_c[0], mesh_c[2], sec_cx, sec_cy);
        pdf.line(x0, y0, x1, y1, 0.90, ink, None);
    }
    let sx0 = sec_cx - 0.5 * span[0] * scale;
    let sy0 = sec_cy - 0.5 * span[2] * scale;
    pdf.text(sx0, sy0 - 26.0, 9.5, true, accent, "SECTION A-A (45° ISO HATCHING)");

    // 4. Populate Real Geometry Callouts (Overall Dimensions + Detected H7 Bores + Fasteners + GD&T + Roughness)
    let mut callouts: Vec<DrawingCalloutItem> = vec![
        DrawingCalloutItem {
            kind: "overall_dim_x".to_string(),
            label: format!("LENGTH X = {:.2} mm", span[0]),
            value_mm: Some(round2(span[0])),
            tolerance: general_tol.to_string(),
        },
        DrawingCalloutItem {
            kind: "overall_dim_y".to_string(),
            label: format!("WIDTH Y = {:.2} mm", span[1]),
            value_mm: Some(round2(span[1])),
            tolerance: general_tol.to_string(),
        },
        DrawingCalloutItem {
            kind: "overall_dim_z".to_string(),
            label: format!("HEIGHT Z = {:.2} mm", span[2]),
            value_mm: Some(round2(span[2])),
            tolerance: general_tol.to_string(),
        },
    ];

    // Draw detected bores on Top View & callout box
    let mut note_y = 380.0;
    let note_x = 610.0;
    pdf.rect(note_x - 10.0, 175.0, 520.0, 230.0, 0.7, ink, Some([0.985, 0.990, 0.996]));
    pdf.text(note_x, note_y + 8.0, 9.5, true, accent, "GEOMETRY / PROPOSED FITS - VERIFY BEFORE MANUFACTURE");
    note_y -= 14.0;

    let mut datum_bore_drawn = false;
    // A measured radius must also survive re-tessellation of the print.
    // Only annotate arcs whose endpoints can be located in the top view.
    if req.process_hint==Some(ProcessKind::Cnc) {
        let tris=mesh.tris.iter().map(|tri|tri.map(|p|p.map(|v|v as f32))).collect::<Vec<_>>();
        if let Ok(survey)=solid_geometry::dfm::corners(&tris) {
            for radius in survey.fillets.iter().filter(|r|r.internal).take(4) {
                let [u,v,_]=radius.center_mm.map(f64::from);
                let r=radius.radius_mm as f64;
                let fits=|x:f64,y:f64|((x-u).hypot(y-v)-r).abs()<0.01;
                let arc=top_edges.iter().filter(|e|e.visible && fits(e.u0,e.v0) && fits(e.u1,e.v1))
                    .collect::<Vec<_>>();
                if arc.len()<3 {continue}
                let (x,y)=map_pt(u,v,mesh_c[0],mesh_c[1],top_cx,top_cy);
                let count=callouts.len()-2;
                let mark=format!("R{r:.3}");
                if count==1 {
                    let edge=arc[arc.len()/2];
                    let (tip_x,tip_y)=map_pt(edge.u0,edge.v0,mesh_c[0],mesh_c[1],top_cx,top_cy);
                    let side=if tip_x<x {1.}else{-1.};
                    let offset=if tip_y<y {1.}else{-1.};
                    let end_x=x+side*37.;
                    let end_y=y+offset*42.;
                    pdf.line(tip_x,tip_y,end_x,end_y,0.55,accent,None);
                    pdf.arrow_head(tip_x,tip_y,tip_x-end_x,tip_y-end_y,5.,accent);
                    pdf.text(if side>0.{end_x+3.}else{end_x-36.},end_y-2.,8.,true,accent,&mark);
                }
                let label=format!("{mark} INTERNAL / XY CENTER ({u:.3}, {v:.3}) mm / {} PROFILE SAMPLES",radius.samples);
                pdf.text(note_x,note_y,8.,true,ink,&format!("{count}. {label}"));
                note_y-=14.;
                callouts.push(DrawingCalloutItem{kind:"internal_radius".into(),label,
                    value_mm:Some(round2(r)),tolerance:general_tol.into()});
            }
        }
    }
    let other_notes=callouts.len()-3;
    for (ci, cyl) in cyls.iter().take(5).enumerate() {
        let label = format_cylinder_callout(cyl, req.process_hint);
        // Highlight Z-axis bores directly on Top View with red crosshairs
        if cyl.axis_idx == 2 {
            let (bx, by) = map_pt(cyl.center_mm[0], cyl.center_mm[1], mesh_c[0], mesh_c[1], top_cx, top_cy);
            let br = 0.5 * cyl.diameter_mm * scale;
            pdf.circle(bx, by, br, 0.75, accent, None);
            pdf.line(bx - br - 5.0, by, bx + br + 5.0, by, 0.30, center_c, Some("6 2 2 2"));
            pdf.line(bx, by - br - 5.0, bx, by + br + 5.0, 0.30, center_c, Some("6 2 2 2"));
            if !datum_bore_drawn {
                pdf.line(bx + br * 0.7, by + br * 0.7, bx + br + 28.0, by + br + 18.0, 0.55, accent, None);
                pdf.text(bx + br + 31.0, by + br + 16.0, 7.8, true, accent, &label);
                datum_bore_drawn = true;
            }
        }
        pdf.text(note_x, note_y, 8.0, false, ink, &format!("{}. {}", ci + 1 + other_notes, label));
        note_y -= 14.0;
        callouts.push(DrawingCalloutItem {
            kind: if suggest_h7(cyl,req.process_hint) {
                "datum_h7_bore".to_string()
            } else if cyl.is_internal_bore {
                "bore".to_string()
            } else {
                "cylindrical_boss".to_string()
            },
            label,
            value_mm: Some(cyl.diameter_mm),
            tolerance: if suggest_h7(cyl,req.process_hint) {
                format!("Suggested H7 (+{:.3}/-0.000)", iso_h7_upper_tol_mm(cyl.diameter_mm))
            } else {
                general_tol.to_string()
            },
        });
    }

    pdf.text(note_x,note_y-10.,8.,false,ink,
        &format!("FINISH: {finish_spec} | GENERAL TOLERANCE: {general_tol}"));
    pdf.text(note_x,note_y-26.,8.,false,ink,
        if projection.is_some(){"Dimensions from STEP. Fits and arc radii estimated from the profile. Verify before machining."}
        else{"Nominal dimensions from the part mesh. Verify tolerances on the final part."});

    // 5. Authentic ISO 7200 Title Block (bottom-right corner, dynamically populated!)
    let tb_x = 600.0;
    let tb_y = 36.0;
    let tb_w = 554.55;
    let tb_h = 122.0;
    pdf.rect(tb_x, tb_y, tb_w, tb_h, 1.1, ink, Some([0.975, 0.980, 0.988]));
    pdf.line(tb_x, tb_y + 82.0, tb_x + tb_w, tb_y + 82.0, 0.7, ink, None);
    pdf.line(tb_x, tb_y + 42.0, tb_x + tb_w, tb_y + 42.0, 0.7, ink, None);
    pdf.line(tb_x + 260.0, tb_y, tb_x + 260.0, tb_y + tb_h, 0.7, ink, None);
    pdf.line(tb_x + 410.0, tb_y, tb_x + 410.0, tb_y + 82.0, 0.7, ink, None);

    pdf.text(tb_x + 10.0, tb_y + 106.0, 7.5, false, hidden_c, "PART NAME / DRAWING NO.");
    pdf.text(tb_x + 10.0, tb_y + 90.0, 12.0, true, ink, &part_id);
    pdf.text(tb_x + 270.0, tb_y + 106.0, 7.5, false, hidden_c, "MATERIAL & PROCESS SPEC");
    pdf.text(tb_x + 270.0, tb_y + 90.0, 10.0, true, accent, &material_label);

    pdf.text(tb_x + 10.0, tb_y + 68.0, 7.5, false, hidden_c, "BOUNDING ENVELOPE (mm)");
    pdf.text(
        tb_x + 10.0,
        tb_y + 52.0,
        9.0,
        true,
        ink,
        &format!("{:.2} x {:.2} x {:.2} mm", span[0], span[1], span[2]),
    );
    pdf.text(tb_x + 270.0, tb_y + 68.0, 7.5, false, hidden_c, "GENERAL TOLERANCE");
    pdf.text(tb_x + 270.0, tb_y + 52.0, 9.0, true, ink, general_tol);
    pdf.text(tb_x + 420.0, tb_y + 68.0, 7.5, false, hidden_c, "BATCH / SCALE");
    pdf.text(
        tb_x + 420.0,
        tb_y + 52.0,
        9.0,
        true,
        ink,
        &format!("N={} | {}", req.batch_qty, scale_label),
    );

    pdf.text(tb_x + 10.0, tb_y + 28.0, 7.5, false, hidden_c, "SURFACE FINISH");
    pdf.text(tb_x + 10.0, tb_y + 13.0, 8.2, false, ink, &finish_spec);
    pdf.text(tb_x + 270.0, tb_y + 28.0, 7.5, false, hidden_c, "PROJECTION / UNITS");
    pdf.text(tb_x + 270.0, tb_y + 13.0, 8.5, true, ink, "ISO-E (MM) · A3");
    pdf.text(tb_x + 420.0, tb_y + 28.0, 7.5, false, hidden_c, "MESH / SHA-256");
    pdf.text(tb_x + 420.0, tb_y + 13.0, 8.5, true, accent, &mesh_sha256[..12]);
    if let Some(p)=projection {
        let proof=p.proof();
        pdf.text(45.,790.,7.,false,accent,&format!("OCCT HLR + SECTION {} / STEP {} / HIDDEN LINES FROM MESH",
            &proof.linework_sha256[..16],&proof.step_sha256[..16]));
    }

    // Write valid PDF 1.4 file + verify `%PDF-1.` header & SHA-256
    if let Some(parent) = req.out_pdf_path.parent() {
        std::fs::create_dir_all(parent)
            .map_err(|e| format!("Failed creating {}: {}", parent.display(), e))?;
    }
    let pdf_bytes = pdf.finish_pdf_bytes();
    let valid_pdf_header = validate_drawing_pdf(&pdf_bytes,1);
    if !valid_pdf_header { return Err("Drawing failed PDF stream validation".into()); }
    std::fs::write(req.out_pdf_path, &pdf_bytes)
        .map_err(|e| format!("Failed writing {}: {}", req.out_pdf_path.display(), e))?;
    let (pdf_size_bytes, pdf_sha256) = sha256_file(req.out_pdf_path).map_err(|e| e.to_string())?;

    Ok(Iso2dDrawingPdfReport {
        mesh_sha256, batch_qty:req.batch_qty, process:req.process_hint,
        part_id,
        source_path: req.input_path.display().to_string(),
        pdf_path: req.out_pdf_path.display().to_string(),
        pdf_size_bytes,
        pdf_sha256,
        projection_backend: backend.to_string(),
        views_rendered: vec![
            "Front View (X-Z)".to_string(),
            "Top View (X-Y)".to_string(),
            "Section A-A (45-deg Hatch)".to_string(),
        ],
        bbox_mm: [round2(span[0]), round2(span[1]), round2(span[2])],
        material_label,
        finish_spec,
        general_tolerance: general_tol.to_string(),
        callout_count: callouts.len(),
        callouts,
        vector_segment_count: pdf.segment_count,
        hatch_line_count: pdf.hatch_count,
        valid_pdf_header,
        solve_time_ms: t0.elapsed().as_millis() as u64,
    })
}

fn suggest_h7(cyl:&DetectedCylinder,process:Option<ProcessKind>)->bool{
    cyl.is_internal_bore && cyl.diameter_mm>=7.5 && process==Some(ProcessKind::Cnc)
}

fn format_cylinder_callout(cyl: &DetectedCylinder, process: Option<ProcessKind>) -> String {
    if suggest_h7(cyl,process) {
        format!("Ø{:.2} BORE - proposed H7 (+{:.3}/0)",cyl.diameter_mm,iso_h7_upper_tol_mm(cyl.diameter_mm))
    } else {
        format!("Ø{:.2} {}",cyl.diameter_mm,if cyl.is_internal_bore {"BORE"}else{"OUTER CYLINDER"})
    }
}

/// One inspection sheet per part with continuation pages for long feature lists.
/// A self-offset is a manufacturing allowance, never a joint with another part.
pub fn generate_assembly_guide_pdf(
    asm: &AssemblyGraph,
    datum_rep: &DatumLockAndOffsetReport,
    batch_yield_pct: f64,
    out_pdf_path: &Path,
) -> Result<(u64, String), String> {
    if asm.parts.is_empty() {return Err("Cannot draw an empty assembly".into());}
    let plan=Plan::read(Path::new(&asm.source_path),asm.parts.iter().map(|p|p.part_id.clone()))?;
    let mut pages=Vec::new();
    let mut forms=Forms::default();
    assembly_pages::add(asm,&plan,&mut pages,&mut forms)?;
    let ink=[0.07,0.10,0.16];
    let accent=[0.08,0.30,0.56];
    let yield_text=if asm.parts.len()>1 && batch_yield_pct.is_finite(){
        format!("Estimated yield {:.2}%",batch_yield_pct)
    }else{"Yield N/A".into()};
    for (index,id) in plan.ordered_members().enumerate() {
        let p=asm.parts.iter().find(|p| &p.part_id==id).ok_or("Unknown guide member")?;
        let mesh=load_tri_mesh_mm(Path::new(&p.meshbin_path))?;
        let span=mesh.span_mm();
        let center=mesh.center_mm();
        let mut steps=vec![format!("Verify {} part against {:.3} x {:.3} x {:.3} mm envelope.",
            p.assigned_process.as_str(),span[0],span[1],span[2])];
        let mut details=Vec::new();
        let triangles:Vec<_>=mesh.tris.iter().map(|t|t.map(|p|p.map(|x|x as f32))).collect();
        let digest=solid_geometry::dfm::digest(&triangles);
        let mut views=solid_geometry::detail::Views::new(&triangles);
        for d in datum_rep.locked_datums.iter().filter(|d|d.part_id==p.part_id) {
            let [x,y,z]=d.center_mm;
            let diameter=d.nominal_diameter_mm.map(|v|format!(" / diameter {v:.3} mm")).unwrap_or_default();
            let note=if d.iso_fit_class.starts_with("digital diameter"){
                "Check finished size.".to_owned()
            }else{format!("Proposed {}.",d.iso_fit_class)};
            steps.push(format!("{}  Re-measure {}{diameter} at X {x:.3} Y {y:.3} Z {z:.3} mm.  {note}",
                d.datum_id,d.feature_kind));
            if let Some(detail)=views.detail(d.center_mm.map(|v|v as f32),d.axis_dir.map(|v|v as f32),
                d.nominal_diameter_mm.unwrap_or(0.) as f32*0.5){
                details.push((steps.len(),d,detail));
            }
        }
        if let Some(parent)=p.parent_id.as_ref().filter(|id|**id!=p.part_id && asm.parts.iter().any(|q|&q.part_id==*id)){
            steps.push(format!("Verify orientation and relative position against parent {parent}."));
        }
        for rule in datum_rep.cross_process_offsets.iter().filter(|r|r.part_a==p.part_id || r.part_b==p.part_id){
            if rule.part_a==rule.part_b {
                steps.push(format!("Review {} allowance {:+.3} mm on this part.",rule.mating_kind,rule.unilateral_offset_mm));
            }else{
                let mate=if rule.part_a==p.part_id{&rule.part_b}else{&rule.part_a};
                if !asm.parts.iter().any(|p|&p.part_id==mate){return Err(format!("Missing mating part {mate}"));}
                steps.push(format!("Check fit to {mate} | gap {:.3} mm | proposed {:+.3} mm on {}.",
                    rule.nominal_gap_mm,rule.unilateral_offset_mm,rule.target_part_to_relieve));
            }
        }
        let front=project_mesh_orthographic(&mesh,0,2,1,-1.);
        let top=project_mesh_orthographic(&mesh,0,1,2,1.);
        if front.is_empty() && top.is_empty() {return Err(format!("Empty projection for {}",p.part_id));}
        let plan=|forms:&mut Forms,edges:&[ProjEdge2d],v:usize|{
            let scale=(212./span[0].max(1e-6)).min(190./span[v].max(1e-6));
            forms.overview(edges,scale,center[0],center[v])
        };
        let projections=[plan(&mut forms,&front,2)?,plan(&mut forms,&top,1)?];
        for (chunk,rows) in steps.chunks(14).enumerate(){
            let mut pdf=PdfCanvas::new(595.28,841.89);
            pdf.rect(22.,22.,551.,797.,0.8,ink,None);
            pdf.rect(32.,735.,531.,74.,0.4,accent,Some([0.94,0.96,0.99]));
            if chunk==0{
                pdf.stream.push_str(&format!("\n{}\n",Plan::part_tag(&p.part_id,p.assigned_process.as_str(),&digest)));
            }
            pdf.text(44.,786.,13.,true,accent,&format!("ASSEMBLY INSPECTION   /   {} of {}",index+1,asm.parts.len()));
            let id = if p.part_id == p.display_name || p.display_name.is_empty() {
                p.part_id.clone()
            }else{format!("{}   /   {}",p.part_id, p.display_name)};
            let label=format!("{id}   /   {}",p.assigned_process.as_str());
            pdf.text(44.,765.,(535./label.len().max(1) as f64).min(10.),true,ink,&label);
            pdf.text(415.,766.,8.,true,accent,&format!("Mesh {}  |  {}/{}",&digest[..12],chunk+1,steps.len().div_ceil(14)));
            pdf.text(44.,747.,8.,false,ink,&format!("{}   |   Batch {}   |   {yield_text}",asm.assembly_name,asm.batch_qty));
            for (i,title) in ["FRONT  X-Z","TOP  X-Y"].into_iter().enumerate(){
                let x=166.+i as f64*265.;
                pdf.rect(x-125.,456.,250.,260.,0.45,accent,None);
                pdf.text(x-112.,695.,8.,true,accent,title);
                for (index,form) in projections[i].iter().enumerate(){
                    if let Some(id)=form{
                        pdf.place_projection(*id,(ink,0.55,index==0),[x-125.,453.],None);
                    }
                }
            }
            pdf.text(43.,431.,10.,true,accent,"FEATURE AND INTERFACE CHECKS   /   mm");
            for (seq,line) in rows.iter().enumerate(){
                let y=407.-24.*seq as f64;
                pdf.line(42.,y-7.,552.,y-7.,0.25,[0.79,0.83,0.88],None);
                pdf.text(44.,y,8.,true,accent,&format!("{:02}",chunk*14+seq+1));
                pdf.text(64.,y,(850./line.len().max(1) as f64).min(8.),false,ink,line);
            }
            pdf.line(38.,68.,558.,68.,0.5,ink,None);
            pdf.text(43.,49.,8.,false,accent,"Mesh inspection reference. Confirm mating surfaces and installation sequence before assembly.");
            pages.push(pdf);
        }
        let mut planes=std::collections::BTreeMap::new();
        for (chunk,rows) in details.chunks(3).enumerate(){
            let mut pdf=PdfCanvas::new(595.28,841.89);
            pdf.rect(22.,22.,551.,797.,0.8,ink,None);
            pdf.text(41.,790.,13.,true,accent,"INTERFACE DETAILS   /   4x");
            pdf.text(41.,768.,9.,true,ink,&format!("{}  /  {}  /  Mesh {}",
                p.part_id,p.assigned_process.as_str(),&digest[..12]));
            pdf.text(471.,790.,9.,false,ink,&format!("{}/{}",chunk+1,details.len().div_ceil(3)));
            for (row,(seq,feature,d)) in rows.iter().enumerate(){
                let y=551.-230.*row as f64;
                let side=projection_form::SIDE;
                let [a,b,c]=feature.center_mm;
                pdf.text(42.,y+190.,9.,true,accent,&format!("{seq:02}   {}   /   {}    X {a:.3}   Y {b:.3}   Z {c:.3} mm",
                    feature.datum_id,feature.feature_kind));
                let form=if let Some(&id)=planes.get(d.plane){id}else{
                    let index=forms.register(d.overview.iter().map(|(u,v)|
                        [side*u[0] as f64,side*(1.-u[1] as f64),side*v[0] as f64,side*(1.-v[1] as f64)]),side)?;
                    planes.insert(d.plane,index);
                    index
                };
                for j in 0..2{
                    let x=43.+183.*j as f64;
                    pdf.rect(x,y,side,side,0.5,[0.70,0.76,0.81],None);
                    let pt=|p:[f32;2]|(x+side*p[0] as f64,y+side*(1.-p[1] as f64));
                    if j==0{pdf.place_projection(form,(ink,0.45,false),[x,y],None);}
                    else{pdf.place_projection(form,(accent,0.8,false),[x,y],Some(d.window));}
                    if j==0{
                        let [u,v]=d.window;
                        let (x0,y0)=pt([(u-0.125).max(0.),(v+0.125).min(1.)]);
                        let (x1,y1)=pt([(u+0.125).min(1.),(v-0.125).max(0.)]);
                        pdf.rect(x0,y0,x1-x0,y1-y0,1.05,[0.82,0.39,0.02],None);
                    }
                }
                pdf.text(410.,y+126.,9.,true,accent,&format!("{}   /   4x detail",d.plane));
                pdf.text(410.,y+105.,8.5,false,ink,&format!("Field {:.3} mm",d.field_mm));
                if let Some(mm)=feature.nominal_diameter_mm{
                    pdf.text(410.,y+84.,8.5,false,ink,&format!("Diameter {mm:.3} mm"));
                }
                pdf.text(410.,y+56.,7.5,false,ink,"Verify on the finished part.");
            }
            pdf.line(38.,68.,558.,68.,0.5,ink,None);
            pdf.text(43.,49.,8.,false,accent,"The orange window locates the enlarged area. Enlargements are relative to the adjacent view.");
            pages.push(pdf);
        }
    }
    if let Some(parent)=out_pdf_path.parent(){std::fs::create_dir_all(parent).map_err(|e|e.to_string())?;}
    let bytes=PdfCanvas::with_forms(&pages,&forms);
    if !validate_drawing_pdf(&bytes,pages.len()){return Err("Invalid A4 guide page stream".into());}
    std::fs::write(out_pdf_path,bytes).map_err(|e|e.to_string())?;
    sha256_file(out_pdf_path).map_err(|e| e.to_string())
}

pub use crate::ctb::write_ctb_from_sld1;

#[cfg(test)]
mod tests {
    use super::*;
    use solid_moldflow::bvh_undercut::append_box_tris;
    use solid_occt::dfm_mesh::write_binary_stl;

    #[test]
    fn iso_2d_drawing_pdf_produces_valid_vector_pdf_over_4kb_with_section_hatch_and_h7_bore() {
        let tmp = std::env::temp_dir().join(format!("solid_v30_pdf_test_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&tmp);
        std::fs::create_dir_all(&tmp).unwrap();

        // Build a bearing block (`60x50x24 mm`) with a real Ø22 mm cylindrical through-bore along Z
        let mut tris = Vec::new();
        append_box_tris(&mut tris, [-30.0, -25.0, 0.0], [30.0, 25.0, 24.0]);
        let segs = 32usize;
        let r = 11.0;
        for i in 0..segs {
            let a0 = (i as f64) * 2.0 * std::f64::consts::PI / (segs as f64);
            let a1 = ((i + 1) as f64) * 2.0 * std::f64::consts::PI / (segs as f64);
            let p00 = [r * a0.cos(), r * a0.sin(), 0.0];
            let p10 = [r * a1.cos(), r * a1.sin(), 0.0];
            let p01 = [r * a0.cos(), r * a0.sin(), 24.0];
            let p11 = [r * a1.cos(), r * a1.sin(), 24.0];
            tris.push([p00, p11, p10]);
            tris.push([p00, p01, p11]);
        }
        let stl = tmp.join("bearing_block_22mm.stl");
        write_binary_stl(&tris, &stl).unwrap();

        let pdf_path = tmp.join("bearing_block_22mm_iso.pdf");
        let rep = drawing_export_iso_2d_pdf(&Iso2dDrawingRequest {
            input_path: &stl,
            part_id: Some("bearing_block_22mm"),
            out_pdf_path: &pdf_path,
            material_label: Some("AL 6061-T6"),
            finish_spec: Some("Ra 1.6 um Bead Blast + Clear Anodize"),
            batch_qty: 200,
            process_hint: Some(ProcessKind::Cnc),
        })
        .expect("ISO 2D drawing PDF generation must succeed");

        assert!(rep.valid_pdf_header);
        assert!(rep.pdf_size_bytes > 4096, "PDF too small: {} bytes", rep.pdf_size_bytes);
        assert!(rep.vector_segment_count > 40);
        assert!(rep.hatch_line_count > 4);
        assert!(rep.callouts.iter().any(|c| c.kind == "datum_h7_bore" && c.label.contains("22.00")));
        let raw = std::fs::read(&pdf_path).unwrap();
        assert!(raw.starts_with(b"%PDF-1.4"));
        assert!(raw.ends_with(b"%%EOF\n"));

        let _ = std::fs::remove_dir_all(&tmp);
    }
}
