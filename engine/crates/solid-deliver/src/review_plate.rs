//! Full-scale review plates from explicit input meshes. The legacy
//! 14-member reference is eligible only with the original assets present.
//! SM3D stores plate-centred metres. Machine coordinates are 0..256 mm.
use super::{PrintBayError, PrintResult, SM3D_MAGIC, SM3D_VERSION};
use crate::release::{verify_plate, SliceProfile};
use solid_domain::{AssemblyGraph, NestedPlatePart, PrintPlateManifest, ProcessKind};
use solid_ingest::{indexed_mesh, sha256_file};
use std::collections::{HashMap, HashSet};
use std::fs;
use std::path::Path;

const REFERENCE: [(&str, &str); 14] = [
    ("head_pan", "头部水平云台支架 (head_pan)"),
    ("head_tilt", "头部俯仰云台支架 (head_tilt)"),
    ("left_wrist_housing", "左腕壳体支架 (left_wrist_housing)"),
    ("right_wrist_housing", "右腕壳体支架 (right_wrist_housing)"),
    ("left_wrist_cam", "左腕相机支架 (left_wrist_cam)"),
    ("right_wrist_cam", "右腕相机支架 (right_wrist_cam)"),
    ("left_wrist_roll", "左腕旋转座 (left_wrist_roll)"),
    ("right_wrist_roll", "右腕旋转座 (right_wrist_roll)"),
    ("left_wrist_pitch", "左腕俯仰连杆 (left_wrist_pitch)"),
    ("right_wrist_pitch", "右腕俯仰连杆 (right_wrist_pitch)"),
    ("left_finger_a", "左夹爪指片 A (left_finger_a)"),
    ("screen_frame", "屏幕内框支架 (screen_frame)"),
    ("left_finger_b", "左夹爪指片 B (left_finger_b)"),
    ("right_finger_a", "右夹爪指片 A (right_finger_a)"),
];
const LIMIT: f64 = 256.;
const GAP: f64 = 5.;

type Face = [[f64; 3]; 3];

struct PlacedPartMesh {
    data: NestedPlatePart,
    tris_mm: Vec<Face>,
}

fn bounds(tris: &[Face]) -> Result<([f64; 3], [f64; 3]), String> {
    let (mut lo, mut hi) = ([f64::INFINITY; 3], [f64::NEG_INFINITY; 3]);
    for p in tris.iter().flatten() {
        for i in 0..3 {
            if !p[i].is_finite() {
                return Err("Non-finite vertex".into());
            }
            lo[i] = lo[i].min(p[i]);
            hi[i] = hi[i].max(p[i]);
        }
    }
    if (0..3).any(|i| hi[i] <= lo[i]) {
        return Err("Missing or degenerate solid".into());
    }
    Ok((lo, std::array::from_fn(|i| hi[i] - lo[i])))
}

fn part(id: &str, label: &str, path: &Path, tris: Vec<Face>) -> Result<PlacedPartMesh, String> {
    let (lo, size_mm) = bounds(&tris).map_err(|e| format!("{id}: {e}"))?;
    // Keep the design orientation. Even a rotation changes the effective
    // strength and height of a printed part and needs a deliberate choice.
    let source_mesh_sha256 = indexed_mesh::mesh_digest(&tris);
    let overhang_warnings = tris
        .iter()
        .filter(|[a, b, c]| {
            if a[2].max(b[2]).max(c[2]) <= lo[2] + 0.001 {
                return false;
            }
            let u: [f64; 3] = std::array::from_fn(|i| b[i] - a[i]);
            let v: [f64; 3] = std::array::from_fn(|i| c[i] - a[i]);
            let x = u[1] * v[2] - u[2] * v[1];
            let y = u[2] * v[0] - u[0] * v[2];
            let z = u[0] * v[1] - u[1] * v[0];
            z < 0. && z * z > x * x + y * y
        })
        .count();
    let data = NestedPlatePart {
        index: 0,
        part_id: id.into(),
        display_name: label.into(),
        source_stl: path.display().to_string(),
        source_mesh_sha256,
        translation_mm: lo.map(|v| -v),
        size_mm,
        pos_xy_mm: [0.; 2],
        triangles: tris.len(),
        overhang_warnings,
        first_layer_moves: 0,
    };
    Ok(PlacedPartMesh { data, tris_mm: tris })
}

