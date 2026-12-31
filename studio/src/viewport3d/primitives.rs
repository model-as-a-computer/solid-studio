//! Geometry for the fixtures, bed, print head and path tubes.
use super::*;

pub(super) fn push_box_tagged(v: &mut Vec<f32>, idx: &mut Vec<u32>, lo: [f32; 3], hi: [f32; 3], tag: f32) {
    let [x0, y0, z0] = lo;
    let [x1, y1, z1] = hi;
    let mut face = |pts: [[f32; 3]; 4], n: [f32; 3]| {
        let b = (v.len() / 8) as u32;
        for p in pts {
            v.extend_from_slice(&[p[0], p[1], p[2], tag, n[0], n[1], n[2], 0.0]);
        }
        idx.extend_from_slice(&[b, b + 1, b + 2, b, b + 2, b + 3]);
    };
    face([[x0, y1, z0], [x0, y1, z1], [x1, y1, z1], [x1, y1, z0]], [0.0, 1.0, 0.0]);
    face([[x0, y0, z0], [x1, y0, z0], [x1, y0, z1], [x0, y0, z1]], [0.0, -1.0, 0.0]);
    face([[x0, y0, z1], [x1, y0, z1], [x1, y1, z1], [x0, y1, z1]], [0.0, 0.0, 1.0]);
    face([[x1, y0, z0], [x0, y0, z0], [x0, y1, z0], [x1, y1, z0]], [0.0, 0.0, -1.0]);
    face([[x0, y0, z0], [x0, y0, z1], [x0, y1, z1], [x0, y1, z0]], [-1.0, 0.0, 0.0]);
    face([[x1, y0, z1], [x1, y0, z0], [x1, y1, z0], [x1, y1, z1]], [1.0, 0.0, 0.0]);
}

pub(super) fn build_box_mesh(lo: [f32; 3], hi: [f32; 3], tag: f32) -> (Vec<f32>, Vec<u32>) {
    let mut v = Vec::new();
    let mut i = Vec::new();
    push_box_tagged(&mut v, &mut i, lo, hi, tag);
    (v, i)
}

#[allow(clippy::too_many_arguments)]
pub(super) fn push_cylinder_y(
    v: &mut Vec<f32>,
    idx: &mut Vec<u32>,
    cx: f32,
    cz: f32,
    y0: f32,
    y1: f32,
    r0: f32,
    r1: f32,
    sides: usize,
    tag: f32,
) {
    let base = (v.len() / 8) as u32;
    for k in 0..sides {
        let ang = k as f32 * std::f32::consts::TAU / sides as f32;
        let (s, c) = ang.sin_cos();
        let ny = (r1 - r0) / (y1 - y0).max(0.001);
        let nlen = (1.0 + ny * ny).sqrt();
        let n = [c / nlen, -ny / nlen, s / nlen];
        v.extend_from_slice(&[cx + c * r0, y0, cz + s * r0, tag, n[0], n[1], n[2], 0.0]);
        v.extend_from_slice(&[cx + c * r1, y1, cz + s * r1, tag, n[0], n[1], n[2], 0.0]);
    }
    for k in 0..sides as u32 {
        let kn = (k + 1) % sides as u32;
        let a = base + k * 2;
        let b = base + k * 2 + 1;
        let c = base + kn * 2;
        let d = base + kn * 2 + 1;
        idx.extend_from_slice(&[a, c, d, a, d, b]);
    }
    // Top cap
    let tc = (v.len() / 8) as u32;
    v.extend_from_slice(&[cx, y1, cz, tag, 0.0, 1.0, 0.0, 0.0]);
    for k in 0..sides {
        let ang = k as f32 * std::f32::consts::TAU / sides as f32;
        let (s, c) = ang.sin_cos();
        v.extend_from_slice(&[cx + c * r1, y1, cz + s * r1, tag, 0.0, 1.0, 0.0, 0.0]);
    }
    for k in 0..sides as u32 {
        let kn = (k + 1) % sides as u32;
        idx.extend_from_slice(&[tc, tc + 1 + kn, tc + 1 + k]);
    }
}

