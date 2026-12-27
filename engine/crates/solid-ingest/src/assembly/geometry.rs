//! Geometry checks before and after millimetre vertex packing.
use super::{atomic_write, is_hardware, Result, SM3D_MAGIC, SM3D_VERSION_MM};
use solid_domain::PartGeometryMetrics;
use std::{collections::HashMap, path::Path};

pub fn compute_part_metrics(
    tris_mm: &[[[f64; 3]; 3]],
    part_id: &str,
    _source_path: &str,
) -> PartGeometryMetrics {
    let mut bmin = [f64::MAX; 3];
    let mut bmax = [f64::MIN; 3];
    let mut area_sum = 0.0_f64;
    let mut area_centroid = [0.0_f64; 3];

    for tri in tris_mm {
        let [a, b, c] = *tri;
        for p in [a, b, c] {
            for k in 0..3 {
                bmin[k] = bmin[k].min(p[k]);
                bmax[k] = bmax[k].max(p[k]);
            }
        }
        let u = [b[0] - a[0], b[1] - a[1], b[2] - a[2]];
        let v = [c[0] - a[0], c[1] - a[1], c[2] - a[2]];
        let cr = [
            u[1] * v[2] - u[2] * v[1],
            u[2] * v[0] - u[0] * v[2],
            u[0] * v[1] - u[1] * v[0],
        ];
        let tri_area = 0.5 * (cr[0] * cr[0] + cr[1] * cr[1] + cr[2] * cr[2]).sqrt();
        area_sum += tri_area;
        let tc = [
            (a[0] + b[0] + c[0]) / 3.0,
            (a[1] + b[1] + c[1]) / 3.0,
            (a[2] + b[2] + c[2]) / 3.0,
        ];
        for k in 0..3 {
            area_centroid[k] += tc[k] * tri_area;
        }
    }

    if tris_mm.is_empty() {
        bmin = [0.0; 3];
        bmax = [0.0; 3];
    }

    let size = [
        (bmax[0] - bmin[0]).max(0.0),
        (bmax[1] - bmin[1]).max(0.0),
        (bmax[2] - bmin[2]).max(0.0),
    ];
    let centroid = if area_sum > 1e-9 {
        [
            area_centroid[0] / area_sum,
            area_centroid[1] / area_sum,
            area_centroid[2] / area_sum,
        ]
    } else {
        [
            (bmin[0] + bmax[0]) * 0.5,
            (bmin[1] + bmax[1]) * 0.5,
            (bmin[2] + bmax[2]) * 0.5,
        ]
    };

    // P1-08: Translation-invariant signed tetrahedral volume (subtract centroid first!)
    // + exact boundary-edge manifold check at 0.0001 mm quantization + geometry digest.
    type QuantPt = (i64, i64, i64);
    let mut signed_vol6 = 0.0_f64;
    let mut edge_counts: HashMap<(QuantPt, QuantPt), (usize, i32)> =
        HashMap::with_capacity(tris_mm.len() * 2);
    let q_pt = |p: [f64; 3]| -> (i64, i64, i64) {
        (
            (p[0] * 10_000.0).round() as i64,
            (p[1] * 10_000.0).round() as i64,
            (p[2] * 10_000.0).round() as i64,
        )
    };
    for tri in tris_mm {
        let a = [
            tri[0][0] - centroid[0],
            tri[0][1] - centroid[1],
            tri[0][2] - centroid[2],
        ];
        let b = [
            tri[1][0] - centroid[0],
            tri[1][1] - centroid[1],
            tri[1][2] - centroid[2],
        ];
        let c = [
            tri[2][0] - centroid[0],
            tri[2][1] - centroid[1],
            tri[2][2] - centroid[2],
        ];
        let bx_cy = b[1] * c[2] - b[2] * c[1];
        let bx_cz = b[2] * c[0] - b[0] * c[2];
        let bx_cx = b[0] * c[1] - b[1] * c[0];
        signed_vol6 += a[0] * bx_cy + a[1] * bx_cz + a[2] * bx_cx;

        let qv = [q_pt(tri[0]), q_pt(tri[1]), q_pt(tri[2])];
        for (e0, e1) in [(qv[0], qv[1]), (qv[1], qv[2]), (qv[2], qv[0])] {
            let key = if e0 <= e1 { (e0, e1) } else { (e1, e0) };
            let edge = edge_counts.entry(key).or_default();
            edge.0 += 1;
            edge.1 += if e0 < e1 { 1 } else { -1 };
        }
    }
    let boundary_edges = edge_counts.values().filter(|&&c| c != (2, 0)).count();
    let is_watertight = boundary_edges == 0 && tris_mm.len() >= 4 && signed_vol6 > 1e-9;

    let z_floor = bmin[2] + 0.5;
    let mut overhang_area = 0.;
    for tri in tris_mm {
        let [a, b, c] = *tri;
        let min_tz = a[2].min(b[2]).min(c[2]);
        if min_tz <= z_floor {
            continue;
        }
        let u = [b[0] - a[0], b[1] - a[1], b[2] - a[2]];
        let v = [c[0] - a[0], c[1] - a[1], c[2] - a[2]];
        let cr = [
            u[1] * v[2] - u[2] * v[1],
            u[2] * v[0] - u[0] * v[2],
            u[0] * v[1] - u[1] * v[0],
        ];
        let len = (cr[0] * cr[0] + cr[1] * cr[1] + cr[2] * cr[2]).sqrt();
        if len > 1e-12 && (cr[2] / len) < -0.707 {
            overhang_area += 0.5 * len;
        }
    }

    let surface_area_cm2 = area_sum / 100.;
    let raw_vol_cm3 = (signed_vol6.abs() / 6.0) / 1000.0;
    let bbox_vol_cm3 = (size[0] * size[1] * size[2]) / 1000.0;
    // Zero denotes an unmeasurable volume. A sheet thickness requires a
    // design decision and may never come from the bounding box.
    let volume_cm3 = if is_watertight && raw_vol_cm3 <= bbox_vol_cm3 + 1e-5 {
        raw_vol_cm3
    } else {
        0.
    };

    let max_dim = size[0].max(size[1]).max(size[2]);
    let min_dim = size[0].min(size[1]).min(size[2]);
    let overhang_ratio = (overhang_area / area_sum.max(1e-9)).clamp(0., 1.) as f32;

    let is_tiny_hardware = is_hardware(part_id, volume_cm3, max_dim as f32, min_dim as f32);
    let is_thin_shell = !is_tiny_hardware
        && ((surface_area_cm2 > 80.0 && (volume_cm3 / surface_area_cm2.max(1e-3)) < 0.42)
            || (max_dim > 130.0 && bbox_vol_cm3 > 100.0 && (volume_cm3 / bbox_vol_cm3) < 0.28));

    let geom_sha = compute_tris_geometry_sha256(tris_mm);

    PartGeometryMetrics {
        bbox_min_mm: [bmin[0] as f32, bmin[1] as f32, bmin[2] as f32],
        bbox_max_mm: [bmax[0] as f32, bmax[1] as f32, bmax[2] as f32],
        bbox_size_mm: [size[0] as f32, size[1] as f32, size[2] as f32],
        centroid_mm: [centroid[0] as f32, centroid[1] as f32, centroid[2] as f32],
        volume_cm3,
        surface_area_cm2,
        tri_count: tris_mm.len(),
        overhang_ratio,
        is_thin_shell,
        is_outer_cover: false,
        is_tiny_hardware,
        is_watertight,
        boundary_edges,
        geometry_sha256: Some(geom_sha),
        mesh_sha256: Some(crate::indexed_mesh::mesh_digest(tris_mm)),
    }
}

