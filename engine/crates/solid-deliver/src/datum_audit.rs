//! Check against independent reads of *issued* files. Coordinates below
//! are in assembly millimetres, after undoing the known build transform.
//! Digital dimensions do not attest to the accuracy of a physical printer.
use crate::{
    process_deliverables::{record_validated_file, sanitize_slug},
    release::{self, Revision},
};
use serde_json::{json, Value};
use solid_domain::{AssemblyGraph, PartNode, ProcessDeliverableFile, ProcessKind};
use solid_geometry::{
    allowance::{Kind, Rule},
    Changes,
};
use solid_moldflow::{
    bvh_undercut::{load_tri_mesh_mm, TriMeshMm},
    datum_lock::{datum_lock_and_offset, detect_cylinders_from_mesh, DatumLockRequest, DetectedCylinder},
};
use std::{
    collections::{BTreeMap, HashMap, HashSet},
    io::{BufReader, Read},
    path::{Path, PathBuf},
};
type Point = [f64; 3];
type Mesh = Vec<[Point; 3]>;
pub(crate) enum Source {
    Step(PathBuf),
    Beads(PathBuf, u16),
    Cavity(PathBuf, PathBuf, f64),
    Powder(PathBuf, Point),
}
pub(crate) type Sources = HashMap<String, Source>;

fn step_mesh(path: &Path) -> Result<TriMeshMm, String> {
    let inspect = solid_occt::inspect_step_brep(path).map_err(|e| e.to_string())?;
    if !inspect.brep_valid || inspect.solid_count != 1 {
        return Err("STEP did not decode to one valid solid".into());
    }
    let bin = solid_occt::locate_occt_cli().ok_or("No independent STEP reader")?;
    let t = solid_geometry::step::tessellate(
        &bin,
        path,
        &std::env::temp_dir().join("solid-step-verification"),
        solid_geometry::step::DEFAULT_DEFLECTION,
    )?;
    if t.manifest.part_count != 1 {
        return Err("STEP subshape count changed".into());
    }
    load_tri_mesh_mm(Path::new(&t.manifest.parts[0].stl_path))
}
fn one_mesh(tris: Mesh) -> Result<TriMeshMm, String> {
    TriMeshMm::from_tris(tris)
}

fn check_size(input: &TriMeshMm, output: &TriMeshMm) -> Result<(), String> {
    for k in 0..3 {
        if (input.bbox_min[k] - output.bbox_min[k]).abs() > 0.003
            || (input.bbox_max[k] - output.bbox_max[k]).abs() > 0.003
        {
            return Err("Issued part moved or changed extent".into());
        }
    }
    if (input.signed_volume_mm3() - output.signed_volume_mm3()).abs()
        > input.signed_volume_mm3().abs().max(1.) * 0.001
    {
        return Err("Issued part volume changed".into());
    }
    Ok(())
}

fn final_mesh(
    source: &Source,
    p: &PartNode,
    input: &TriMeshMm,
    root: &Path,
    files: &mut Vec<ProcessDeliverableFile>,
) -> Result<(TriMeshMm, PathBuf), String> {
    let (mesh, file) = match source {
        Source::Step(path) => (step_mesh(path)?, path),
        Source::Powder(path, shift) => {
            // The archive was already checked vertex by vertex during
            // packing. Re-open the named object, in model coordinates.
            let (_, _, objects) =
                solid_ingest::assembly::read_geometry_with_units(path, &std::env::temp_dir(), 1.)
                    .map_err(|e| e.to_string())?;
            let mut tris = objects
                .into_iter()
                .find(|m| m.display_name == p.part_id)
                .ok_or("Missing powder object")?
                .triangles_mm;
            for q in tris.iter_mut().flatten() {
                for i in 0..3 {
                    q[i] -= shift[i];
                }
            }
            (one_mesh(tris)?, path)
        }
        Source::Cavity(path, stl, scale) => {
            let normalize = |mut m: TriMeshMm| -> Result<TriMeshMm, String> {
                let center = m.center_mm();
                let design = input.center_mm();
                for q in m.tris.iter_mut().flatten() {
                    for k in 0..3 {
                        q[k] = (q[k] - center[k]) / scale + design[k];
                    }
                }
                one_mesh(m.tris)
            };
            let cavity = step_mesh(path)?;
            let reference = load_tri_mesh_mm(stl)?;
            check_size(&cavity, &reference)?;
            let measured = normalize(cavity)?;
            check_size(input, &normalize(reference)?)?;
            (measured, path)
        }
        Source::Beads(path, _) => {
            // Provide an inspectable reference for nominal face positions.
            // Actual extrusion paths are separately measured below.
            let out = root
                .join("07_assembly/inspection")
                .join(format!("{}.stl", sanitize_slug(&p.part_id)));
            solid_occt::dfm_mesh::write_binary_stl(&input.tris, &out)?;
            let reference = load_tri_mesh_mm(&out)?;
            let ok = reference.tris == input.tris;
            files.push(record_validated_file(
                root,
                &out,
                "assembly",
                "REFERENCE_STL",
                ok,
                format!("{} · model coordinates for bead measurements", p.part_id),
            )?);
            if !ok {
                return Err("Inspection STL changed geometry".into());
            }
            (reference, path)
        }
    };
    check_size(input, &mesh)?;
    Ok((mesh, file.clone()))
}