#[allow(clippy::too_many_arguments)]
pub(super) fn push_cylinder_x(
    v: &mut Vec<f32>,
    idx: &mut Vec<u32>,
    x0: f32,
    x1: f32,
    cy: f32,
    cz: f32,
    r: f32,
    sides: usize,
    tag: f32,
) {
    let base = (v.len() / 8) as u32;
    for k in 0..sides {
        let ang = k as f32 * std::f32::consts::TAU / sides as f32;
        let (s, c) = ang.sin_cos();
        v.extend_from_slice(&[x0, cy + c * r, cz + s * r, tag, 0.0, c, s, 0.0]);
        v.extend_from_slice(&[x1, cy + c * r, cz + s * r, tag, 0.0, c, s, 0.0]);
    }
    for k in 0..sides as u32 {
        let kn = (k + 1) % sides as u32;
        let a = base + k * 2;
        let b = base + k * 2 + 1;
        let c = base + kn * 2;
        let d = base + kn * 2 + 1;
        idx.extend_from_slice(&[a, c, d, a, d, b]);
    }
}

pub(super) fn build_frustum_mesh(sides: usize, y0: f32, r0: f32, y1: f32, r1: f32, tag: f32) -> (Vec<f32>, Vec<u32>) {
    let mut v = Vec::new();
    let mut i = Vec::new();
    push_cylinder_y(&mut v, &mut i, 0.0, 0.0, y0, y1, r0, r1, sides, tag);
    (v, i)
}

pub(super) fn build_guide_pillars_mesh(gx: f32, gz: f32, y0: f32, y1: f32) -> (Vec<f32>, Vec<u32>) {
    let mut v = Vec::new();
    let mut i = Vec::new();
    for (sx, sz) in [(-gx, -gz), (gx, -gz), (-gx, gz), (gx, gz)] {
        push_cylinder_y(&mut v, &mut i, sx, sz, y0, y1, 0.042, 0.042, 14, 2.0);
    }
    (v, i)
}

pub(super) fn build_ejector_pins_mesh(ex: f32, ez: f32, y0: f32, y1: f32) -> (Vec<f32>, Vec<u32>) {
    let mut v = Vec::new();
    let mut i = Vec::new();
    for &sx in &[-ex, 0.0, ex] {
        for &sz in &[-ez, ez] {
            push_cylinder_y(&mut v, &mut i, sx, sz, y0, y1, 0.032, 0.032, 10, 2.0);
        }
    }
    for &sx in &[-ex * 0.5, ex * 0.5] {
        push_cylinder_y(&mut v, &mut i, sx, 0.0, y0, y1, 0.032, 0.032, 10, 2.0);
    }
    (v, i)
}

pub(super) fn build_cnc_base_yoke_mesh(cradle_half_x: f32, r_platter: f32) -> (Vec<f32>, Vec<u32>) {
    let mut v = Vec::new();
    let mut i = Vec::new();
    let base_w = cradle_half_x + 0.42;
    let base_d = r_platter + 0.55;
    // Heavy cast-iron machine base
    push_box_tagged(&mut v, &mut i, [-base_w, -1.24, -base_d], [base_w, -0.94, base_d], 1.0);
    // Left & Right A-axis trunnion yoke pillars
    let pw = 0.28f32;
    push_box_tagged(&mut v, &mut i, [-cradle_half_x - pw, -0.94, -0.34], [-cradle_half_x, 0.28, 0.34], 1.0);
    push_box_tagged(&mut v, &mut i, [cradle_half_x, -0.94, -0.34], [cradle_half_x + pw, 0.28, 0.34], 1.0);
    // Gleaming Cobalt A-Axis Rotary Rings on both trunnion bearings
    push_cylinder_x(&mut v, &mut i, -cradle_half_x - 0.06, -cradle_half_x + 0.08, 0.0, 0.0, 0.34, 24, 3.0);
    push_cylinder_x(&mut v, &mut i, cradle_half_x - 0.08, cradle_half_x + 0.06, 0.0, 0.0, 0.34, 24, 3.0);
    (v, i)
}

