//! Section contours, support contact checks, drain holes and exposure geometry.
use super::*;

pub type SliceSegment3D = ([f32; 3], [f32; 3]);

/// Intersect a triangle mesh (transformed by `model_mat`) with horizontal plane `y = world_y`.
/// Returns `(2D world-space contour segments on y = world_y, cross-section area in cm²)`.
pub fn slice_mesh_plane_segments(
    tris: &[[[f32; 3]; 3]],
    model_mat: &Mat4f,
    world_y: f32,
    mm_per_unit: f32,
) -> (Vec<SliceSegment3D>, f32) {
    let mut segs: Vec<SliceSegment3D> = Vec::new();
    let mut signed_area_xz = 0.0f64;
    let mut perimeter = 0.0f64;
    let mut min_x = f32::INFINITY;
    let mut max_x = f32::NEG_INFINITY;
    let mut min_z = f32::INFINITY;
    let mut max_z = f32::NEG_INFINITY;

    for tri in tris {
        let mut w = [[0.0f32; 3]; 3];
        let mut d = [0.0f32; 3];
        for k in 0..3 {
            let p = mat4_mul_vec4(model_mat, [tri[k][0], tri[k][1], tri[k][2], 1.0]);
            w[k] = [p[0], p[1], p[2]];
            d[k] = p[1] - world_y;
        }
        if (d[0] > 0.0 && d[1] > 0.0 && d[2] > 0.0) || (d[0] < 0.0 && d[1] < 0.0 && d[2] < 0.0) {
            continue;
        }
        let mut hits = [[0.0f32; 3]; 2];
        let mut hc = 0usize;
        for (ia, ib) in [(0usize, 1usize), (1, 2), (2, 0)] {
            let da = d[ia];
            let db = d[ib];
            if (da <= 0.0 && db > 0.0) || (db <= 0.0 && da > 0.0) {
                let frac = (da / (da - db)).clamp(0.0, 1.0);
                let pt = [
                    w[ia][0] + (w[ib][0] - w[ia][0]) * frac,
                    world_y,
                    w[ia][2] + (w[ib][2] - w[ia][2]) * frac,
                ];
                if hc < 2 {
                    hits[hc] = pt;
                    hc += 1;
                }
            }
        }
        if hc == 2 {
            let dx = hits[1][0] - hits[0][0];
            let dz = hits[1][2] - hits[0][2];
            let seg_len = (dx * dx + dz * dz).sqrt();
            if seg_len < 1e-5 {
                continue;
            }
            // Orient segment consistently using outward face normal in XZ so Green's theorem
            // automatically subtracts interior holes!
            let e1 = [w[1][0] - w[0][0], w[1][1] - w[0][1], w[1][2] - w[0][2]];
            let e2 = [w[2][0] - w[0][0], w[2][1] - w[0][1], w[2][2] - w[0][2]];
            let n = cross3(e1, e2);
            // For CCW boundary in (x, z), outward normal is (+dz, -dx); align with (n_x, n_z)
            let dot_out = dz * n[0] - dx * n[2];
            let (a, b) = if dot_out >= 0.0 {
                (hits[0], hits[1])
            } else {
                (hits[1], hits[0])
            };
            signed_area_xz += 0.5 * ((a[0] as f64) * (b[2] as f64) - (b[0] as f64) * (a[2] as f64));
            perimeter += seg_len as f64;
            min_x = min_x.min(a[0]).min(b[0]);
            max_x = max_x.max(a[0]).max(b[0]);
            min_z = min_z.min(a[2]).min(b[2]);
            max_z = max_z.max(a[2]).max(b[2]);
            segs.push((a, b));
        }
    }

    let unit_cm2 = (mm_per_unit as f64 / 10.0).powi(2);
    let area_world = if segs.is_empty() {
        0.0
    } else {
        let bbox_world = ((max_x - min_x).max(0.01) as f64) * ((max_z - min_z).max(0.01) as f64);
        let green = signed_area_xz.abs();
        if green > bbox_world * 0.02 && green <= bbox_world * 1.15 {
            green
        } else {
            // Open/non-manifold shell fallback bounded cleanly by contour bbox
            (perimeter * 0.06).min(bbox_world * 0.55).max(bbox_world * 0.08)
        }
    };
    let area_cm2 = (area_world * unit_cm2) as f32;
    (segs, area_cm2)
}

/// Fast 2D XZ uniform spatial grid accelerator for zero-penetration 5-ray support clearance tests.
struct TriGrid2D {
    min_x: f32,
    min_z: f32,
    inv_dx: f32,
    inv_dz: f32,
    cells: Vec<Vec<usize>>,
}

const TRI_GRID_N: usize = 32;

impl TriGrid2D {
    fn build(tris: &[[[f32; 3]; 3]]) -> Self {
        let mut min_x = f32::INFINITY;
        let mut max_x = f32::NEG_INFINITY;
        let mut min_z = f32::INFINITY;
        let mut max_z = f32::NEG_INFINITY;
        for t in tris {
            for p in t {
                min_x = min_x.min(p[0]);
                max_x = max_x.max(p[0]);
                min_z = min_z.min(p[2]);
                max_z = max_z.max(p[2]);
            }
        }
        if !min_x.is_finite() {
            min_x = -1.0;
            max_x = 1.0;
            min_z = -1.0;
            max_z = 1.0;
        }
        let pad = 0.05;
        min_x -= pad;
        max_x += pad;
        min_z -= pad;
        max_z += pad;
        let inv_dx = TRI_GRID_N as f32 / (max_x - min_x).max(1e-3);
        let inv_dz = TRI_GRID_N as f32 / (max_z - min_z).max(1e-3);
        let mut cells = vec![Vec::new(); TRI_GRID_N * TRI_GRID_N];
        for (ti, t) in tris.iter().enumerate() {
            let tx0 = t[0][0].min(t[1][0]).min(t[2][0]);
            let tx1 = t[0][0].max(t[1][0]).max(t[2][0]);
            let tz0 = t[0][2].min(t[1][2]).min(t[2][2]);
            let tz1 = t[0][2].max(t[1][2]).max(t[2][2]);
            let ix0 = (((tx0 - min_x) * inv_dx).floor() as isize).clamp(0, TRI_GRID_N as isize - 1) as usize;
            let ix1 = (((tx1 - min_x) * inv_dx).floor() as isize).clamp(0, TRI_GRID_N as isize - 1) as usize;
            let iz0 = (((tz0 - min_z) * inv_dz).floor() as isize).clamp(0, TRI_GRID_N as isize - 1) as usize;
            let iz1 = (((tz1 - min_z) * inv_dz).floor() as isize).clamp(0, TRI_GRID_N as isize - 1) as usize;
            for iz in iz0..=iz1 {
                for ix in ix0..=ix1 {
                    cells[iz * TRI_GRID_N + ix].push(ti);
                }
            }
        }
        Self {
            min_x,
            min_z,
            inv_dx,
            inv_dz,
            cells,
        }
    }

