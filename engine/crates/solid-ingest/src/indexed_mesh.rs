//! Indexed Studio mesh, positions and normals interleaved as six little-endian
//! floats. The stored positions are already in world-space millimetres.
/// The engine and Studio use the same counts and offsets. Studio keeps the
/// original normals and indices while the engine expands ordered triangles.
pub fn indexed_layout(data: &[u8]) -> Result<(usize, usize), String> {
    if data.len() < 12 || !(data.starts_with(b"MSH1") || data.starts_with(b"SM2B")) {
        return Err("Expected an MSH1 or SM2B header".into());
    }
    let u32_at = |off: usize| u32::from_le_bytes(data[off..off + 4].try_into().unwrap());
    let vertices = u32_at(4) as usize;
    let count = u32_at(8) as usize;
    let start = 12usize.saturating_add(vertices.saturating_mul(24));
    if vertices < 3
        || count == 0
        || count % 3 != 0
        || start.saturating_add(count.saturating_mul(4)) != data.len()
    {
        return Err("Invalid vertex/index lengths".into());
    }
    Ok((vertices, count))
}

/// Return the triangle count and the explicit scale to millimetres.
pub fn sm3d_layout(bytes: &[u8]) -> Result<(usize, f64), String> {
    if bytes.len() < 12 || !bytes.starts_with(b"SM3D") {
        return Err("Invalid SM3D header".into());
    }
    let scale = match u32::from_le_bytes(bytes[4..8].try_into().unwrap()) {
        1 => 1000.,
        2 => 1.,
        _ => return Err("Unknown SM3D coordinate version".into()),
    };
    let count = u32::from_le_bytes(bytes[8..12].try_into().unwrap()) as usize;
    if count == 0 || count.checked_mul(72) != Some(bytes.len() - 12) {
        return Err("Invalid SM3D length".into());
    }
    Ok((count, scale))
}

pub fn triangles(data: &[u8]) -> Result<Vec<[[f64; 3]; 3]>, String> {
    let (vertices, count) = indexed_layout(data)?;
    let start = 12 + 24 * vertices;
    let u32_at = |off: usize| u32::from_le_bytes(data[off..off + 4].try_into().unwrap());
    let mut tris = Vec::with_capacity(count / 3);
    for t in 0..count / 3 {
        let mut points = [[0.; 3]; 3];
        for (k, point) in points.iter_mut().enumerate() {
            let i = u32_at(start + 12 * t + 4 * k) as usize;
            if i >= vertices {
                return Err(format!("Vertex {i} is outside this mesh"));
            }
            for (axis, c) in point.iter_mut().enumerate() {
                *c = f32::from_bits(u32_at(12 + 24 * i + 4 * axis)) as f64;
                if !c.is_finite() {
                    return Err("Mesh coordinates must be finite".into());
                }
            }
        }
        tris.push(points);
    }
    Ok(tris)
}

/// The renderer, face handles and geometry recipes all work in f32 mm.
/// Count, order, winding and position are significant, normals are derived.
pub fn mesh_digest(tris: &[[[f64; 3]; 3]]) -> String {
    use sha2::{Digest, Sha256};
    let mut hash = Sha256::new();
    for tri in tris {
        let mut record = [0; 36];
        for (out, x) in record.chunks_exact_mut(4).zip(tri.iter().flatten()) {
            out.copy_from_slice(&(*x as f32).to_le_bytes());
        }
        hash.update(record);
    }
    format!("{:x}", hash.finalize())
}

pub fn read_part_mm(p: &solid_domain::PartNode) -> Result<Vec<[[f64; 3]; 3]>, String> {
    // The original source can contain multiple bodies, have a different
    // transform or predate a design change. Never substitute it for a part.
    let tris = read_mm(std::path::Path::new(&p.meshbin_path))?;
    if tris.len() != p.metrics.tri_count
        || p.metrics
            .mesh_sha256
            .as_ref()
            .is_some_and(|expected| *expected != mesh_digest(&tris))
    {
        return Err(format!(
            "Component mesh changed for {}. Reload the source.",
            p.part_id
        ));
    }
    Ok(tris)
}