fn collect(
    assembly: Option<&AssemblyGraph>,
    reference: Option<&Path>,
    ids: Option<&[String]>,
) -> Result<Vec<PlacedPartMesh>, String> {
    let default_ids = || match assembly {
        Some(a) => a
            .parts
            .iter()
            .filter(|p| p.assigned_process == ProcessKind::Fdm)
            .map(|p| p.part_id.clone())
            .collect::<Vec<_>>(),
        None => REFERENCE.iter().map(|(id, _)| id.to_string()).collect(),
    };
    let names = ids.map(<[String]>::to_vec).unwrap_or_else(default_ids);
    if names.is_empty() {
        return Err("Select one or more FDM parts".into());
    }
    let mut seen = HashSet::new();
    let mut parts = Vec::new();
    for id in &names {
        if id.trim().is_empty() || !seen.insert(id) {
            return Err(format!("Empty or duplicate part id {id}"));
        }
        if let Some(a) = assembly {
            let mut matches = a.parts.iter().filter(|p| &p.part_id == id);
            let p = matches
                .next()
                .ok_or_else(|| format!("No member {id} in the active design"))?;
            if matches.next().is_some() || !p.metrics.is_watertight {
                return Err(format!("Ambiguous or open component {id}"));
            }
            parts.push(part(
                id,
                &p.display_name,
                Path::new(&p.meshbin_path),
                indexed_mesh::read_part_mm(p)?,
            )?);
        } else {
            let (_, label) = REFERENCE
                .iter()
                .find(|(name, _)| *name == id)
                .ok_or_else(|| format!("Unknown reference member {id}. Load the design first."))?;
            let path = reference
                .ok_or("Missing Adora visual meshes. Load a model or install the reference data.")?
                .join(format!("{id}.stl"));
            let mut tris = indexed_mesh::read_mm(&path)?;
            // The named Adora visual tree stores metres per its URDF.
            for v in tris.iter_mut().flatten().flatten() {
                *v *= 1000.;
            }
            parts.push(part(id, label, &path, tris)?);
        }
    }
    Ok(parts)
}

fn place(parts: &mut [PlacedPartMesh]) -> Result<[f64; 3], String> {
    if parts.is_empty() {
        return Err("No meshes to nest".into());
    }
    for (i, p) in parts.iter_mut().enumerate() {
        p.data.index = i + 1;
        if p.data.size_mm.iter().any(|&n| n > LIMIT + 0.0001) {
            return Err(format!(
                "{} at full size {:?} mm exceeds the 256 mm bed. Review orientation or select a subset.",
                p.data.part_id, p.data.size_mm
            ));
        }
    }
    // Pack deepest first. Candidate corners abut a previous padded footprint.
    let mut order = (0..parts.len()).collect::<Vec<_>>();
    order.sort_by(|&a, &b| parts[b].data.size_mm[1].total_cmp(&parts[a].data.size_mm[1]));
    let mut placed: Vec<[f64; 4]> = Vec::new();
    let mut span = [0_f64; 3];
    for i in order {
        let info = &mut parts[i].data;
        let [w, h, d] = info.size_mm;
        let mut best: Option<(f64, f64)> = None;
        for y in std::iter::once(0.).chain(placed.iter().map(|b| b[3] + GAP)) {
            if y + h > LIMIT + 0.0001 {
                continue;
            }
            for x in std::iter::once(0.).chain(placed.iter().map(|b| b[2] + GAP)) {
                if x + w > LIMIT + 0.0001
                    || placed
                        .iter()
                        .any(|b| x + w + GAP > b[0] && b[2] + GAP > x && y + h + GAP > b[1] && b[3] + GAP > y)
                {
                    continue;
                }
                if best.is_none_or(|prior| (y, x) < prior) {
                    best = Some((y, x));
                }
            }
        }
        let (y, x) = best.ok_or_else(|| {
            format!(
                "No full-size placement found for {} with a {GAP} mm gap. Use separate plates.",
                info.part_id
            )
        })?;
        placed.push([x, y, x + w, y + h]);
        info.pos_xy_mm = [x + w / 2., y + h / 2.];
        info.translation_mm[0] += x;
        info.translation_mm[1] += y;
        span = [span[0].max(x + w), span[1].max(y + h), span[2].max(d)];
    }
    for p in parts {
        for a in 0..2 {
            p.data.pos_xy_mm[a] -= span[a] * 0.5;
            p.data.translation_mm[a] -= span[a] * 0.5;
        }
        for v in p.tris_mm.iter_mut().flatten() {
            for i in 0..3 {
                v[i] += p.data.translation_mm[i];
            }
        }
    }
    Ok(span)
}