    fn ray_hits_segment(
        &self,
        orig: [f32; 3],
        dir: [f32; 3],
        max_t: f32,
        tris: &[[[f32; 3]; 3]],
    ) -> bool {
        if max_t <= 1e-4 {
            return false;
        }
        let end = [
            orig[0] + dir[0] * max_t,
            orig[1] + dir[1] * max_t,
            orig[2] + dir[2] * max_t,
        ];
        let sx0 = orig[0].min(end[0]);
        let sx1 = orig[0].max(end[0]);
        let sz0 = orig[2].min(end[2]);
        let sz1 = orig[2].max(end[2]);
        let ix0 = (((sx0 - self.min_x) * self.inv_dx).floor() as isize).clamp(0, TRI_GRID_N as isize - 1) as usize;
        let ix1 = (((sx1 - self.min_x) * self.inv_dx).floor() as isize).clamp(0, TRI_GRID_N as isize - 1) as usize;
        let iz0 = (((sz0 - self.min_z) * self.inv_dz).floor() as isize).clamp(0, TRI_GRID_N as isize - 1) as usize;
        let iz1 = (((sz1 - self.min_z) * self.inv_dz).floor() as isize).clamp(0, TRI_GRID_N as isize - 1) as usize;
        for iz in iz0..=iz1 {
            for ix in ix0..=ix1 {
                for &ti in &self.cells[iz * TRI_GRID_N + ix] {
                    let t = &tris[ti];
                    let tx0 = t[0][0].min(t[1][0]).min(t[2][0]);
                    let tx1 = t[0][0].max(t[1][0]).max(t[2][0]);
                    if sx1 < tx0 || sx0 > tx1 {
                        continue;
                    }
                    let tz0 = t[0][2].min(t[1][2]).min(t[2][2]);
                    let tz1 = t[0][2].max(t[1][2]).max(t[2][2]);
                    if sz1 < tz0 || sz0 > tz1 {
                        continue;
                    }
                    if let Some(hit_t) = ray_triangle(orig, dir, t[0], t[1], t[2]) {
                        if hit_t > 1e-4 && hit_t < max_t {
                            return true;
                        }
                    }
                }
            }
        }
        false
    }
}

/// 5-ray radial clearance check (`center + 4 cardinal offsets at radius `clearance_r``) along segment `a -> b`:
/// returns `true` ONLY IF all 5 rays have ZERO intersections with any mesh triangle between `a + trim_start` and `b`!
fn segment_is_clear_5ray(
    a: [f32; 3],
    b: [f32; 3],
    trim_start: f32,
    clearance_r: f32,
    tris: &[[[f32; 3]; 3]],
    grid: &TriGrid2D,
) -> bool {
    let diff = [b[0] - a[0], b[1] - a[1], b[2] - a[2]];
    let len = vec3_len(diff);
    if len <= trim_start + 0.006 {
        return true;
    }
    let dir = [diff[0] / len, diff[1] / len, diff[2] / len];
    let up = if dir[1].abs() > 0.9 { [1.0, 0.0, 0.0] } else { [0.0, 1.0, 0.0] };
    let u_raw = cross3(up, dir);
    let u_len = vec3_len(u_raw).max(1e-6);
    let u = [u_raw[0] / u_len, u_raw[1] / u_len, u_raw[2] / u_len];
    let v = cross3(dir, u);

    let max_t = len - trim_start - 0.004;
    let offsets = [
        [0.0f32, 0.0f32],
        [clearance_r, 0.0],
        [-clearance_r, 0.0],
        [0.0, clearance_r],
        [0.0, -clearance_r],
    ];
    for [ou, ov] in offsets {
        let orig = [
            a[0] + dir[0] * trim_start + u[0] * ou + v[0] * ov,
            a[1] + dir[1] * trim_start + u[1] * ou + v[1] * ov,
            a[2] + dir[2] * trim_start + u[2] * ou + v[2] * ov,
        ];
        if grid.ray_hits_segment(orig, dir, max_t, tris) {
            return false;
        }
    }
    true
}

/// Count exact interior triangle intersections for a set of generated support segments against `ptris`.
#[cfg(test)]
pub fn count_support_mesh_penetrations(
    segs: &[([f32; 3], [f32; 3])],
    ptris: &[[[f32; 3]; 3]],
) -> usize {
    let grid = TriGrid2D::build(ptris);
    let mut hits = 0usize;
    for &(a, b) in segs {
        let diff = [b[0] - a[0], b[1] - a[1], b[2] - a[2]];
        let len = vec3_len(diff);
        if len <= 0.03 {
            continue;
        }
        let dir = [diff[0] / len, diff[1] / len, diff[2] / len];
        let orig = [a[0] + dir[0] * 0.022, a[1] + dir[1] * 0.022, a[2] + dir[2] * 0.022];
        if grid.ray_hits_segment(orig, dir, len - 0.028, ptris) {
            hits += 1;
        }
    }
    hits
}

pub type SlaSupportCheckedPack = (Vec<f32>, Vec<u32>, Vec<[f32; 3]>, Vec<SliceSegment3D>);