fn cylinder_at<'a>(all: &'a [DetectedCylinder], c: &DetectedCylinder) -> Option<&'a DetectedCylinder> {
    let mut hits = all.iter().filter(|b| {
        b.axis_idx == c.axis_idx
            && b.is_internal_bore == c.is_internal_bore
            && (0..3).all(|k| k == c.axis_idx || (c.center_mm[k] - b.center_mm[k]).abs() < 0.003)
            && (c.center_mm[c.axis_idx] - b.center_mm[c.axis_idx]).abs()
                < 0.5 * (c.axial_span_mm + b.axial_span_mm)
    });
    let first = hits.next()?;
    hits.next().is_none().then_some(first)
}

fn bore_change<'a>(rules: &'a [Rule], c: &DetectedCylinder) -> Option<&'a Rule> {
    rules.iter().find(|r| {
        matches!(r.kind, Kind::Bore | Kind::Insert)
            && r.axis == c.axis_idx
            && (0..3).all(|k| (r.center_mm[k] as f64 - c.center_mm[k]).abs() < 0.003)
            && (r.before_mm as f64 - c.diameter_mm).abs() < 0.003
    })
}

/// For vertical, full-through cylinders find the outer-wall envelope in
/// every deposited layer. The farthest wall vertex cancels the tessellated
/// chord sag for an inside hole. Travel and support are never evidence.
fn bead_diameter(path: &Path, angle: u16, mesh: &TriMeshMm, c: &DetectedCylinder) -> Result<Value, String> {
    let axis = solid_fab::vertical_axis(mesh.span_mm(), angle)?;
    if axis != c.axis_idx || (mesh.span_mm()[axis] - c.axial_span_mm).abs() > 0.002 {
        return Err("Cannot certify a non-vertical or partial-depth hole from this toolpath".into());
    }
    let mut q = c.center_mm;
    for (x, m) in q.iter_mut().zip(mesh.center_mm()) {
        *x -= m;
    }
    if axis != 2 {
        q[axis] = -q[2];
    }
    let center = [128. + q[0], 128. + q[1]];
    let expected = c.diameter_mm * 0.5;
    let mut reader = BufReader::new(std::fs::File::open(path).map_err(|e| e.to_string())?);
    let mut head = [0u8; 48];
    reader.read_exact(&mut head).map_err(|e| e.to_string())?;
    if !head.starts_with(b"SBD1") {
        return Err("Missing SBD1 stream".into());
    }
    let layers = u32::from_le_bytes(head[8..12].try_into().unwrap()) as usize;
    let moves = u32::from_le_bytes(head[12..16].try_into().unwrap()) as usize;
    if layers == 0 || layers > 65536 {
        return Err("Invalid bead layers".into());
    }
    let mut observed = vec![(0u32, 0f64); layers];
    for _ in 0..moves {
        let mut b = [0; 40];
        reader.read_exact(&mut b).map_err(|e| e.to_string())?;
        if b[36] != 0 || b[37] != 0 {
            continue;
        }
        let f = |i: usize| f32::from_le_bytes(b[i..i + 4].try_into().unwrap()) as f64;
        let layer = u16::from_le_bytes([b[32], b[33]]) as usize;
        let row = observed.get_mut(layer).ok_or("Bead layer out of range")?;
        let half = f(24) * 0.5;
        for k in [0, 12] {
            let x = f(k) - center[0];
            let y = f(k + 4) - center[1];
            let r = x.hypot(y) + if c.is_internal_bore { -half } else { half };
            if (r - expected).abs() <= 0.075 {
                let bin = (y.atan2(x).rem_euclid(std::f64::consts::TAU) * 12. / std::f64::consts::TAU).floor()
                    as u32;
                row.0 |= 1 << bin.min(11);
                row.1 = row.1.max(2. * r);
            }
        }
    }
    if observed
        .iter()
        .any(|(bins, d)| bins.count_ones() < 10 || (*d - c.diameter_mm).abs() > 0.05)
    {
        return Err(
            "Extrusion envelope differs from the specified cylinder by more than 0.05 mm or lacks coverage"
                .into(),
        );
    }
    let lo = observed.iter().map(|row| row.1).fold(f64::INFINITY, f64::min);
    let hi = observed.iter().map(|row| row.1).fold(0., f64::max);
    Ok(
        json!({"layers":layers,"diameter_range_mm":[lo,hi],"method":"SBD1 outer wall with bead width","build_center_mm":center}),
    )
}
fn plane(mesh: &TriMeshMm, axis: usize, high: bool, expected: f64) -> Result<f64, String> {
    let observed = if high {
        mesh.bbox_max[axis]
    } else {
        mesh.bbox_min[axis]
    };
    let facing = if high { 1. } else { -1. };
    if (observed - expected).abs() > 0.002
        || !mesh
            .tris
            .iter()
            .zip(&mesh.normals)
            .any(|(t, n)| n[axis] * facing >= 0.99999 && t.iter().all(|p| (p[axis] - expected).abs() < 0.002))
    {
        return Err(format!(
            "Missing or displaced end plane on axis {axis} at {expected:.4} mm"
        ));
    }
    Ok(observed)
}