pub(super) fn build_cnc_cradle_mesh(cradle_half_x: f32, r_platter: f32) -> (Vec<f32>, Vec<u32>) {
    let mut v = Vec::new();
    let mut i = Vec::new();
    let inner_x = cradle_half_x - 0.08;
    // Cradle bottom bridge beam + side swing arms (pivots at local y = 0!)
    push_box_tagged(&mut v, &mut i, [-inner_x, -0.32, -r_platter * 0.58], [inner_x, -0.10, r_platter * 0.58], 2.0);
    push_box_tagged(&mut v, &mut i, [-inner_x, -0.10, -0.22], [-inner_x + 0.16, 0.18, 0.22], 2.0);
    push_box_tagged(&mut v, &mut i, [inner_x - 0.16, -0.10, -0.22], [inner_x, 0.18, 0.22], 2.0);
    (v, i)
}

pub(super) fn build_cnc_platter_vise_mesh(r_platter: f32, vise_hx: f32) -> (Vec<f32>, Vec<u32>) {
    let mut v = Vec::new();
    let mut i = Vec::new();
    // Circular C-Axis rotary platter + glowing violet C-Axis rotary collar ring
    push_cylinder_y(&mut v, &mut i, 0.0, 0.0, -0.10, 0.04, r_platter * 0.94, r_platter * 0.94, 32, 2.0);
    push_cylinder_y(&mut v, &mut i, 0.0, 0.0, -0.14, -0.06, r_platter * 1.00, r_platter * 1.00, 32, 4.0);
    // 5-Axis high-rise self-centering vise body + clamping jaws
    let vx = vise_hx.max(0.36);
    push_box_tagged(&mut v, &mut i, [-vx, 0.04, -0.34], [vx, 0.22, 0.34], 1.0);
    push_box_tagged(&mut v, &mut i, [-vx - 0.08, 0.18, -0.24], [-vx + 0.06, 0.34, 0.24], 2.0);
    push_box_tagged(&mut v, &mut i, [vx - 0.06, 0.18, -0.24], [vx + 0.08, 0.34, 0.24], 2.0);
    (v, i)
}

pub(super) fn build_cnc_toolpath_mesh(q:&solid_geometry::mill_access::Survey,origin:[f32;3],scale:f32)
    ->(Vec<f32>,Vec<u32>){
    let mut v=Vec::new();let mut indices=Vec::new();
    let local=|p:[f32;3]|[(p[0]-origin[0])*scale,(p[2]-origin[2])*scale,-(p[1]-origin[1])*scale];
    // Leave gaps between separate sampling strokes. Joining these points
    // would imply that an untested traverse across the stock was valid.
    for s in &q.preview {
        let tag=if s.obstruction.is_some(){6.}else{5.};
        let tip=local(s.surface_mm);
        let center=local(s.ball_center_mm);
        let axis=[s.approach[0],s.approach[2],-s.approach[1]];
        let out=std::array::from_fn(|i|center[i]+axis[i]*(scale*3.).min(0.12));
        push_oval_bead_tube(&mut v,&mut indices,tip,center,0.006,0.006,tag,0.);
        push_oval_bead_tube(&mut v,&mut indices,center,out,0.008,0.008,tag,0.);
    }
    (v,indices)
}