/// Return an ordered, measured input for standalone Fab jobs.
pub fn printable_mm(path: &std::path::Path, id: &str) -> Result<Vec<[[f64; 3]; 3]>, String> {
    let mut mesh = read_mm(path)?;
    if path
        .extension()
        .is_some_and(|s| s.eq_ignore_ascii_case("stl"))
    {
        crate::winding::orient_single_shell(&mut mesh);
    }
    let m = crate::assembly::compute_part_metrics(&mesh, id, "");
    if !m.is_watertight || m.volume_cm3 <= 0. {
        return Err(format!(
            "Cannot slice {id}. A closed, oriented solid with measurable volume is required."
        ));
    }
    Ok(mesh)
}

/// Shared reader for all downstream solvers. An STL received here is already
/// in millimetres. Only SM3D version 1 explicitly represents metres.
pub fn read_mm(path: &std::path::Path) -> Result<Vec<[[f64; 3]; 3]>, String> {
    let bytes = std::fs::read(path).map_err(|e| format!("{}: {e}", path.display()))?;
    decode_mm(&bytes).map_err(|e| format!("{}: {e}", path.display()))
}

pub fn decode_mm(bytes: &[u8]) -> Result<Vec<[[f64; 3]; 3]>, String> {
    if bytes.starts_with(b"MSH1") || bytes.starts_with(b"SM2B") {
        return triangles(bytes);
    }
    let data = if bytes.starts_with(b"SM3D") {
        let (_, scale) = sm3d_layout(bytes)?;
        bytes[12..]
            .chunks_exact(72)
            .map(|tri| {
                let mut points = [[0.; 3]; 3];
                for (p, record) in points.iter_mut().zip(tri.chunks_exact(24)) {
                    for (v, raw) in p.iter_mut().zip(record.chunks_exact(4)) {
                        *v = f32::from_le_bytes(raw.try_into().unwrap()) as f64 * scale;
                    }
                }
                points
            })
            .collect::<Vec<_>>()
    } else {
        crate::assembly::parse_stl_triangles(bytes).map_err(|e| e.to_string())?
    };
    if data.is_empty() || data.iter().flatten().flatten().any(|x| !x.is_finite()) {
        return Err("Mesh requires nonempty finite triangles".into());
    }
    Ok(data)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn no_implicit_units_in_analysis() {
        let mut raw = vec![0u8; 134];
        raw[80] = 1;
        raw[96..100].copy_from_slice(&0.5f32.to_le_bytes());
        assert_eq!(decode_mm(&raw).unwrap()[0][0][0], 0.5);
        let mut binary = vec![0u8; 84];
        binary[0..4].copy_from_slice(b"SM3D");
        binary[4] = 1;
        binary[8] = 1;
        binary[12..16].copy_from_slice(&0.5f32.to_le_bytes());
        assert_eq!(decode_mm(&binary).unwrap()[0][0][0], 500.);
        binary[4] = 2;
        assert_eq!(decode_mm(&binary).unwrap()[0][0][0], 0.5);
        binary[4] = 3;
        assert!(decode_mm(&binary).is_err());
    }
    #[test]
    fn tiny_indexed_mesh_keeps_mm_and_rejects_bad_indices() {
        let mut data = b"MSH1".to_vec();
        data.extend(3u32.to_le_bytes());
        data.extend(3u32.to_le_bytes());
        for xyz in [[0f32; 3], [0.25, 0., 0.], [0., 0.75, 0.]] {
            for x in xyz {
                data.extend(x.to_le_bytes());
            }
            data.extend([0u8; 12]);
        }
        for i in [0u32, 1, 2] {
            data.extend(i.to_le_bytes());
        }
        assert_eq!(triangles(&data).unwrap()[0][1][0], 0.25);
        *data.last_mut().unwrap() = 1;
        assert!(triangles(&data).is_err());
        data.pop();
        assert!(triangles(&data).is_err());
    }
}