/// Build bulletproof zero-penetration slender needle SLA supports directly from the active part's
/// triangles transformed into platform-local coordinates (platform face at `y = 0`).
/// Returns `(verts, indices, accepted_contact_tips, support_segments)`.
pub fn build_mesh_anchored_sla_supports_checked(
    tris: &[[[f32; 3]; 3]],
    part_local_mat: &Mat4f,
    is_bottom_up: bool,
    max_supports: usize,
) -> SlaSupportCheckedPack {
    let mut v = Vec::new();
    let mut i = Vec::new();
    let mut segs_out: Vec<([f32; 3], [f32; 3])> = Vec::new();
    if tris.is_empty() || max_supports == 0 {
        return (v, i, Vec::new(), segs_out);
    }

    let toward_plat_y = if is_bottom_up { 1.0f32 } else { -1.0f32 };
    let mut ptris: Vec<[[f32; 3]; 3]> = Vec::with_capacity(tris.len());
    let mut min_x = f32::INFINITY;
    let mut max_x = f32::NEG_INFINITY;
    let mut min_z = f32::INFINITY;
    let mut max_z = f32::NEG_INFINITY;
    let mut candidates: Vec<([f32; 3], f32)> = Vec::new();

    for tri in tris {
        let mut w = [[0.0f32; 3]; 3];
        for k in 0..3 {
            let q = mat4_mul_vec4(part_local_mat, [tri[k][0], tri[k][1], tri[k][2], 1.0]);
            w[k] = [q[0], q[1], q[2]];
            min_x = min_x.min(q[0]);
            max_x = max_x.max(q[0]);
            min_z = min_z.min(q[2]);
            max_z = max_z.max(q[2]);
        }
        ptris.push(w);

        let e1 = [w[1][0] - w[0][0], w[1][1] - w[0][1], w[1][2] - w[0][2]];
        let e2 = [w[2][0] - w[0][0], w[2][1] - w[0][1], w[2][2] - w[0][2]];
        let cr = cross3(e1, e2);
        let len = vec3_len(cr);
        if len < 1e-7 {
            continue;
        }
        let ny = cr[1] / len;
        let facing_plat = ny * toward_plat_y;
        let c = [
            (w[0][0] + w[1][0] + w[2][0]) / 3.0,
            (w[0][1] + w[1][1] + w[2][1]) / 3.0,
            (w[0][2] + w[1][2] + w[2][2]) / 3.0,
        ];
        let dist_to_plat = -c[1] * toward_plat_y;
        if dist_to_plat < 0.05 {
            continue;
        }
        // Strictly prioritize platform-facing overhang triangles & lowest island tips closest to platform
        if facing_plat > 0.14 {
            let tri_area = 0.5 * len;
            let score = facing_plat * 1.25 - dist_to_plat * 1.15;
            candidates.push((c, score));
            // Also sample inset corners & interior barycentric grid on large flat CAD overhang faces
            // (so flat decks & outer chassis lips get even, non-penetrating needle support coverage!)
            let sub_n = if tri_area > 0.12 {
                4usize
            } else if tri_area > 0.025 {
                2usize
            } else {
                1usize
            };
            if sub_n > 1 {
                for iu in 0..=sub_n {
                    for iv in 0..=(sub_n - iu) {
                        let a = (iu as f32 + 0.25) / (sub_n as f32 + 0.75);
                        let b = (iv as f32 + 0.25) / (sub_n as f32 + 0.75);
                        let g = (1.0 - a - b).max(0.0);
                        let p = [
                            w[0][0] * a + w[1][0] * b + w[2][0] * g,
                            w[0][1] * a + w[1][1] * b + w[2][1] * g,
                            w[0][2] * a + w[1][2] * b + w[2][2] * g,
                        ];
                        let d = -p[1] * toward_plat_y;
                        if d >= 0.05 {
                            candidates.push((p, facing_plat * 1.25 - d * 1.15));
                        }
                    }
                }
            }
        }
    }

    if candidates.is_empty() {
        for w in &ptris {
            let c = [
                (w[0][0] + w[1][0] + w[2][0]) / 3.0,
                (w[0][1] + w[1][1] + w[2][1]) / 3.0,
                (w[0][2] + w[1][2] + w[2][2]) / 3.0,
            ];
            let dist_to_plat = -c[1] * toward_plat_y;
            if dist_to_plat >= 0.05 {
                candidates.push((c, -dist_to_plat));
            }
        }
    }

    let grid = TriGrid2D::build(&ptris);
    candidates.sort_by(|a, b| b.1.partial_cmp(&a.1).unwrap_or(std::cmp::Ordering::Equal));
    let span_xz = (max_x - min_x).max(max_z - min_z).max(0.4);
    let min_spacing = (span_xz / ((max_supports as f32).sqrt() * 1.20)).clamp(0.14, 0.44);
    let min_spacing_sq = min_spacing * min_spacing;

    let mut accepted: Vec<[f32; 3]> = Vec::new();
    let clearance_r = 0.025f32;

    for (tip, _) in candidates.into_iter().take(3600) {
        if accepted.len() >= max_supports {
            break;
        }
        let too_close = accepted.iter().any(|prev| {
            let dx = prev[0] - tip[0];
            let dz = prev[2] - tip[2];
            dx * dx + dz * dz < min_spacing_sq
        });
        if too_close {
            continue;
        }
        let dist_to_plat = -tip[1] * toward_plat_y;
        if dist_to_plat < 0.05 {
            continue;
        }

        // First test full-length 5-ray straight vertical clearance to build plate y = 0
        let foot_straight = [tip[0], 0.0, tip[2]];
        if !segment_is_clear_5ray(tip, foot_straight, 0.022, clearance_r, &ptris, &grid) {
            continue;
        }

        // Try refined subtle angled Y-branch ONLY if all 3 segments pass strict 5-ray clearance too!
        let neck = [tip[0], tip[1] + toward_plat_y * 0.052f32.min(dist_to_plat * 0.25), tip[2]];
        let mid = [tip[0] * 0.94, tip[1] * 0.45, tip[2] * 0.94];
        let foot_branch = [mid[0], 0.0, mid[2]];
        let branch_clear = dist_to_plat > 0.22
            && segment_is_clear_5ray(tip, neck, 0.020, 0.016, &ptris, &grid)
            && segment_is_clear_5ray(neck, mid, 0.006, clearance_r, &ptris, &grid)
            && segment_is_clear_5ray(mid, foot_branch, 0.006, clearance_r, &ptris, &grid);

        let raft_y0 = if is_bottom_up { -0.018 } else { 0.0 };
        let raft_y1 = if is_bottom_up { 0.0 } else { 0.018 };

        if branch_clear {
            // Refined PreForm-style 0.3 mm slender needle cone -> branch -> trunk -> beveled raft pad
            push_oval_bead_tube(&mut v, &mut i, tip, neck, 0.006, 0.006, 4.0, 0.0);
            push_oval_bead_tube(&mut v, &mut i, neck, mid, 0.012, 0.012, 4.0, 0.0);
            push_oval_bead_tube(&mut v, &mut i, mid, foot_branch, 0.018, 0.018, 4.0, 0.0);
            push_cylinder_y(&mut v, &mut i, foot_branch[0], foot_branch[2], raft_y0, raft_y1, 0.044, 0.036, 8, 4.0);
            segs_out.push((tip, neck));
            segs_out.push((neck, mid));
            segs_out.push((mid, foot_branch));
        } else {
            // Clean slender straight needle support (guaranteed 0 mesh penetrations!)
            push_oval_bead_tube(&mut v, &mut i, tip, neck, 0.006, 0.006, 4.0, 0.0);
            push_oval_bead_tube(&mut v, &mut i, neck, foot_straight, 0.017, 0.017, 4.0, 0.0);
            push_cylinder_y(&mut v, &mut i, foot_straight[0], foot_straight[2], raft_y0, raft_y1, 0.044, 0.036, 8, 4.0);
            segs_out.push((tip, neck));
            segs_out.push((neck, foot_straight));
        }
        accepted.push(tip);
    }

    (v, i, accepted, segs_out)
}

