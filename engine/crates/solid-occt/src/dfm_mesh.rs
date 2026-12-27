//! Pure-Rust binary STL / `SM3D` v2 `.meshbin` reader/writer & real mesh-level DFM
//! geometry transformations (isotropic shrinkage scaling, Z-axis draft-angle vertex taper,
//! volume-preserving Taubin crease-edge fillet smoothing) for Tool 50 & Tool 51.

use std::collections::HashMap;
use std::path::Path;

pub const SM3D_MAGIC: &[u8; 4] = b"SM3D";
pub const SM3D_VERSION_MM: u32 = 2;

type QKey = (i64, i64, i64);

#[derive(Debug, Clone)]
pub struct MeshSummary {
    pub tri_count: usize,
    pub bbox_min: [f64; 3],
    pub bbox_max: [f64; 3],
    pub dims_mm: [f64; 3],
    pub volume_cm3: f64,
}

/// Read triangles in millimeter coordinates from any `SM3D` (v1 meters or v2 mm) or binary/ASCII `.stl`.
pub fn read_triangles_mm(path: &Path) -> Result<Vec<[[f64; 3]; 3]>, String> {
    solid_ingest::indexed_mesh::read_mm(path)
}

pub fn summarize_tris(tris: &[[[f64; 3]; 3]]) -> MeshSummary {
    let mut bmin = [f64::INFINITY; 3];
    let mut bmax = [f64::NEG_INFINITY; 3];
    let mut signed_vol6 = 0.0_f64;

    for &[p0, p1, p2] in tris {
        for p in [p0, p1, p2] {
            for k in 0..3 {
                bmin[k] = bmin[k].min(p[k]);
                bmax[k] = bmax[k].max(p[k]);
            }
        }
        let cx = p1[1] * p2[2] - p1[2] * p2[1];
        let cy = p1[2] * p2[0] - p1[0] * p2[2];
        let cz = p1[0] * p2[1] - p1[1] * p2[0];
        signed_vol6 += p0[0] * cx + p0[1] * cy + p0[2] * cz;
    }

    if tris.is_empty() {
        bmin = [0.0; 3];
        bmax = [0.0; 3];
    }
    let dims_mm = [
        (bmax[0] - bmin[0]).max(0.0),
        (bmax[1] - bmin[1]).max(0.0),
        (bmax[2] - bmin[2]).max(0.0),
    ];
    let vol_cm3 = (signed_vol6.abs() / 6.0) / 1000.0;
    MeshSummary {
        tri_count: tris.len(),
        bbox_min: bmin,
        bbox_max: bmax,
        dims_mm,
        volume_cm3: vol_cm3,
    }
}

/// Write binary STL in millimeters.
pub fn write_binary_stl(tris: &[[[f64; 3]; 3]], out_path: &Path) -> Result<(), String> {
    if let Some(parent) = out_path.parent() {
        std::fs::create_dir_all(parent).map_err(|e| e.to_string())?;
    }
    let mut buf = Vec::with_capacity(84 + tris.len() * 50);
    let mut hdr = [0u8; 80];
    let tag = b"solid-occt v2.3 binary STL (mm)";
    hdr[..tag.len()].copy_from_slice(tag);
    buf.extend_from_slice(&hdr);
    buf.extend_from_slice(&(tris.len() as u32).to_le_bytes());

    for &[p0, p1, p2] in tris {
        let n = face_normal(p0, p1, p2);
        for c in n {
            buf.extend_from_slice(&(c as f32).to_le_bytes());
        }
        for p in [p0, p1, p2] {
            for c in p {
                buf.extend_from_slice(&(c as f32).to_le_bytes());
            }
        }
        buf.extend_from_slice(&0u16.to_le_bytes());
    }
    std::fs::write(out_path, buf)
        .map_err(|e| format!("Failed writing STL {}: {}", out_path.display(), e))
}

