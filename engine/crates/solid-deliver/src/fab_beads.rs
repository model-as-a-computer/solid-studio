//! Read engine mesh encodings and use the same slicing path as Studio.
use makepad_fab_slicer::mesh::Mesh;
use solid_domain::FabSliceBeadsReport;
pub use solid_fab::{
    encode_sbd1, FabSliceRequest, Sbd1BeadSeg, SBD1_HEADER_BYTES, SBD1_MAGIC, SBD1_RECORD_BYTES,
    SBD1_VERSION,
};
#[cfg(test)]
use std::path::Path;

pub fn slice_part_to_sbd1_beads(req: &FabSliceRequest<'_>) -> Result<FabSliceBeadsReport, String> {
    slice_with_material(req, "PETG")
}

pub fn slice_with_material(
    req: &FabSliceRequest<'_>,
    material: &str,
) -> Result<FabSliceBeadsReport, String> {
    slice_oriented(req, material, 0)
}

pub fn slice_oriented(
    req: &FabSliceRequest<'_>,
    material: &str,
    deg: u16,
) -> Result<FabSliceBeadsReport, String> {
    let triangles = solid_ingest::indexed_mesh::printable_mm(req.input_mesh_path, req.part_id)?;
    slice_verified(req, triangles, material, deg)
}

/// Keep the exact vertices that passed validation through toolpath generation.
fn slice_verified(
    req: &FabSliceRequest<'_>,
    triangles: Vec<[[f64; 3]; 3]>,
    material: &str,
    deg: u16,
) -> Result<FabSliceBeadsReport, String> {
    let mut mesh = Mesh::default();
    for tri in triangles {
        let base = mesh.verts.len() as u32;
        mesh.verts.extend(tri);
        mesh.tris.push([base, base + 1, base + 2]);
    }
    mesh.weld();
    mesh.fix_orientation();
    solid_fab::slice_oriented(req, mesh, material, true, deg)
}

pub fn slice_member(
    req: &FabSliceRequest<'_>,
    part: &solid_domain::PartNode,
) -> Result<FabSliceBeadsReport, String> {
    if req.part_id != part.part_id
        || part.metrics.mesh_sha256.is_none()
        || !part.metrics.is_watertight
        || part.metrics.volume_cm3 <= 0.
    {
        return Err(format!(
            "{} requires a verified closed component mesh before slicing",
            part.part_id
        ));
    }
    let triangles = solid_ingest::indexed_mesh::read_part_mm(part)?;
    slice_verified(req, triangles, "PETG", 0)
}

#[cfg(test)]
mod tests {
    use super::*;
    use solid_ingest::assembly::make_box_triangles;

    fn write_binary_stl(path: &Path, tris: &[[[f64; 3]; 3]]) {
        let mut buf = vec![0u8; 84 + tris.len() * 50];
        buf[80..84].copy_from_slice(&(tris.len() as u32).to_le_bytes());
        for (i, &[a, b, c]) in tris.iter().enumerate() {
            let o = 84 + i * 50;
            for (k, p) in [a, b, c].iter().enumerate() {
                let vo = o + 12 + k * 12;
                buf[vo..vo + 4].copy_from_slice(&(p[0] as f32).to_le_bytes());
                buf[vo + 4..vo + 8].copy_from_slice(&(p[1] as f32).to_le_bytes());
                buf[vo + 8..vo + 12].copy_from_slice(&(p[2] as f32).to_le_bytes());
            }
        }
        std::fs::write(path, buf).unwrap();
    }