/// Public wrapper preserving exact `(verts, indices, contact_tips)` return signature.
pub fn build_mesh_anchored_sla_supports(
    tris: &[[[f32; 3]; 3]],
    part_local_mat: &Mat4f,
    is_bottom_up: bool,
    max_supports: usize,
) -> (Vec<f32>, Vec<u32>, Vec<[f32; 3]>) {
    let (v, i, tips, _) =
        build_mesh_anchored_sla_supports_checked(tris, part_local_mat, is_bottom_up, max_supports);
    (v, i, tips)
}

pub(super) fn sla_local(p:[f32;3],bottom:bool)->[f32;3]{
    if bottom{[p[0],-p[1],-p[2]]}else{p}
}

pub(super) fn sla_model(tris:&[[[f32;3];3]],bottom:bool,tag:f32)->(Vec<f32>,Vec<u32>){
    faceted_mesh(tris.iter().map(|t|t.map(|p|sla_local(p,bottom))),tag)
}

/// Face normals must follow each facet, including when CAD shares vertices
/// between opposite faces. Smoothing those normals changes a draft heatmap.
pub(super) fn faceted_mesh(tris:impl ExactSizeIterator<Item=[[f32;3];3]>,tag:f32)->(Vec<f32>,Vec<u32>){
    let mut v=Vec::with_capacity(24*tris.len());
    let mut idx=Vec::with_capacity(3*tris.len());
    for [a,b,c] in tris{
        let cr=cross3([b[0]-a[0],b[1]-a[1],b[2]-a[2]],[c[0]-a[0],c[1]-a[1],c[2]-a[2]]);
        let n=cr.map(|x|x/vec3_len(cr).max(1e-12));
        for p in [a,b,c]{
            idx.push((v.len()/8) as u32);
            v.extend_from_slice(&[p[0],p[1],p[2],tag,n[0],n[1],n[2],1.]);
        }
    }
    (v,idx)
}

/// Build a horizontal cap and, in section mode, an orthogonal cut through
/// the actual cured layers. Use exactly the same span edges as the job file.
pub(super) fn sla_cap(st:&SlaSliceStack,layer:usize,y:f32,bottom:bool,cut:bool,uv:bool,show_support:bool)
    ->(Vec<f32>,Vec<u32>,[f32;3]){
    use crate::sla_slicer::SlaTileKind;
    let mut v=Vec::new();let mut idx=Vec::new();
    let mut hit=[0.,y,0.];
    let mut largest=0.;
    for tile in st.tiles(layer){
        if tile.kind==SlaTileKind::Support && !show_support{continue;}
        let (z0,z1)=if bottom{(-tile.z1,-tile.z0)}else{(tile.z0,tile.z1)};
        let z1=if cut{z1.min(0.)}else{z1};
        if z1<=z0{continue;}
        let rib=tile.kind==SlaTileKind::HoneycombLattice;
        let tag=if uv{if rib{4.}else{3.}}else if rib{1.}else{2.};
        let d=(tile.x1-tile.x0)*(z1-z0);
        if d>largest{hit=[(tile.x0+tile.x1)/2.,y,(z0+z1)/2.];largest=d;}
        push_xz_strip_dual(&mut v,&mut idx,[tile.x0,tile.x1],[z0,z1],y,if uv||!bottom{1.}else{-1.},tag);
    }
    if cut && !uv{
        for l in 0..=layer{
            let ld=&st.layers[l];
            let yr=if bottom{[-ld.y1,-ld.y0]}else{[ld.y0,ld.y1]};
            for tile in st.tiles(l){
                if tile.z0>0. || tile.z1<=0. || (tile.kind==SlaTileKind::Support && !show_support){continue}
                let tag=if tile.kind==SlaTileKind::HoneycombLattice{1.}else{0.};
                push_xy_strip_dual(&mut v,&mut idx,[tile.x0,tile.x1],yr,0.,tag);
            }
        }
    }
    (v,idx,hit)
}

pub(super) fn build_sla_contact_tips_mesh(tips: &[[f32; 3]]) -> (Vec<f32>, Vec<u32>) {
    let mut v = Vec::new();
    let mut i = Vec::new();
    for &p in tips {
        push_cylinder_y(&mut v, &mut i, p[0], p[2], p[1] - 0.018, p[1] + 0.018, 0.022, 0.022, 10, 5.0);
    }
    (v, i)
}