/// Write exact `SM3D` v1 binary mesh (`b"SM3D"`, `u32 ver=1`, `u32 num_tris`, `6 x f32` per vertex
/// in meters with smooth 52-degree crease normals, `z >= 0`, `x,y in [-0.128, +0.128]`).
fn write_plate_meshbin_sm3d(parts: &[PlacedPartMesh], out_path: &Path) -> PrintResult<usize> {
    let total_tris: usize = parts.iter().map(|p| p.tris_mm.len()).sum();
    let cos_crease = 52.0_f64.to_radians().cos();

    let mut buf = Vec::with_capacity(12 + total_tris * 3 * 24);
    buf.extend_from_slice(SM3D_MAGIC);
    buf.extend_from_slice(&SM3D_VERSION.to_le_bytes());
    buf.extend_from_slice(&(total_tris as u32).to_le_bytes());

    for part in parts {
        let n = part.tris_mm.len();
        let mut fnorms: Vec<([f64; 3], f64)> = Vec::with_capacity(n);
        let mut vfaces: HashMap<(i32, i32, i32), Vec<usize>> = HashMap::with_capacity(n);
        for (ti, &[p0, p1, p2]) in part.tris_mm.iter().enumerate() {
            let u = [p1[0] - p0[0], p1[1] - p0[1], p1[2] - p0[2]];
            let v = [p2[0] - p0[0], p2[1] - p0[1], p2[2] - p0[2]];
            let nx = u[1] * v[2] - u[2] * v[1];
            let ny = u[2] * v[0] - u[0] * v[2];
            let nz = u[0] * v[1] - u[1] * v[0];
            let area2 = (nx * nx + ny * ny + nz * nz).sqrt();
            let fn_v = if area2 > 1e-12 {
                [nx / area2, ny / area2, nz / area2]
            } else {
                [0.0, 0.0, 1.0]
            };
            fnorms.push((fn_v, area2));
            for p in [p0, p1, p2] {
                let key = (
                    (p[0] * 10.0).round() as i32,
                    (p[1] * 10.0).round() as i32,
                    (p[2] * 10.0).round() as i32,
                );
                vfaces.entry(key).or_default().push(ti);
            }
        }

        for (ti, &tri) in part.tris_mm.iter().enumerate() {
            let (fn_v, _) = fnorms[ti];
            for p in tri {
                let key = (
                    (p[0] * 10.0).round() as i32,
                    (p[1] * 10.0).round() as i32,
                    (p[2] * 10.0).round() as i32,
                );
                let (mut sx, mut sy, mut sz) = (0.0, 0.0, 0.0);
                if let Some(adj) = vfaces.get(&key) {
                    for &ati in adj {
                        let (afn, aw) = fnorms[ati];
                        if fn_v[0] * afn[0] + fn_v[1] * afn[1] + fn_v[2] * afn[2] >= cos_crease {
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
                    (fn_v[0], fn_v[1], fn_v[2])
                };
                let vals: [f32; 6] = [
                    (p[0] / 1000.0) as f32,
                    (p[1] / 1000.0) as f32,
                    (p[2] / 1000.0).max(0.0) as f32,
                    nx as f32,
                    ny as f32,
                    nz as f32,
                ];
                for val in vals {
                    buf.extend_from_slice(&val.to_le_bytes());
                }
            }
        }
    }

    std::fs::write(out_path, buf).map_err(|e| PrintBayError::Slice(e.to_string()))?;
    Ok(total_tris)
}

fn audit_members(parts: &mut [PlacedPartMesh], beads: &Path, lh: f64, nozzle: f64) -> Result<(), String> {
    let bytes = fs::read(beads).map_err(|e| e.to_string())?;
    let mut bounds = vec![([f64::INFINITY; 3], [f64::NEG_INFINITY; 3]); parts.len()];
    for seg in bytes.get(48..).ok_or("Short SBD1 header")?.chunks_exact(40) {
        // Skip support structures, brim, skirt, nozzle travel and priming.
        if seg[37] != 0 || !matches!(seg[36], 0 | 1 | 2 | 5) {
            continue;
        }
        let read = |offset: usize| f32::from_le_bytes(seg[offset..offset + 4].try_into().unwrap()) as f64;
        let p = [read(0) - 128., read(4) - 128., read(8)];
        let q = [read(12) - 128., read(16) - 128., read(20)];
        let half = read(24) * 0.5;
        let first = seg[32..34] == [0, 0];
        let i = parts
            .iter()
            .position(|item| {
                let d = &item.data;
                (0..2).all(|a| {
                    [p[a], q[a]]
                        .iter()
                        .all(|&x| (x - d.pos_xy_mm[a]).abs() <= d.size_mm[a] / 2. + nozzle)
                })
            })
            .ok_or_else(|| format!("Extrusion outside the packed models at {p:?} / {q:?}"))?;
        if first {
            if (p[2] - lh).abs() > 0.001 || (q[2] - lh).abs() > 0.001 {
                return Err("First layer is above the selected bed plane".into());
            }
            parts[i].data.first_layer_moves += 1;
        }
        for a in 0..3 {
            let radius = if a < 2 { half } else { 0. };
            bounds[i].0[a] = bounds[i].0[a].min(p[a].min(q[a]) - radius);
            bounds[i].1[a] = bounds[i].1[a].max(p[a].max(q[a]) + radius);
        }
    }
    for (p, (lo, hi)) in parts.iter().zip(bounds) {
        let d = &p.data;
        if d.first_layer_moves == 0
            || (hi[2] - d.size_mm[2]).abs() > lh + 0.01
            || (0..2).any(|a| {
                (lo[a] - d.pos_xy_mm[a] + d.size_mm[a] * 0.5).abs() > nozzle
                    || (hi[a] - d.pos_xy_mm[a] - d.size_mm[a] * 0.5).abs() > nozzle
            })
        {
            return Err(format!(
                "{} first layer or printed envelope differs from the full-scale input",
                d.part_id
            ));
        }
    }
    Ok(())
}

pub enum PlateSource<'a> {
    Assembly(&'a AssemblyGraph),
    AdoraExample,
}

pub fn slice_review_plate(
    out_dir: &Path,
    printer_id: &str,
    material: &str,
    layer_height_mm: f64,
    part_filter: Option<&[String]>,
    source: PlateSource<'_>,
) -> PrintResult<PrintPlateManifest> {
    if printer_id != "bambu_x1c_virtual" {
        return Err(PrintBayError::PrinterNotFound(printer_id.into()));
    }
    if !(0.08..=0.32).contains(&layer_height_mm)
        || ((layer_height_mm * 100.).round() - layer_height_mm * 100.).abs() > 1e-6
    {
        return Err(PrintBayError::Slice(
            "Choose a layer height in 0.01 mm steps between 0.08 and 0.32 mm".into(),
        ));
    }
    solid_fab::filament(material).map_err(PrintBayError::Slice)?;
    let (assembly,reference) = match source {
        PlateSource::Assembly(graph) => (Some(graph),None),
        PlateSource::AdoraExample => (None,solid_domain::resolve_adora_visual_meshes_dir()),
    };
    let mut parts = collect(assembly, reference.as_deref(), part_filter).map_err(PrintBayError::Slice)?;
    let span = place(&mut parts).map_err(PrintBayError::Slice)?;
    let profile = SliceProfile {
        filament: material.into(),
        layer_height_mm: layer_height_mm as f32,
        support_enabled: true,
        ..Default::default()
    };

    // Submit no partial output, leave earlier jobs intact on any failure.
    let io = |e: std::io::Error| PrintBayError::Slice(e.to_string());
    fs::create_dir_all(out_dir).map_err(io)?;
    let id = format!(
        "plate-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_err(|e| PrintBayError::Slice(e.to_string()))?
            .as_nanos()
    );
    let dir = out_dir.join(&id);
    let stage = out_dir.join(format!(".{id}.stage"));
    fs::create_dir(&stage).map_err(io)?;
    let result = (|| -> PrintResult<PrintPlateManifest> {
        let preview = stage.join("plate_preview.meshbin");
        let total_triangles = write_plate_meshbin_sm3d(&parts, &preview)?;
        let read = indexed_mesh::read_mm(&preview).map_err(PrintBayError::Slice)?;
        if read.len() != total_triangles
            || read
                .iter()
                .flatten()
                .flatten()
                .zip(parts.iter().flat_map(|p| p.tris_mm.iter().flatten().flatten()))
                .any(|(a, b)| (a - b).abs() > 0.00005)
        {
            return Err(PrintBayError::Slice(
                "SM3D review mesh disagrees with input coordinates".into(),
            ));
        }
        let mut mesh = solid_fab::Mesh::default();
        for tri in read {
            let i = mesh.verts.len() as u32;
            mesh.verts.extend(tri);
            mesh.tris.push([i, i + 1, i + 2]);
        }
        let req = solid_fab::FabSliceRequest {
            part_id: "plate",
            input_mesh_path: &preview,
            out_dir: &stage,
            layer_height_mm: profile.layer_height_mm,
            nozzle_mm: profile.nozzle_mm,
            infill_pct: profile.infill_pct,
            infill_pattern: &profile.infill_pattern,
            wall_loops: profile.wall_loops,
            support_enabled: profile.support_enabled,
        };
        let job = solid_fab::slice(&req, mesh, material, true).map_err(PrintBayError::Slice)?;
        verify_plate(span, "plate", &profile, &job, 0).map_err(PrintBayError::Slice)?;
        audit_members(
            &mut parts,
            Path::new(&job.beads_path),
            layer_height_mm,
            profile.nozzle_mm as f64,
        )
        .map_err(PrintBayError::Slice)?;
        let digest = |p: &Path| sha256_file(p).map_err(|e| PrintBayError::Slice(e.to_string()));
        let (preview_meshbin_size_bytes, preview_meshbin_sha256) = digest(&preview)?;
        let path = |name: &str| dir.join(name).display().to_string();
        let count = job.layer_count;
        let preview_layer = count.div_ceil(2);
        let minutes = job.print_time_min.ceil() as u32;
        let manifest = PrintPlateManifest {
            schema_version: "3.1".into(),
            plate_id: id,
            printer_id: printer_id.into(),
            material: material.into(),
            review_only: true,
            slicer_engine: job.slicer_engine,
            bed_origin:
                "Preview and translations centred at (0,0). G-code bed centre (128,128) mm. Z=0 at contact."
                    .into(),
            part_count: parts.len(),
            bed_mm: [256; 3],
            layer_height_mm,
            total_layers: count,
            preview_layer,
            preview_z_mm: preview_layer as f64 * layer_height_mm,
            filament_grams: job.filament_g,
            filament_cost_cny: job.material_cost_cny,
            estimated_time_min: minutes,
            estimated_time_label: format!("{} h {} min", minutes / 60, minutes % 60),
            overhang_warnings: parts.iter().map(|p| p.data.overhang_warnings as u32).sum(),
            first_layer_ok: true,
            // This standalone slicer has no BOM or tooling baseline.
            printing_bucket_tco_cny: None,
            molds_saved: None,
            robot_tco_cny: None,
            gcode_3mf_path: path("plate.gcode.3mf"),
            gcode_3mf_size_bytes: digest(Path::new(&job.gcode_3mf_path))?.0,
            gcode_3mf_sha256: job.gcode_3mf_sha256,
            gcode_path: path("plate.gcode"),
            gcode_sha256: digest(Path::new(&job.gcode_path))?.1,
            beads_path: path("plate.beads"),
            beads_sha256: job.beads_sha256,
            preview_meshbin_path: path("plate_preview.meshbin"),
            preview_meshbin_size_bytes,
            preview_meshbin_sha256,
            manifest_json_path: path("plate_manifest.json"),
            total_triangles,
            parts: parts.into_iter().map(|p| p.data).collect(),
        };
        let bytes = serde_json::to_vec_pretty(&manifest).map_err(|e| PrintBayError::Slice(e.to_string()))?;
        fs::write(stage.join("plate_manifest.json"), bytes).map_err(io)?;
        fs::rename(&stage, &dir).map_err(io)?;
        Ok(manifest)
    })();
    if result.is_err() {
        let _ = fs::remove_dir_all(&stage);
    }
    result
}

#[cfg(test)]
mod tests {
    use super::*;
    use solid_ingest::assembly::{load_assembly_with_units, make_box_triangles};
    use solid_occt::dfm_mesh::write_binary_stl;

    #[test]
    fn signed_source_mesh_and_placement_survive_plate_roundtrip() {
        let tmp = std::env::temp_dir().join(format!("studio-plate-test-{}", std::process::id()));
        let folder = tmp.join("src");
        let out = tmp.join("out");
        fs::create_dir_all(&folder).unwrap();
        for (name, size) in [("bar", [152., 12., 2.]), ("tab", [17., 25., 1.6])] {
            write_binary_stl(&make_box_triangles(size), &folder.join(format!("{name}.stl"))).unwrap();
        }
        let a = load_assembly_with_units(&folder, 123, &tmp.join("load"), None, 1.)
            .unwrap()
            .assembly;
        let names = a.parts.iter().map(|p| p.part_id.clone()).collect::<Vec<_>>();
        assert_eq!(names.len(), 2);
        let slice =
            |ids: &[String], h| slice_review_plate(&out, "bambu_x1c_virtual", "PETG", h, Some(ids), PlateSource::Assembly(&a));
        assert!(slice(&names, 0.6).is_err());
        assert!(slice(&[], 0.2).is_err());
        assert!(slice(&[names[0].clone(), names[0].clone()], 0.2).is_err());
        assert!(slice(&["unknown".into()], 0.2).is_err());
        assert!(!out.exists());
        let plate = slice(&names, 0.2).unwrap();
        assert_eq!(plate.total_layers, 10);
        assert_eq!(plate.total_triangles, 24);
        assert!(plate.review_only && plate.first_layer_ok);
        assert!(plate
            .parts
            .iter()
            .all(|p| p.first_layer_moves > 0 && p.triangles == 12));
        let mut preview = indexed_mesh::read_mm(Path::new(&plate.preview_meshbin_path))
            .unwrap()
            .into_iter();
        for (p, source) in plate.parts.iter().zip(&a.parts) {
            assert_eq!(p.part_id, source.part_id);
            let tris = indexed_mesh::read_part_mm(source).unwrap();
            assert_eq!(p.source_mesh_sha256, indexed_mesh::mesh_digest(&tris));
            for face in tris {
                let q = preview.next().unwrap();
                for i in 0..3 {
                    for k in 0..3 {
                        assert!((q[i][k] - p.translation_mm[k] - face[i][k]).abs() < 1e-5);
                    }
                }
            }
        }
        assert!(preview.next().is_none());
        let code = crate::printer_dispatch::inspect_gcode_file(Path::new(&plate.gcode_path)).unwrap();
        assert_eq!(code.layers, 10);
        assert!(code.fits([256.; 3]));
        assert!(code.model_hi[0] - code.model_lo[0] > 151.6);
        fs::write(&a.parts[0].meshbin_path, b"damaged").unwrap();
        assert!(slice(&names, 0.2).is_err());
        assert_eq!(fs::read_dir(&out).unwrap().count(), 1);
        fs::remove_dir_all(tmp).unwrap();
    }

    #[test]
    fn missing_oversize_and_overfull_plates_have_no_generated_substitutes() {
        assert!(collect(None, None, None).is_err());
        let make = |name: &str, width: f64| {
            part(
                name,
                name,
                Path::new("component.stl"),
                make_box_triangles([width, 140., 8.]),
            )
            .unwrap()
        };
        assert!(place(&mut [make("a", 280.)]).is_err());
        assert!(place(&mut [make("a", 135.), make("b", 135.)]).is_err());
        if let Some(root) = solid_domain::resolve_adora_visual_meshes_dir() {
            let mut original = collect(None, Some(&root), None).unwrap();
            assert_eq!(original.len(), 14);
            let screen = original
                .iter()
                .find(|p| p.data.part_id == "screen_frame")
                .unwrap();
            assert!(screen.data.size_mm.iter().any(|x| *x > 256.));
            assert!(place(&mut original).unwrap_err().contains("screen_frame"));
        }
    }
}