/// Deterministic SHA-256 digest of triangle geometry (invariant under triangle reordering).
pub fn compute_tris_geometry_sha256(tris_mm: &[[[f64; 3]; 3]]) -> String {
    use sha2::{Digest, Sha256};
    let mut keys: Vec<[(i64, i64, i64); 3]> = tris_mm
        .iter()
        .map(|t| {
            let mut v = [
                (
                    (t[0][0] * 1000.0).round() as i64,
                    (t[0][1] * 1000.0).round() as i64,
                    (t[0][2] * 1000.0).round() as i64,
                ),
                (
                    (t[1][0] * 1000.0).round() as i64,
                    (t[1][1] * 1000.0).round() as i64,
                    (t[1][2] * 1000.0).round() as i64,
                ),
                (
                    (t[2][0] * 1000.0).round() as i64,
                    (t[2][1] * 1000.0).round() as i64,
                    (t[2][2] * 1000.0).round() as i64,
                ),
            ];
            v.sort_unstable();
            v
        })
        .collect();
    keys.sort_unstable();
    let mut hasher = Sha256::new();
    for tri in keys {
        for (x, y, z) in tri {
            hasher.update(x.to_le_bytes());
            hasher.update(y.to_le_bytes());
            hasher.update(z.to_le_bytes());
        }
    }
    crate::hex_encode(&hasher.finalize())
}