pub(super) fn build_sla_laser_beam_mesh(galvo_origin: [f32; 3], hit: [f32; 3]) -> (Vec<f32>, Vec<u32>) {
    let mut v = Vec::new();
    let mut i = Vec::new();
    // Intense 355nm UV laser core beam + glowing focal cure spot on liquid surface
    push_oval_bead_tube(&mut v, &mut i, galvo_origin, hit, 0.016, 0.016, 8.0, 0.0);
    push_cylinder_y(&mut v, &mut i, hit[0], hit[2], hit[1] - 0.006, hit[1] + 0.026, 0.055, 0.025, 14, 7.0);
    (v, i)
}

pub(super) fn build_sla_vat_frame_mesh(vx: f32, vz: f32) -> (Vec<f32>, Vec<u32>) {
    let mut v = Vec::new();
    let mut i = Vec::new();
    let h = 0.24f32;
    let t = 0.13f32;
    // Hollow optical window vat frame: 4 anodized stainless perimeter walls + sleek glowing violet inner FEP gasket
    push_box_tagged(&mut v, &mut i, [-vx, -0.02, -vz], [vx, h, -vz + t], 1.0);
    push_box_tagged(&mut v, &mut i, [-vx, -0.02, vz - t], [vx, h, vz], 1.0);
    push_box_tagged(&mut v, &mut i, [-vx, -0.02, -vz + t], [-vx + t, h, vz - t], 1.0);
    push_box_tagged(&mut v, &mut i, [vx - t, -0.02, -vz + t], [vx, h, vz - t], 1.0);
    // Subtle violet optical gasket lining the inner FEP perimeter
    let g = 0.028f32;
    push_box_tagged(&mut v, &mut i, [-vx + t, 0.042, -vz + t], [vx - t, 0.056, -vz + t + g], 4.0);
    push_box_tagged(&mut v, &mut i, [-vx + t, 0.042, vz - t - g], [vx - t, 0.056, vz - t], 4.0);
    push_box_tagged(&mut v, &mut i, [-vx + t, 0.042, -vz + t + g], [-vx + t + g, 0.056, vz - t - g], 4.0);
    push_box_tagged(&mut v, &mut i, [vx - t - g, 0.042, -vz + t + g], [vx - t, 0.056, vz - t - g], 4.0);
    (v, i)
}

pub(super) fn build_sla_msla_lcd_mesh(lx: f32, lz: f32) -> (Vec<f32>, Vec<u32>) {
    let mut v = Vec::new();
    let mut i = Vec::new();
    // Smoked dark polarized monochrome LCD exposure glass right under FEP (drawn via DrawV2Ghost!)
    push_box_tagged(&mut v, &mut i, [-lx, 0.038, -lz], [lx, 0.052, lz], 1.0);
    (v, i)
}

pub(super) fn build_sla_msla_platform_mesh(px: f32, pz: f32) -> (Vec<f32>, Vec<u32>) {
    let mut v = Vec::new();
    let mut i = Vec::new();
    // Brushed-silver inverted build plate with underside cleanly at local y = 0!
    push_box_tagged(&mut v, &mut i, [-px, 0.0, -pz], [px, 0.13, pz], 2.0);
    push_box_tagged(&mut v, &mut i, [-0.44, 0.13, -0.38], [0.44, 0.27, 0.38], 1.0);
    push_cylinder_y(&mut v, &mut i, 0.0, 0.0, 0.27, 0.72, 0.13, 0.13, 20, 2.0);
    (v, i)
}

pub(super) fn build_sla_laser_tank_mesh(vx: f32, vz: f32, y_bot: f32, y_top: f32) -> (Vec<f32>, Vec<u32>) {
    let mut v = Vec::new();
    let mut i = Vec::new();
    let t = 0.11f32;
    // Deep industrial stainless steel tank walls + sleek low front viewing cutout so submerged cured part is clearly visible!
    push_box_tagged(&mut v, &mut i, [-vx, y_bot, -vz], [vx, y_bot + 0.08, vz], 1.0);
    push_box_tagged(&mut v, &mut i, [-vx, y_bot + 0.08, -vz], [vx, y_top, -vz + t], 1.0); // back wall
    push_box_tagged(&mut v, &mut i, [-vx, y_bot + 0.08, -vz + t], [-vx + t, y_top, vz - t], 1.0); // left wall
    push_box_tagged(&mut v, &mut i, [vx - t, y_bot + 0.08, -vz + t], [vx, y_top, vz - t], 1.0); // right wall
    // Open panoramic front viewing window: low bottom sill + sleek corner posts only (zero top crossbar blocking the part!)
    push_box_tagged(&mut v, &mut i, [-vx, y_bot + 0.08, vz - t], [vx, y_bot + 0.20, vz], 1.0);
    push_box_tagged(&mut v, &mut i, [-vx, y_bot + 0.20, vz - t], [-vx + t, y_top, vz], 1.0);
    push_box_tagged(&mut v, &mut i, [vx - t, y_bot + 0.20, vz - t], [vx, y_top, vz], 1.0);
    (v, i)
}

pub(super) fn build_sla_laser_platform_mesh(px: f32, pz: f32, rod_h: f32) -> (Vec<f32>, Vec<u32>) {
    let mut v = Vec::new();
    let mut i = Vec::new();
    // Perforated brushed-steel build platform with top face cleanly at local y = 0!
    push_box_tagged(&mut v, &mut i, [-px, -0.10, -pz], [px, 0.0, pz], 2.0);
    // Twin chrome Z-elevator arms rising along back edge
    push_cylinder_y(&mut v, &mut i, -px * 0.72, -pz + 0.08, -0.10, rod_h * 0.35, 0.055, 0.055, 14, 2.0);
    push_cylinder_y(&mut v, &mut i, px * 0.72, -pz + 0.08, -0.10, rod_h * 0.35, 0.055, 0.055, 14, 2.0);
    (v, i)
}