/// Phase 4 real generated CNC roughing/finishing/drilling CAM toolpath tubes in local viewport coordinates.
pub(super) fn build_cnc_cam_segments_mesh(
    segs: &[solid_geometry::cnc_cam::CncToolpathSegment],
    origin: [f32; 3],
    scale: f32,
) -> (Vec<f32>, Vec<u32>) {
    use solid_geometry::cnc_cam::ToolpathMoveKind;
    let mut v = Vec::new();
    let mut indices = Vec::new();
    let local = |p: [f32; 3]| {
        [
            (p[0] - origin[0]) * scale,
            (p[2] - origin[2]) * scale,
            -(p[1] - origin[1]) * scale,
        ]
    };
    // Keep contiguous cutting runs (skip only tiny micro-chords when dense) so Z-level rings
    // and zig-zag facing passes render as continuous solid CAM toolpaths!
    let mut drawn = 0usize;
    let total_cut = segs
        .iter()
        .filter(|s| s.kind != ToolpathMoveKind::Rapid)
        .count();
    let min_len_sq = if total_cut > 3600 { 1.6_f32 } else { 0.05_f32 };
    for s in segs {
        let (tag, rad) = match s.kind {
            ToolpathMoveKind::Face => (5.0, 0.0055),
            ToolpathMoveKind::Rough => (3.0, 0.0065),
            ToolpathMoveKind::Finish => (5.0, 0.005),
            ToolpathMoveKind::Drill => (6.0, 0.009),
            ToolpathMoveKind::Rapid => continue,
        };
        let dx = s.end[0] - s.start[0];
        let dy = s.end[1] - s.start[1];
        let dz = s.end[2] - s.start[2];
        if s.kind != ToolpathMoveKind::Drill && dx * dx + dy * dy + dz * dz < min_len_sq {
            continue;
        }
        push_oval_bead_tube(
            &mut v,
            &mut indices,
            local(s.start),
            local(s.end),
            rad,
            rad,
            tag,
            0.0,
        );
        drawn += 1;
        if drawn >= 3600 {
            break;
        }
    }
    (v, indices)
}

/// Origin at ball centre. Tool and holder share the survey dimensions.
/// The machine head and coolant nozzle give context only.
pub(super) fn build_cnc_spindle_geometry(s:f32,coolant:bool)->(Vec<f32>,Vec<u32>){
    let mut v=Vec::new();let mut i=Vec::new();
    let r=3.*s;
    for j in 0..9 {
        let angle=std::f32::consts::FRAC_PI_2/9.;
        let (y0,w0)=(angle*(9-j)as f32).sin_cos();
        let (y1,w1)=(angle*(8-j)as f32).sin_cos();
        push_cylinder_y(&mut v,&mut i,0.,0.,-r*y0,-r*y1,r*w0.max(0.),r*w1,28,0.);
    }
    push_cylinder_y(&mut v,&mut i,0.,0.,0.,22.*s,r,r,28,0.);
    push_cylinder_y(&mut v,&mut i,0.,0.,22.*s,52.*s,10.*s,10.*s,28,1.);
    push_cylinder_y(&mut v,&mut i,0.,0.,52.*s,60.*s,12.*s,15.*s,28,2.);
    push_cylinder_y(&mut v,&mut i,0.,0.,60.*s,99.*s,16.*s,16.*s,28,2.);
    if coolant{
        let nozzle=[-10.*s,12.*s,3.*s];
        push_oval_bead_tube(&mut v,&mut i,[-20.*s,50.*s,6.*s],nozzle,1.4*s,1.4*s,1.,0.);
        push_oval_bead_tube(&mut v,&mut i,nozzle,[-r,0.,0.],0.5*s,0.5*s,3.,0.);
    }
    (v,i)
}