/// Export world-space millimeter triangles to exact `SM3D` `version = 2` binary format without triangle decimation:
/// `[0..4] "SM3D" | [4..8] u32 version=2 | [8..12] u32 num_triangles | 3*N*(6*f32)`.
pub fn export_sm3d_v2_mm(tris_mm: &[[[f64; 3]; 3]], out_path: &Path) -> Result<usize> {
    // Preserve every triangle. Positions and normals are stored as f32.
    let sampled = tris_mm;

    let ntri = sampled.len();
    let cos_crease = 52.0_f64.to_radians().cos();

    // Quantize vertices on 0.01 mm grid to compute 52-degree smooth crease normals.
    let mut face_normals: Vec<([f64; 3], f64)> = Vec::with_capacity(ntri);
    let mut vert_faces: HashMap<(i32, i32, i32), Vec<usize>> = HashMap::with_capacity(ntri);

    let qkey = |p: [f64; 3]| -> (i32, i32, i32) {
        (
            (p[0] * 100.0).round() as i32,
            (p[1] * 100.0).round() as i32,
            (p[2] * 100.0).round() as i32,
        )
    };

    for (ti, &[a, b, c]) in sampled.iter().enumerate() {
        let u = [b[0] - a[0], b[1] - a[1], b[2] - a[2]];
        let v = [c[0] - a[0], c[1] - a[1], c[2] - a[2]];
        let nx = u[1] * v[2] - u[2] * v[1];
        let ny = u[2] * v[0] - u[0] * v[2];
        let nz = u[0] * v[1] - u[1] * v[0];
        let area2 = (nx * nx + ny * ny + nz * nz).sqrt();
        let fn_vec = if area2 > 1e-12 {
            [nx / area2, ny / area2, nz / area2]
        } else {
            [0.0, 0.0, 1.0]
        };
        face_normals.push((fn_vec, area2));
        for p in [a, b, c] {
            vert_faces.entry(qkey(p)).or_default().push(ti);
        }
    }

    let mut buf = Vec::with_capacity(12 + ntri * 72);
    buf.extend_from_slice(SM3D_MAGIC);
    buf.extend_from_slice(&SM3D_VERSION_MM.to_le_bytes());
    buf.extend_from_slice(&(ntri as u32).to_le_bytes());

    for (ti, &tri) in sampled.iter().enumerate() {
        let (fn_vec, _) = face_normals[ti];
        for p in tri {
            let mut sx = 0.0_f64;
            let mut sy = 0.0_f64;
            let mut sz = 0.0_f64;
            if let Some(adj) = vert_faces.get(&qkey(p)) {
                for &ati in adj {
                    let (afn, aw) = face_normals[ati];
                    let dot = fn_vec[0] * afn[0] + fn_vec[1] * afn[1] + fn_vec[2] * afn[2];
                    if dot >= cos_crease {
                        sx += afn[0] * aw;
                        sy += afn[1] * aw;
                        sz += afn[2] * aw;
                    }
                }
            }
            let sl = (sx * sx + sy * sy + sz * sz).sqrt();
            let (nx, ny, nz) = if sl > 1e-12 {
                (sx / sl, sy / sl, sz / sl)
            } else {
                (fn_vec[0], fn_vec[1], fn_vec[2])
            };
            for v in [
                p[0] as f32,
                p[1] as f32,
                p[2] as f32,
                nx as f32,
                ny as f32,
                nz as f32,
            ] {
                buf.extend_from_slice(&v.to_le_bytes());
            }
        }
    }

    atomic_write(out_path, &buf)?;
    Ok(ntri)
}