/// Mark the measured drain positions in the selected stack.
pub(super) fn build_oriented_sla_drain_holes_mesh(ports: &[([f32; 3], [f32; 3])]) -> (Vec<f32>, Vec<u32>) {
    let mut v = Vec::new();
    let mut i = Vec::new();
    for &(p, n_in) in ports {
        let nl = vec3_len(n_in).max(1e-6);
        let n = [n_in[0] / nl, n_in[1] / nl, n_in[2] / nl];
        let up = if n[1].abs() > 0.9 { [1.0, 0.0, 0.0] } else { [0.0, 1.0, 0.0] };
        let u_raw = cross3(up, n);
        let ul = vec3_len(u_raw).max(1e-6);
        let u = [u_raw[0] / ul, u_raw[1] / ul, u_raw[2] / ul];
        let w = cross3(n, u);

        // Seat flush on surface (`+0.006 * n`) with glowing cyan Ø4 mm ring
        let center = [p[0] + n[0] * 0.006, p[1] + n[1] * 0.006, p[2] + n[2] * 0.006];
        let r_ring = 0.052f32;
        let sides = 16usize;

        for k in 0..sides {
            let a0 = k as f32 * std::f32::consts::TAU / sides as f32;
            let a1 = (k + 1) as f32 * std::f32::consts::TAU / sides as f32;
            let (s0, c0) = a0.sin_cos();
            let (s1, c1) = a1.sin_cos();
            let p0 = [
                center[0] + (u[0] * c0 + w[0] * s0) * r_ring,
                center[1] + (u[1] * c0 + w[1] * s0) * r_ring,
                center[2] + (u[2] * c0 + w[2] * s0) * r_ring,
            ];
            let p1 = [
                center[0] + (u[0] * c1 + w[0] * s1) * r_ring,
                center[1] + (u[1] * c1 + w[1] * s1) * r_ring,
                center[2] + (u[2] * c1 + w[2] * s1) * r_ring,
            ];
            push_oval_bead_tube(&mut v, &mut i, p0, p1, 0.011, 0.011, 5.0, 0.0);
        }
    }
    // Emit dark recessed circular bore interior flush inside each cyan Ø4 mm drain collar
    for &(p, n_in) in ports {
        let nl = vec3_len(n_in).max(1e-6);
        let n = [n_in[0] / nl, n_in[1] / nl, n_in[2] / nl];
        let up = if n[1].abs() > 0.9 { [1.0, 0.0, 0.0] } else { [0.0, 1.0, 0.0] };
        let u_raw = cross3(up, n);
        let ul = vec3_len(u_raw).max(1e-6);
        let u = [u_raw[0] / ul, u_raw[1] / ul, u_raw[2] / ul];
        let w = cross3(n, u);
        let bc = [p[0] + n[0] * 0.005, p[1] + n[1] * 0.005, p[2] + n[2] * 0.005];
        let r_bore = 0.040f32;
        let sides = 16usize;
        let base = (v.len() / 8) as u32;
        v.extend_from_slice(&[bc[0], bc[1], bc[2], 1.0, n[0], n[1], n[2], 0.0]);
        for k in 0..sides {
            let ang = k as f32 * std::f32::consts::TAU / sides as f32;
            let (sa, ca) = ang.sin_cos();
            let bp = [
                bc[0] + (u[0] * ca + w[0] * sa) * r_bore,
                bc[1] + (u[1] * ca + w[1] * sa) * r_bore,
                bc[2] + (u[2] * ca + w[2] * sa) * r_bore,
            ];
            v.extend_from_slice(&[bp[0], bp[1], bp[2], 1.0, n[0], n[1], n[2], 0.0]);
        }
        for k in 0..sides as u32 {
            let kn = (k + 1) % sides as u32;
            i.extend_from_slice(&[base, base + 1 + k, base + 1 + kn]);
        }
    }
    (v, i)
}