#[allow(clippy::too_many_arguments)]
pub(super) fn push_oval_bead_tube(
    verts: &mut Vec<f32>,
    indices: &mut Vec<u32>,
    p0: [f32; 3],
    p1: [f32; 3],
    rx: f32,
    ry: f32,
    role_f: f32,
    metric_norm: f32,
) {
    let dir = [p1[0] - p0[0], p1[1] - p0[1], p1[2] - p0[2]];
    let len = (dir[0] * dir[0] + dir[1] * dir[1] + dir[2] * dir[2]).sqrt();
    if len < 1e-5 {
        return;
    }
    let fwd = [dir[0] / len, dir[1] / len, dir[2] / len];
    let up = if fwd[1].abs() > 0.92 {
        [1.0, 0.0, 0.0]
    } else {
        [0.0, 1.0, 0.0]
    };
    let side_raw = cross3(up, fwd);
    let slen = vec3_len(side_raw).max(1e-6);
    let side = [side_raw[0] / slen, side_raw[1] / slen, side_raw[2] / slen];
    let ortho_up = cross3(fwd, side);

    const SIDES: usize = 6;
    let base = (verts.len() / 8) as u32;
    for end in 0..2 {
        let center = if end == 0 { p0 } else { p1 };
        for k in 0..SIDES {
            let ang = (k as f32) * std::f32::consts::TAU / (SIDES as f32);
            let (sa, ca) = ang.sin_cos();
            let px = center[0] + side[0] * (ca * rx) + ortho_up[0] * (sa * ry);
            let py = center[1] + side[1] * (ca * rx) + ortho_up[1] * (sa * ry);
            let pz = center[2] + side[2] * (ca * rx) + ortho_up[2] * (sa * ry);
            let nx = side[0] * ca + ortho_up[0] * sa;
            let ny = side[1] * ca + ortho_up[1] * sa;
            let nz = side[2] * ca + ortho_up[2] * sa;
            verts.extend_from_slice(&[px, py, pz, role_f, nx, ny, nz, metric_norm]);
        }
    }
    for k in 0..SIDES as u32 {
        let kn = (k + 1) % SIDES as u32;
        let a = base + k;
        let b = base + kn;
        let c = base + SIDES as u32 + k;
        let d = base + SIDES as u32 + kn;
        indices.extend_from_slice(&[a, b, d, a, d, c]);
    }
    for k in 1..(SIDES as u32 - 1) {
        indices.extend_from_slice(&[base, base + k + 1, base + k]);
        let f = base + SIDES as u32;
        indices.extend_from_slice(&[f, f + k, f + k + 1]);
    }
}

pub(super) fn build_pei_bed_geometry() -> (Vec<f32>, Vec<u32>) {
    let mut v = Vec::new();
    let mut i = Vec::new();
    let s = 2.15f32;
    let y0 = -0.008f32;
    let y1 = -0.058f32;
    let mut quad = |pts: [[f32; 3]; 4], n: [f32; 3]| {
        let b = (v.len() / 8) as u32;
        for p in pts {
            v.extend_from_slice(&[p[0], p[1], p[2], 0.0, n[0], n[1], n[2], 0.0]);
        }
        i.extend_from_slice(&[b, b + 1, b + 2, b, b + 2, b + 3]);
    };
    quad([[-s, y0, -s], [-s, y0, s], [s, y0, s], [s, y0, -s]], [0.0, 1.0, 0.0]);
    quad([[-s, y0, s], [-s, y1, s], [s, y1, s], [s, y0, s]], [0.0, 0.0, 1.0]);
    quad([[s, y0, -s], [s, y1, -s], [-s, y1, -s], [-s, y0, -s]], [0.0, 0.0, -1.0]);
    quad([[-s, y0, -s], [-s, y1, -s], [-s, y1, s], [-s, y0, s]], [-1.0, 0.0, 0.0]);
    quad([[s, y0, s], [s, y1, s], [s, y1, -s], [s, y0, -s]], [1.0, 0.0, 0.0]);
    (v, i)
}

pub(super) fn build_brass_nozzle_geometry() -> (Vec<f32>, Vec<u32>) {
    let mut v = Vec::new();
    let mut idx = Vec::new();
    push_cylinder_y(&mut v, &mut idx, 0.0, 0.0, 0.005, 0.16, 0.016, 0.095, 16, 0.0);
    push_cylinder_y(&mut v, &mut idx, 0.0, 0.0, 0.16, 0.25, 0.135, 0.135, 6, 0.0);
    push_box_tagged(&mut v, &mut idx, [-0.19, 0.25, -0.17], [0.19, 0.56, 0.17], 1.0);
    (v, idx)
}