    #[test]
    fn real_makepad_fab_slices_synthetic_stl_into_sbd1_gyroid_beads_and_gcode_3mf() {
        let tmp = std::env::temp_dir().join(format!("solid_v2_fab_beads_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&tmp);
        std::fs::create_dir_all(&tmp).unwrap();

        // Non-Adora procedural mechanical bracket: 30 × 24 × 10 mm
        let stl = tmp.join("drone_motor_mount.stl");
        write_binary_stl(&stl, &make_box_triangles([30.0, 24.0, 10.0]));

        let rep = slice_part_to_sbd1_beads(&FabSliceRequest {
            part_id: "drone_motor_mount",
            input_mesh_path: &stl,
            out_dir: &tmp.join("out"),
            layer_height_mm: 0.20,
            nozzle_mm: 0.40,
            infill_pct: 20.0,
            infill_pattern: "gyroid",
            wall_loops: 2,
            support_enabled: true,
        })
        .unwrap();

        assert_eq!(rep.slicer_engine, "makepad-fab-slicer+toolpath+gcode");
        assert_eq!(rep.infill_pattern, "gyroid");
        assert!(
            rep.layer_count >= 45,
            "expected ~50 layers, got {}",
            rep.layer_count
        );
        assert!(rep.role_counts.outer_wall > 0, "expected outer_wall > 0");
        assert!(rep.role_counts.infill > 0, "expected Gyroid infill > 0");
        assert!(rep.role_counts.travel > 0, "expected travel > 0");

        let bytes = std::fs::read(&rep.beads_path).unwrap();
        assert_eq!(&bytes[0..4], b"SBD1");
        assert_eq!(u32::from_le_bytes(bytes[4..8].try_into().unwrap()), 1);
        let bead_count = u32::from_le_bytes(bytes[12..16].try_into().unwrap()) as usize;
        assert_eq!(
            bytes.len(),
            SBD1_HEADER_BYTES + bead_count * SBD1_RECORD_BYTES
        );

        // Verify real .gcode.3mf produced by makepad-fab-package is a valid ZIP with plate_1.gcode
        let f = std::fs::File::open(&rep.gcode_3mf_path).unwrap();
        let mut z = zip::ZipArchive::new(f).unwrap();
        assert!(z.by_name("Metadata/plate_1.gcode").is_ok());
        assert!(z.by_name("Metadata/slice_info.config").is_ok());
        assert!(z.by_name("Metadata/plate_1.png").is_ok());

        let _ = std::fs::remove_dir_all(&tmp);
    }

    #[test]
    fn real_makepad_fab_slices_real_adora_bracket_stl_when_present() {
        let Some(vis_dir) = solid_domain::resolve_adora_visual_meshes_dir() else {
            assert!(std::env::var_os("SOLID_STRICT").is_none(), "Missing Adora fixture");
            return;
        };
        let stl = vis_dir.join("left_finger_a.stl");
        if !stl.is_file() {
            assert!(std::env::var_os("SOLID_STRICT").is_none(), "Missing Adora fixture");
            return;
        }
        let tmp = std::env::temp_dir().join(format!("solid_v2_adora_beads_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&tmp);
        // This visual is in URDF metres. Raw STL input has no unit
        // metadata. Apply the explicit unit once, before calling Fab.
        let loaded = solid_ingest::assembly::load_assembly_with_units(
            &stl,
            1,
            &tmp.join("cache"),
            None,
            1000.,
        )
        .unwrap();
        assert_eq!(loaded.assembly.parts.len(), 1);
        let part = &loaded.assembly.parts[0];
        assert!((part.metrics.bbox_size_mm[2] - 65.169).abs() < 0.002);
        let rep = slice_part_to_sbd1_beads(&FabSliceRequest {
            part_id: "left_finger_a",
            input_mesh_path: Path::new(&part.meshbin_path),
            out_dir: &tmp,
            layer_height_mm: 0.20,
            nozzle_mm: 0.40,
            infill_pct: 20.0,
            infill_pattern: "gyroid",
            wall_loops: 2,
            support_enabled: true,
        })
        .unwrap();
        assert!(part.metrics.is_watertight);
        let decoded =
            crate::printer_dispatch::inspect_gcode_file(Path::new(&rep.gcode_path)).unwrap();
        assert_eq!(decoded.layers, rep.layer_count);
        assert!((decoded.model_hi[2] - 65.169).abs() < 0.21, "{decoded:?}");
        assert!(rep.role_counts.outer_wall > 0);
        assert!(rep.role_counts.infill > 0);
        assert!(rep.role_counts.travel > 0);
        assert!(Path::new(&rep.gcode_3mf_path).is_file());
        let _ = std::fs::remove_dir_all(&tmp);
    }
}