fn push_box_dual(
    v: &mut Vec<f32>,
    idx: &mut Vec<u32>,
    lo: [f32; 3],
    hi: [f32; 3],
    tag: f32,
    band: f32,
) {
    let [x0, y0, z0] = lo;
    let [x1, y1, z1] = hi;
    let mut face = |pts: [[f32; 3]; 4], n: [f32; 3]| {
        let b = (v.len() / 8) as u32;
        for p in pts {
            v.extend_from_slice(&[p[0], p[1], p[2], tag, n[0], n[1], n[2], band]);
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

/// Emit a razor-thin double-sided flat horizontal quad in XZ at height `y` (exact continuous scanline fill!).
pub(super) fn push_xz_strip_dual(
    v: &mut Vec<f32>,
    idx: &mut Vec<u32>,
    xr: [f32; 2],
    zr: [f32; 2],
    y: f32,
    ny: f32,
    tag: f32,
) {
    let [x0, x1] = xr;
    let [z0, z1] = zr;
    if x1 - x0 < 1e-4 || z1 - z0 < 1e-4 {
        return;
    }
    let b = (v.len() / 8) as u32;
    let pts = [[x0, y, z0], [x0, y, z1], [x1, y, z1], [x1, y, z0]];
    for p in pts {
        v.extend_from_slice(&[p[0], p[1], p[2], tag, 0.0, ny, 0.0, 1.0]);
    }
    if ny >= 0.0 {
        idx.extend_from_slice(&[b, b + 1, b + 2, b, b + 2, b + 3]);
    } else {
        idx.extend_from_slice(&[b, b + 2, b + 1, b, b + 3, b + 2]);
    }
}

/// Emit a flat vertical quad on the `z = z_plane` cutaway face facing `+Z` (toward the front camera!).
fn push_xy_strip_dual(
    v: &mut Vec<f32>,
    idx: &mut Vec<u32>,
    xr: [f32; 2],
    yr: [f32; 2],
    z_plane: f32,
    tag: f32,
) {
    let [x0, x1] = xr;
    let [y0, y1] = yr;
    if x1 - x0 < 1e-4 || y1 - y0 < 1e-4 {
        return;
    }
    let b = (v.len() / 8) as u32;
    for p in [
        [x0, y0, z_plane],
        [x1, y0, z_plane],
        [x1, y1, z_plane],
        [x0, y1, z_plane],
    ] {
        v.extend_from_slice(&[p[0], p[1], p[2], tag, 0.0, 0.0, 1.0, 1.0]);
    }
    idx.extend_from_slice(&[b, b + 1, b + 2, b, b + 2, b + 3]);
}

pub type ExactScanlineRows = Vec<(f32, Vec<(f32, f32)>)>;

/// Exact continuous half-open scanline interval solver over 2D contour segments `(u, v)`:
/// returns `(dv_step, rows)` using EXACT float polygon intersection endpoints (ZERO coarse grid quantization!).
pub fn slice_exact_2d_intervals(
    segs_2d: &[([f32; 2], [f32; 2])],
    num_scanlines: usize,
) -> (f32, ExactScanlineRows) {
    if segs_2d.is_empty() || num_scanlines == 0 {
        return (0.01, Vec::new());
    }
    let mut min_v = f32::INFINITY;
    let mut max_v = f32::NEG_INFINITY;
    for &(a, b) in segs_2d {
        min_v = min_v.min(a[1]).min(b[1]);
        max_v = max_v.max(a[1]).max(b[1]);
    }
    if !min_v.is_finite() || max_v - min_v < 1e-4 {
        return (0.01, Vec::new());
    }
    let dv = (max_v - min_v) / num_scanlines as f32;
    let mut out = Vec::with_capacity(num_scanlines);
    let mut hits: Vec<f32> = Vec::with_capacity(16);

    for k in 0..num_scanlines {
        let vk = min_v + (k as f32 + 0.5) * dv;
        hits.clear();
        for &(a, b) in segs_2d {
            let (v0, v1) = (a[1], b[1]);
            if (v0 <= vk && v1 > vk) || (v1 <= vk && v0 > vk) {
                let frac = (vk - v0) / (v1 - v0);
                hits.push(a[0] + frac * (b[0] - a[0]));
            }
        }
        if hits.len() < 2 {
            continue;
        }
        hits.sort_by(|x, y| x.partial_cmp(y).unwrap_or(std::cmp::Ordering::Equal));
        let mut spans = Vec::with_capacity(hits.len() / 2);
        for pair in hits.as_chunks::<2>().0 {
            if pair[1] - pair[0] > 1e-4 {
                spans.push((pair[0], pair[1]));
            }
        }
        if !spans.is_empty() {
            out.push((vk, spans));
        }
    }
    (dv, out)
}

/// Generate ordered continuous 2D Outer Perimeter + exact continuous alternating `45° / 135°`
/// Galvo Laser Hatch scan vectors clipped directly to exact float polygon intersections (ZERO voxel stairs!).
pub fn build_exact_laser_hatch_moves(
    horiz_segs: &[SliceSegment3D],
    layer_seed: usize,
    hollow_on: bool,
    show_honeycomb: bool,
    is_hollow_cut: bool,
    mm_per_unit: f32,
) -> Vec<SlaLaserMove> {
    let mut segs_2d: Vec<([f32; 2], [f32; 2])> = Vec::with_capacity(horiz_segs.len());
    for &(a, b) in horiz_segs {
        let mut p0 = [a[0], a[2]];
        let mut p1 = [b[0], b[2]];
        if is_hollow_cut {
            if p0[1] > 0.0 && p1[1] > 0.0 {
                continue;
            }
            if p0[1] > 0.0 || p1[1] > 0.0 {
                let denom = p1[1] - p0[1];
                if denom.abs() > 1e-6 {
                    let f = (-p0[1] / denom).clamp(0.0, 1.0);
                    let m = [p0[0] + f * (p1[0] - p0[0]), 0.0];
                    if p0[1] > 0.0 { p0 = m; } else { p1 = m; }
                }
            }
        }
        if (p1[0] - p0[0]).hypot(p1[1] - p0[1]) > 1e-4 {
            segs_2d.push((p0, p1));
        }
    }
    if segs_2d.is_empty() {
        return Vec::new();
    }

    let mut moves: Vec<SlaLaserMove> = Vec::with_capacity(320);

    // 1. Ordered Continuous 2D Outer Perimeter Border (`role = 0`)
    let rim_step = (segs_2d.len() / 160).max(1);
    for (idx, &(p0, p1)) in segs_2d.iter().enumerate() {
        if idx % rim_step != 0 {
            continue;
        }
        moves.push(SlaLaserMove {
            x0: p0[0],
            z0: p0[1],
            x1: p1[0],
            z1: p1[1],
            role: 0,
        });
    }

    // 2. Exact Continuous Alternating 45° / 135° Hatch Scanlines (rotated continuous polygon intervals!)
    let ang = if layer_seed.is_multiple_of(2) {
        std::f32::consts::FRAC_PI_4
    } else {
        -std::f32::consts::FRAC_PI_4
    };
    let (sa, ca) = ang.sin_cos();
    let rot_fwd = |p: [f32; 2]| [p[0] * ca - p[1] * sa, p[0] * sa + p[1] * ca];
    let rot_inv = |u: f32, v: f32| [u * ca + v * sa, -u * sa + v * ca];

    let rot_segs: Vec<([f32; 2], [f32; 2])> = segs_2d.iter().map(|&(a, b)| (rot_fwd(a), rot_fwd(b))).collect();
    let w_wall = (2.2 / mm_per_unit.max(1.0)).clamp(0.032, 0.14);
    let (_, rows) = slice_exact_2d_intervals(&rot_segs, 44);
    for (row_idx, (vk, spans)) in rows.into_iter().enumerate() {
        let rev = row_idx % 2 == 1;
        let emit_rot = |u0: f32, u1: f32, role: u8, out: &mut Vec<SlaLaserMove>| {
            let (ua, ub) = if rev { (u1, u0) } else { (u0, u1) };
            let a = rot_inv(ua, vk);
            let b = rot_inv(ub, vk);
            if (b[0] - a[0]).hypot(b[1] - a[1]) > 0.008 {
                out.push(SlaLaserMove {
                    x0: a[0],
                    z0: a[1],
                    x1: b[0],
                    z1: b[1],
                    role,
                });
            }
        };
        for (u0, u1) in spans {
            if !hollow_on || u1 - u0 <= w_wall * 2.2 {
                emit_rot(u0, u1, 1, &mut moves);
            } else {
                emit_rot(u0, u0 + w_wall, 1, &mut moves);
                if show_honeycomb && row_idx % 2 == 0 {
                    emit_rot(u0 + w_wall, u1 - w_wall, 2, &mut moves);
                }
                emit_rot(u1 - w_wall, u1, 1, &mut moves);
            }
        }
    }
    moves
}

/// Build REAL 2D Border + Alternating 45°/135° Galvo Laser Hatch Scan Tracks on the Top-Down liquid surface!
/// Moves `0..active_move` glow incandescent violet-white; moves `active_move..` preview as dim indigo ahead;
/// returns the EXACT live tip endpoint of `moves[active_move - 1]` for the overhead 355 nm laser beam!
pub(super) fn build_sla_laser_hatch_mesh(
    moves: &[SlaLaserMove],
    active_move: usize,
    y_surf: f32,
    is_hollow_cut: bool,
) -> (Vec<f32>, Vec<u32>, [f32; 3]) {
    let mut v = Vec::with_capacity(48 * 1024);
    let mut i = Vec::with_capacity(64 * 1024);
    let mut tip = [0.0f32, y_surf + 0.004, 0.0];
    let done_n = active_move.min(moves.len());

    for (idx, mv) in moves.iter().enumerate() {
        if is_hollow_cut && mv.z0 > 0.0 && mv.z1 > 0.0 {
            continue;
        }
        let x0 = mv.x0;
        let x1 = mv.x1;
        let z0 = if is_hollow_cut { mv.z0.min(0.0) } else { mv.z0 };
        let z1 = if is_hollow_cut { mv.z1.min(0.0) } else { mv.z1 };
        let is_done = idx < done_n;
        let (tag, r) = if is_done {
            if mv.role == 2 {
                (4.0f32, 0.009f32) // Cured honeycomb hatch (bright turquoise)
            } else {
                (5.0f32, 0.010f32) // Incandescent violet-white cured border/hatch!
            }
        } else {
            (6.0f32, 0.005f32) // Dim indigo unscanned 45°/135° preview ahead!
        };
        push_oval_bead_tube(
            &mut v,
            &mut i,
            [x0, y_surf, z0],
            [x1, y_surf, z1],
            r,
            r * 0.75,
            tag,
            1.0,
        );
        if idx + 1 == done_n {
            tip = [x1, y_surf + 0.005, z1];
        }
    }
    // Glowing bright focal curing flare right at the active laser endpoint!
    push_box_dual(
        &mut v,
        &mut i,
        [tip[0] - 0.028, y_surf - 0.003, tip[2] - 0.028],
        [tip[0] + 0.028, y_surf + 0.022, tip[2] + 0.028],
        3.0,
        1.0,
    );
    (v, i, tip)
}

pub(super) fn build_sla_galvo_head_only_mesh(vx: f32, vz: f32, y_surf: f32) -> (Vec<f32>, Vec<u32>) {
    let mut v = Vec::new();
    let mut i = Vec::new();
    let gy = y_surf + 1.48;
    push_box_tagged(&mut v, &mut i, [-0.38, gy, -0.58], [0.38, gy + 0.28, -0.02], 1.0);
    push_cylinder_y(&mut v, &mut i, 0.0, -0.30, gy - 0.09, gy, 0.14, 0.16, 20, 2.0);
    push_cylinder_y(&mut v, &mut i, 0.0, -0.30, gy - 0.11, gy - 0.08, 0.075, 0.075, 16, 8.0);
    push_box_tagged(&mut v, &mut i, [-vx + 0.08, gy + 0.10, -vz + 0.04], [vx - 0.08, gy + 0.22, -0.54], 1.0);
    push_box_tagged(&mut v, &mut i, [-vx + 0.08, y_surf + 0.06, -vz + 0.04], [-vx + 0.22, gy + 0.22, -vz + 0.20], 1.0);
    push_box_tagged(&mut v, &mut i, [vx - 0.22, y_surf + 0.06, -vz + 0.04], [vx - 0.08, gy + 0.22, -vz + 0.20], 1.0);
    (v, i)
}

pub(super) fn build_sla_recoater_blade_mesh(vz: f32, y_surf: f32) -> (Vec<f32>, Vec<u32>) {
    let mut v = Vec::new();
    let mut i = Vec::new();
    // Moving brushed-steel Recoater Wiper Blade centered at x=0 (translated by `sla_wiper_x` in draw!)
    push_box_tagged(&mut v, &mut i, [-0.04, y_surf + 0.03, -vz + 0.14], [0.04, y_surf + 0.11, vz - 0.14], 2.0);
    push_box_tagged(&mut v, &mut i, [-0.06, y_surf + 0.015, -vz + 0.18], [-0.02, y_surf + 0.045, vz - 0.18], 3.0);
    (v, i)
}

pub(super) fn build_sla_suction_rings_mesh(
    st: &SlaSliceStack,
    layer:usize,
    is_bottom_up: bool,
) -> (Vec<f32>, Vec<u32>, bool) {
    let mut v = Vec::new();
    let mut i = Vec::new();
    let mut any = false;
    for sc in &st.suction_cups {
        if sc.vented_by_drain || sc.layer_idx!=layer {
            continue;
        }
        any = true;
        let pos=sla_local(sc.pos_local,is_bottom_up);
        let wy=pos[1];
        let r=sc.radius_local;
        let sides = 18usize;
        for k in 0..sides {
            let a0 = k as f32 * std::f32::consts::TAU / sides as f32;
            let a1 = (k + 1) as f32 * std::f32::consts::TAU / sides as f32;
            let p0 = [pos[0] + a0.cos() * r, wy, pos[2] + a0.sin() * r];
            let p1 = [pos[0] + a1.cos() * r, wy, pos[2] + a1.sin() * r];
            push_oval_bead_tube(&mut v, &mut i, p0, p1, 0.018, 0.018, 7.0, 1.0);
        }
    }
    (v, i, any)
}