fn measure_part(
    p: &PartNode,
    original: &PartNode,
    nominal: &PartNode,
    changes: &Changes,
    source: Option<&Source>,
    root: &Path,
    files: &mut Vec<ProcessDeliverableFile>,
    fixed: &[&solid_domain::LockedDatumFeature],
) -> Result<Value, String> {
    let source = source.ok_or("No valid independently readable process artifact for datum inspection")?;
    let input = load_tri_mesh_mm(Path::new(&p.meshbin_path))?;
    let (mesh, path) = final_mesh(source, p, &input, root, files)?;
    let rules = changes.allowance.as_ref().map_or(&[][..], |a| a.rules.as_slice());
    let before = load_tri_mesh_mm(Path::new(&nominal.meshbin_path))?;
    let cylinders = detect_cylinders_from_mesh(&before);
    let end = detect_cylinders_from_mesh(&mesh);
    if original.meshbin_path != nominal.meshbin_path {
        for old in detect_cylinders_from_mesh(&load_tri_mesh_mm(Path::new(&original.meshbin_path))?) {
            if cylinder_at(&cylinders, &old).is_none_or(|c| (c.diameter_mm - old.diameter_mm).abs() > 0.002) {
                return Err("A prior edit erased, shifted or tapered a protected cylinder".into());
            }
        }
    }
    let mut observed = Vec::new();
    let mut matched = HashSet::new();
    for c in &cylinders {
        let actual = cylinder_at(&end, c).ok_or("Lost or ambiguous cylinder in issued geometry")?;
        let mut diameter = c.diameter_mm;
        let mut key = None;
        if let Some(r) = bore_change(rules, c) {
            diameter = r.after_mm as f64;
            key = Some(&r.key);
            matched.insert(&r.key);
        }
        let mut axial = [
            c.center_mm[c.axis_idx] - c.axial_span_mm * 0.5,
            c.center_mm[c.axis_idx] + c.axial_span_mm * 0.5,
        ];
        for rule in rules {
            if let Kind::End { positive } = rule.kind {
                if rule.axis == c.axis_idx {
                    axial[usize::from(positive)] = rule.after_mm as f64;
                }
            }
        }
        if (actual.diameter_mm - diameter).abs() > 0.002
            || (actual.axial_span_mm - (axial[1] - axial[0])).abs() > 0.003
            || (actual.center_mm[c.axis_idx] - (axial[0] + axial[1]) * 0.5).abs() > 0.003
        {
            return Err("Cylinder diameter, center or axial span changed in issued artifacts".into());
        }
        let beads = if let Source::Beads(file, angle) = source {
            bead_diameter(file, *angle, &mesh, actual)?
        } else {
            Value::Null
        };
        observed.push(
            json!({"rule":key,"axis":actual.axis_dir,"center_mm":actual.center_mm,
            "internal":actual.is_internal_bore,"nominal_mm":c.diameter_mm,"expected_mm":diameter,
            "observed_mm":actual.diameter_mm,"span_mm":actual.axial_span_mm,"toolpath":beads}),
        );
    }
    let mut ends = BTreeMap::new();
    for o in &changes.offsets {
        ends.insert((o.axis, o.sign > 0), o.plane_mm as f64);
    }
    for r in rules {
        if let Kind::End { positive } = r.kind {
            let reference = plane(&before, r.axis, positive, r.before_mm as f64)?;
            ends.insert((r.axis, positive), r.after_mm as f64);
            matched.insert(&r.key);
            observed.push(json!({"rule":r.key,"axis":r.axis,"original_mm":reference,
                "signed_displacement_mm":r.after_mm as f64-reference,"expected_mm":r.after_mm}));
        }
    }
    if matched.len() != rules.len() {
        return Err("Unmeasured allowance in design".into());
    }
    for f in fixed {
        let axis = f
            .axis_dir
            .iter()
            .position(|v| v.abs() > 0.9999)
            .ok_or("Unresolved mating surface normal")?;
        let side = f.axis_dir[axis] > 0.;
        let reference = f.center_mm[axis];
        plane(&mesh, axis, side, reference)?;
        let point = f.center_mm.map(|x| x as f32);
        if !mesh
            .tris
            .iter()
            .any(|t| solid_geometry::contains(&t.map(|v| v.map(|x| x as f32)), point))
        {
            return Err("Mating point no longer on the locked face".into());
        }
        ends.insert((axis, side), reference);
    }
    if !changes.zones.is_empty() || !changes.finished_zones.is_empty() {
        let as_f32 = |m: &TriMeshMm| {
            m.tris
                .iter()
                .map(|t| t.map(|p| p.map(|x| x as f32)))
                .collect::<Vec<_>>()
        };
        let all = changes
            .zones
            .iter()
            .chain(&changes.finished_zones)
            .cloned()
            .collect::<Vec<_>>();
        let audit = solid_geometry::regions::inspect(&as_f32(&input), &as_f32(&mesh), &all, 0.002)?;
        for zone in audit {
            let mut entry = json!({"zone":zone});
            if zone.kind == solid_geometry::Region::Interface {
                entry["frozen_interface_mm"] = json!(zone.anchor_mm);
            }
            observed.push(entry);
        }
    }
    for ((axis, high), target) in ends {
        let value = plane(&mesh, axis, high, target)?;
        let mut measurement = json!({"axis":axis,"high":high,"expected_mm":target,"observed_mm":value});
        if let Source::Beads(file, angle) = source {
            let audit = crate::printer_dispatch::inspect_gcode_file(&file.with_extension("gcode"))?;
            let up = solid_fab::vertical_axis(mesh.span_mm(), *angle)?;
            let (k, side) = if axis == up {
                (2, high)
            } else if axis == 2 {
                (up, !high)
            } else {
                (axis, high)
            };
            let nominal = if k == 2 {
                if side {
                    mesh.span_mm()[axis]
                } else {
                    0.
                }
            } else {
                128. + mesh.span_mm()[axis] * if side { 0.5 } else { -0.5 }
            };
            let read = if side {
                audit.model_hi[k]
            } else if k == 2 {
                0.
            } else {
                audit.model_lo[k]
            };
            if (read - nominal).abs() > 0.05 {
                return Err(format!("Plane at {nominal:.3} mm, toolpath edge {read:.3} mm"));
            }
            measurement["toolpath_mm"] = json!(read);
        }
        observed.push(measurement);
    }
    Ok(json!({"artifact":path.strip_prefix(root).map_err(|e|e.to_string())?,"measurements":observed}))
}
pub(crate) fn audit(
    root: &Path,
    issued: &AssemblyGraph,
    original: &AssemblyGraph,
    revision: Option<&Revision>,
    sources: &Sources,
    files: &mut Vec<ProcessDeliverableFile>,
) -> Result<Value, String> {
    let mut design = original.clone();
    let mut changes = BTreeMap::<String, Changes>::new();
    if let Some(r) = revision {
        let mut plain = r.clone();
        if let Some(all) = plain
            .settings
            .get_mut("geometry_changes")
            .filter(|s| !s.is_null())
        {
            changes = serde_json::from_value(all.clone()).map_err(|e| e.to_string())?;
            for v in all
                .as_object_mut()
                .ok_or("Invalid geometry changes")?
                .values_mut()
            {
                if let Some(m) = v.as_object_mut() {
                    m.remove("allowance");
                    m.remove("finished_zones");
                }
            }
        }
        release::apply_geometry(&mut design, &plain)?;
    }
    let inspect = |g: &AssemblyGraph| {
        datum_lock_and_offset(&DatumLockRequest {
            assembly: g,
            source_path: &g.source_path,
            spatial_pins: &[],
            project_dir: None,
        })
    };
    let report = inspect(&design)?;
    let origin = if changes.is_empty() {
        None
    } else {
        Some(inspect(original)?)
    };
    let mut errors = Vec::new();
    let mut records = BTreeMap::new();
    let mut measured = 0;
    let mut required = HashSet::new();
    for offset in &report.cross_process_offsets {
        if offset.mating_kind == "coaxial_bore_shaft_mate"
            || !report
                .proposed_corrections
                .contains_key(&offset.target_part_to_relieve)
        {
            errors.push(format!(
                "{} needs an independently resolved clearance",
                offset.pair_id
            ));
        }
        required.insert(offset.target_part_to_relieve.as_str());
    }
    let empty = Changes::default();
    for ((p, d), o) in issued.parts.iter().zip(&design.parts).zip(&original.parts) {
        if p.part_id != d.part_id || p.part_id != o.part_id {
            return Err("Mismatched datum identity".into());
        }
        let id = &p.part_id;
        let ops = changes.get(id).unwrap_or(&empty);
        let expected = report.proposed_corrections.get(id).map_or(&[][..], Vec::as_slice);
        let plan = ops.allowance.as_ref();
        let selected = plan.map_or(&[][..], |p| p.rules.as_slice());
        if selected != expected || plan.is_some_and(|a| a.process != p.assigned_process.as_str()) {
            errors.push(format!(
                "{id} · missing or stale allowance, confirm the current process and offsets"
            ));
        }
        if p.assigned_process == ProcessKind::StandardHardware {
            if !expected.is_empty() || !ops.offsets.is_empty() {
                errors.push(format!("{id} · cannot modify purchased hardware"));
            }
            continue;
        }
        let features = report
            .locked_datums
            .iter()
            .filter(|f| &f.part_id == id)
            .collect::<Vec<_>>();
        let mut planes = features
            .iter()
            .copied()
            .filter(|f| f.feature_kind == "planar_mating_flange_spigot")
            .collect::<Vec<_>>();
        if let Some(base) = &origin {
            planes.extend(
                base.locked_datums
                    .iter()
                    .filter(|f| &f.part_id == id && f.feature_kind == "planar_mating_flange_spigot"),
            );
        }
        let original_features = origin
            .as_ref()
            .is_some_and(|base| base.locked_datums.iter().any(|f| &f.part_id == id));
        let inspect_member = original_features
            || !features.is_empty()
            || required.contains(id.as_str())
            || plan.is_some()
            || !ops.offsets.is_empty()
            || !ops.zones.is_empty()
            || !ops.finished_zones.is_empty();
        if inspect_member {
            match measure_part(p, o, d, ops, sources.get(id), root, files, &planes) {
                Ok(v) => {
                    measured += v["measurements"].as_array().map_or(0, Vec::len);
                    records.insert(id, v);
                }
                Err(e) => errors.push(format!("{id} · {e}")),
            }
        }
    }
    let doc = json!({"revision":revision.map(|r|&r.revision),"passed":errors.is_empty(),
        "scope":"digital_geometry_only","units":"mm","errors":errors,"measured":measured,
        "records":records,"proposed_corrections":report.proposed_corrections,
        "snap_windows":report.snap_windows, "nominal_features":report.locked_datums,"nominal_offsets":report.cross_process_offsets});
    let path = root.join("07_assembly/datum_measurements.json");
    let bytes = serde_json::to_vec_pretty(&doc).map_err(|e| e.to_string())?;
    std::fs::write(&path, &bytes).map_err(|e| e.to_string())?;
    files.push(record_validated_file(
        root,
        &path,
        "assembly",
        "DATUM",
        std::fs::read(&path).map_err(|e| e.to_string())? == bytes,
        format!("{measured} measurements, {} outstanding issues", errors.len()),
    )?);
    Ok(doc)
}
