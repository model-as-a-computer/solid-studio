//! Pure-Rust Binary 3D Mesh (`SM3D` `.meshbin`) & Vertex Field (`SMFD` `.mfield`)
//! Serializer & Validator shared between `sw-engine` (ADR-13) and Makepad `solid_studio` (ADR-12).

use crate::fast_flow::ShellMesh;
use std::collections::HashMap;
use std::path::Path;

pub const MESHBIN_MAGIC: &[u8; 4] = b"SM3D";
pub const MFIELD_MAGIC: &[u8; 4] = b"SMFD";
pub const FORMAT_VERSION: u32 = 1;

#[derive(Debug, Clone)]
pub struct MeshbinHeader {
    pub version: u32,
    pub num_triangles: u32,
    pub size_bytes: u64,
}

#[derive(Debug, Clone)]
pub struct MfieldHeader {
    pub version: u32,
    pub num_vertices: u32,
    pub num_gates: u32,
    pub total_fill_time_s: f32,
    pub peak_clamping_ton: f32,
    pub peak_temp_c: f32,
    pub cycle_time_s: f32,
    pub size_bytes: u64,
}

/// Export `ShellMesh` (in mm) to the exact little-endian `SM3D` binary format in meters
/// with 52-degree smooth crease vertex normals:
/// - `[0..4]` magic `"SM3D"`
/// - `[4..8]` `u32 version = 1`
/// - `[8..12]` `u32 num_triangles`
/// - `[12..]` `num_triangles * 3` vertices, each `6 x f32` `(px, py, pz, nx, ny, nz)` in meters.
pub fn export_m02_meshbin(mesh: &ShellMesh, out_path: &Path) -> Result<MeshbinHeader, String> {
    if let Some(parent) = out_path.parent() {
        std::fs::create_dir_all(parent).map_err(|e| e.to_string())?;
    }

    let ntri = mesh.triangles.len();
    let cos_crease = 52.0_f64.to_radians().cos();

    let mut face_normals: Vec<([f64; 3], f64)> = Vec::with_capacity(ntri);
    let mut vert_faces: HashMap<u32, Vec<usize>> = HashMap::with_capacity(mesh.vertices_mm.len());

    for (ti, &[a, b, c]) in mesh.triangles.iter().enumerate() {
        let p0 = mesh.vertices_mm[a as usize];
        let p1 = mesh.vertices_mm[b as usize];
        let p2 = mesh.vertices_mm[c as usize];
        let u = [p1[0] - p0[0], p1[1] - p0[1], p1[2] - p0[2]];
        let v = [p2[0] - p0[0], p2[1] - p0[1], p2[2] - p0[2]];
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
        for vid in [a, b, c] {
            vert_faces.entry(vid).or_default().push(ti);
        }
    }

    let mut buf = Vec::with_capacity(12 + ntri * 3 * 24);
    buf.extend_from_slice(MESHBIN_MAGIC);
    buf.extend_from_slice(&FORMAT_VERSION.to_le_bytes());
    buf.extend_from_slice(&(ntri as u32).to_le_bytes());

    for (ti, &tri) in mesh.triangles.iter().enumerate() {
        let (fn_vec, _) = face_normals[ti];
        for vid in tri {
            let p_mm = mesh.vertices_mm[vid as usize];
            let mut sx = 0.0_f64;
            let mut sy = 0.0_f64;
            let mut sz = 0.0_f64;
            if let Some(adj_list) = vert_faces.get(&vid) {
                for &adj_ti in adj_list {
                    let (afn, aw) = face_normals[adj_ti];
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
            let vals: [f32; 6] = [
                (p_mm[0] / 1000.0) as f32,
                (p_mm[1] / 1000.0) as f32,
                (p_mm[2] / 1000.0) as f32,
                nx as f32,
                ny as f32,
                nz as f32,
            ];
            for val in vals {
                buf.extend_from_slice(&val.to_le_bytes());
            }
        }
    }

    atomic_write(out_path, &buf)?;
    Ok(MeshbinHeader {
        version: FORMAT_VERSION,
        num_triangles: ntri as u32,
        size_bytes: buf.len() as u64,
    })
}

/// Write exact little-endian `SMFD` binary 3D vertex field file (`.mfield`):
/// - `[0..4]` magic `"SMFD"`
/// - `[4..8]` `u32 version = 1`
/// - `[8..12]` `u32 num_vertices` (`num_triangles * 3`)
/// - `[12..16]` `u32 num_gates`
/// - `[16..20]` `f32 total_fill_time_s`
/// - `[20..24]` `f32 peak_clamping_ton`
/// - `[24..28]` `f32 peak_temp_c`
/// - `[28..32]` `f32 cycle_time_s`
/// - `[32..]` `num_vertices` records of `3 x f32`: `(fill_time_norm [0..1], temp_c, pressure_mpa)`
pub fn write_mfield_binary(
    out_path: &Path,
    num_gates: u32,
    total_fill_time_s: f32,
    peak_clamping_ton: f32,
    peak_temp_c: f32,
    cycle_time_s: f32,
    vertex_fields: &[[f32; 3]],
) -> Result<MfieldHeader, String> {
    if let Some(parent) = out_path.parent() {
        std::fs::create_dir_all(parent).map_err(|e| e.to_string())?;
    }
    let nverts = vertex_fields.len() as u32;
    let mut buf = Vec::with_capacity(32 + vertex_fields.len() * 12);
    buf.extend_from_slice(MFIELD_MAGIC);
    buf.extend_from_slice(&FORMAT_VERSION.to_le_bytes());
    buf.extend_from_slice(&nverts.to_le_bytes());
    buf.extend_from_slice(&num_gates.to_le_bytes());
    buf.extend_from_slice(&total_fill_time_s.to_le_bytes());
    buf.extend_from_slice(&peak_clamping_ton.to_le_bytes());
    buf.extend_from_slice(&peak_temp_c.to_le_bytes());
    buf.extend_from_slice(&cycle_time_s.to_le_bytes());

    for &[fill_norm, temp_c, press_mpa] in vertex_fields {
        buf.extend_from_slice(&fill_norm.clamp(0.0, 1.0).to_le_bytes());
        buf.extend_from_slice(&temp_c.to_le_bytes());
        buf.extend_from_slice(&press_mpa.to_le_bytes());
    }

    atomic_write(out_path, &buf)?;
    Ok(MfieldHeader {
        version: FORMAT_VERSION,
        num_vertices: nverts,
        num_gates,
        total_fill_time_s,
        peak_clamping_ton,
        peak_temp_c,
        cycle_time_s,
        size_bytes: buf.len() as u64,
    })
}

/// Validate a binary `SM3D` `.meshbin` file header & exact byte length.
pub fn validate_meshbin(path: &Path) -> Result<MeshbinHeader, String> {
    let data = std::fs::read(path).map_err(|e| format!("Failed reading {}: {}", path.display(), e))?;
    if data.len() < 12 || &data[0..4] != MESHBIN_MAGIC {
        return Err(format!("Invalid SM3D meshbin header in {}", path.display()));
    }
    let version = u32::from_le_bytes([data[4], data[5], data[6], data[7]]);
    let num_triangles = u32::from_le_bytes([data[8], data[9], data[10], data[11]]);
    if version!=FORMAT_VERSION || num_triangles==0{return Err("Unsupported or empty SM3D reference mesh".into())}
    let expected = 12usize + num_triangles as usize * 72;
    if data.len() != expected {
        return Err(format!(
            "SM3D size mismatch in {}: got {}, expected {}",
            path.display(),
            data.len(),
            expected
        ));
    }
    if data[12..].chunks_exact(4).any(|s|!f32::from_le_bytes(s.try_into().unwrap()).is_finite()){
        return Err("Invalid floating point value in SM3D mesh".into())
    }
    Ok(MeshbinHeader {
        version,
        num_triangles,
        size_bytes: data.len() as u64,
    })
}

/// Validate a binary `SMFD` `.mfield` file header & exact byte length.
pub fn validate_mfield(path: &Path) -> Result<MfieldHeader, String> {
    let data = std::fs::read(path).map_err(|e| format!("Failed reading {}: {}", path.display(), e))?;
    if data.len() < 32 || &data[0..4] != MFIELD_MAGIC {
        return Err(format!("Invalid SMFD mfield header in {}", path.display()));
    }
    let version = u32::from_le_bytes([data[4], data[5], data[6], data[7]]);
    let num_vertices = u32::from_le_bytes([data[8], data[9], data[10], data[11]]);
    let num_gates = u32::from_le_bytes([data[12], data[13], data[14], data[15]]);
    let total_fill_time_s = f32::from_le_bytes([data[16], data[17], data[18], data[19]]);
    let peak_clamping_ton = f32::from_le_bytes([data[20], data[21], data[22], data[23]]);
    let peak_temp_c = f32::from_le_bytes([data[24], data[25], data[26], data[27]]);
    let cycle_time_s = f32::from_le_bytes([data[28], data[29], data[30], data[31]]);
    // SMFD 2 stores sampled p_rgh, T and normalized threshold crossing.
    // Cells which never fill use -1. The reserved clamp and cycle slots
    // must be zero because this solve has neither a machine nor cooling.
    let summary=match version{
        1=>peak_clamping_ton.is_finite() && peak_clamping_ton>0. && cycle_time_s.is_finite() && cycle_time_s>=total_fill_time_s,
        2=>peak_clamping_ton==0. && cycle_time_s==0.,
        _=>false,
    };
    if !summary || num_vertices==0 || num_vertices%3!=0 || num_gates==0 ||
        !total_fill_time_s.is_finite() || total_fill_time_s<=0. || !peak_temp_c.is_finite() || peak_temp_c<=0.{
        return Err("Invalid SMFD version, counts or measurements".into())
    }
    let expected = 32usize + (num_vertices as usize) * 12;
    if data.len() != expected {
        return Err(format!(
            "SMFD size mismatch in {}: got {}, expected {}",
            path.display(),
            data.len(),
            expected
        ));
    }
    for point in data[32..].chunks_exact(12){
        let read=|i:usize|f32::from_le_bytes(point[i..i+4].try_into().unwrap());
        let (arrival,temperature,pressure)=(read(0),read(4),read(8));
        if (!(0.0..=1.0).contains(&arrival) && !(version==2 && arrival== -1.)) || !temperature.is_finite() || temperature< -273.15 ||
            !pressure.is_finite() || version==1 && pressure<0.{
            return Err("Invalid arrival time, temperature or pressure in SMFD".into())
        }
    }
    Ok(MfieldHeader {
        version,
        num_vertices,
        num_gates,
        total_fill_time_s,
        peak_clamping_ton,
        peak_temp_c,
        cycle_time_s,
        size_bytes: data.len() as u64,
    })
}

pub(crate) fn atomic_write(target: &Path, bytes: &[u8]) -> Result<(), String> {
    let fname = target
        .file_name()
        .map(|s| s.to_string_lossy().to_string())
        .unwrap_or_else(|| "out.bin".to_string());
    use std::io::Write;
    use std::sync::atomic::{AtomicU64,Ordering};
    static SEQ:AtomicU64=AtomicU64::new(0);
    let tmp=target.with_file_name(format!(".{}.tmp.{}.{}",fname,std::process::id(),SEQ.fetch_add(1,Ordering::Relaxed)));
    let mut out=std::fs::File::create_new(&tmp).map_err(|e|e.to_string())?;
    if let Err(e)=out.write_all(bytes).and_then(|_|out.sync_all()){
        let _=std::fs::remove_file(&tmp);
        return Err(format!("Failed writing {}: {}",tmp.display(),e))
    }
    drop(out);
    std::fs::rename(&tmp, target).map_err(|e| {
        let _ = std::fs::remove_file(&tmp);
        format!("Failed renaming {} -> {}: {}", tmp.display(), target.display(), e)
    })
}