/// Bake millimeter triangles to exact `SM3D` v2 `.meshbin` with 52-degree crease-smoothed normals.
pub fn write_sm3d_v2_meshbin(tris: &[[[f64; 3]; 3]], out_path: &Path) -> Result<usize, String> {
    if let Some(parent) = out_path.parent() {
        std::fs::create_dir_all(parent).map_err(|e| e.to_string())?;
    }
    let cos_crease = 52.0_f64.to_radians().cos();
    let mut face_norms: Vec<([f64; 3], f64)> = Vec::with_capacity(tris.len());
    let mut vert_faces: HashMap<QKey, Vec<usize>> = HashMap::with_capacity(tris.len());

    let qkey = |p: [f64; 3]| -> QKey {
        (
            (p[0] * 1000.0).round() as i64,
            (p[1] * 1000.0).round() as i64,
            (p[2] * 1000.0).round() as i64,
        )
    };

    for (ti, &[p0, p1, p2]) in tris.iter().enumerate() {
        let u = [p1[0] - p0[0], p1[1] - p0[1], p1[2] - p0[2]];
        let v = [p2[0] - p0[0], p2[1] - p0[1], p2[2] - p0[2]];
        let cx = u[1] * v[2] - u[2] * v[1];
        let cy = u[2] * v[0] - u[0] * v[2];
        let cz = u[0] * v[1] - u[1] * v[0];
        let len = (cx * cx + cy * cy + cz * cz).sqrt();
        let n = if len > 1e-12 {
            [cx / len, cy / len, cz / len]
        } else {
            [0.0, 0.0, 1.0]
        };
        face_norms.push((n, len));
        for p in [p0, p1, p2] {
            vert_faces.entry(qkey(p)).or_default().push(ti);
        }
    }

    let mut buf = Vec::with_capacity(12 + tris.len() * 72);
    buf.extend_from_slice(SM3D_MAGIC);
    buf.extend_from_slice(&SM3D_VERSION_MM.to_le_bytes());
    buf.extend_from_slice(&(tris.len() as u32).to_le_bytes());

    for (ti, &tri) in tris.iter().enumerate() {
        let (fn_vec, _) = face_norms[ti];
        for p in tri {
            let mut sx = 0.0_f64;
            let mut sy = 0.0_f64;
            let mut sz = 0.0_f64;
            if let Some(list) = vert_faces.get(&qkey(p)) {
                for &adj in list {
                    let (an, aw) = face_norms[adj];
                    let dot = fn_vec[0] * an[0] + fn_vec[1] * an[1] + fn_vec[2] * an[2];
                    if dot >= cos_crease {
                        sx += an[0] * aw;
                        sy += an[1] * aw;
                        sz += an[2] * aw;
                    }
                }
            }
            let sl = (sx * sx + sy * sy + sz * sz).sqrt();
            let (nx, ny, nz) = if sl > 1e-12 {
                (sx / sl, sy / sl, sz / sl)
            } else {
                (fn_vec[0], fn_vec[1], fn_vec[2])
            };
            for val in [
                p[0] as f32,
                p[1] as f32,
                p[2] as f32,
                nx as f32,
                ny as f32,
                nz as f32,
            ] {
                buf.extend_from_slice(&val.to_le_bytes());
            }
        }
    }

    std::fs::write(out_path, buf)
        .map_err(|e| format!("Failed writing meshbin {}: {}", out_path.display(), e))?;
    Ok(tris.len())
}

/// Apply the same measured part edit used in Studio. Only mold tool
/// compensation scales the result. This step never changes the finished part.
pub fn apply_mesh_dfm_transform(
    tris:&[[[f64;3];3]], process:&str,draft:f64,radius:f64,shell:f64,shrink:f64,
)->Result<(Vec<[[f64;3];3]>,Vec<String>),String>{
    use solid_geometry::dfm::{self,Recipe,Method};
    let mut ops=Vec::new();
    let mut mesh=tris.iter().map(|t|t.map(|p|p.map(|x|x as f32))).collect::<Vec<_>>();
    if radius>0. || draft>0. || shell>0. {
        let method=if process=="cnc"{Method::ThreeAxisR3}else{Method::Mold};
        let recipe=Recipe{method,radius_mm:radius as f32,draft_deg:draft as f32,
            shell_mm:shell as f32,through:false,target:None};
        let (result,rep)=dfm::manufacture(&mesh,recipe)?;
        if radius>0.{ops.push(format!("Measured {} corners at R{radius:.3} mm",rep.radii.len()));}
        if draft>0.{ops.push(format!("Measured draft {:.3} deg",rep.draft_deg));}
        if shell>0.{ops.push(format!("Measured open-core floor {:.3} mm",rep.wall_after_mm.ok_or("Wall not measured")?));}
        mesh=result;
    }
    if shrink>0. {
        let (lo,hi)=solid_geometry::bounds(&mesh)?;
        let scale=1.+shrink/100.;
        for p in mesh.iter_mut().flatten(){
            for i in 0..3{
                let ctr=(lo[i] as f64+hi[i] as f64)*0.5;
                p[i]=(ctr+(p[i] as f64-ctr)*scale) as f32;
            }
        }
        ops.push(format!("IsotropicShrinkageScale(shrinkage_pct={shrink:.3},scale={scale:.5})"));
    }
    Ok((mesh.into_iter().map(|t|t.map(|p|p.map(f64::from))).collect(),ops))
}

/// Count unshared boundary edges at `0.0001 mm` coordinate quantization (`0` => closed watertight manifold).
pub fn count_boundary_edges_mm(tris: &[[[f64; 3]; 3]]) -> usize {
    type QuantPt = (i64, i64, i64);
    let q = |p: [f64; 3]| -> QuantPt {
        (
            (p[0] * 10_000.0).round() as i64,
            (p[1] * 10_000.0).round() as i64,
            (p[2] * 10_000.0).round() as i64,
        )
    };
    let mut counts: HashMap<(QuantPt, QuantPt), usize> =
        HashMap::with_capacity(tris.len() * 2);
    for tri in tris {
        let v = [q(tri[0]), q(tri[1]), q(tri[2])];
        for (a, b) in [(v[0], v[1]), (v[1], v[2]), (v[2], v[0])] {
            let key = if a <= b { (a, b) } else { (b, a) };
            *counts.entry(key).or_insert(0) += 1;
        }
    }
    counts.values().filter(|&&c| c == 1).count()
}

fn face_normal(p0: [f64; 3], p1: [f64; 3], p2: [f64; 3]) -> [f64; 3] {
    let u = [p1[0] - p0[0], p1[1] - p0[1], p1[2] - p0[2]];
    let v = [p2[0] - p0[0], p2[1] - p0[1], p2[2] - p0[2]];
    let cx = u[1] * v[2] - u[2] * v[1];
    let cy = u[2] * v[0] - u[0] * v[2];
    let cz = u[0] * v[1] - u[1] * v[0];
    let len = (cx * cx + cy * cy + cz * cz).sqrt();
    if len > 1e-12 {
        [cx / len, cy / len, cz / len]
    } else {
        [0.0, 0.0, 1.0]
    }
}
