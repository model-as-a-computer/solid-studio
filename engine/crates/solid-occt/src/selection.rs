//! Scope edits to one independently verified body, including repeated occurrences.
use super::*;

fn digest(path: &Path) -> Result<String> {
    sha256_file(path)
        .map(|(_, sha)| sha)
        .map_err(|e| OcctError::Hash(e.to_string()))
}

pub(super) fn verify_input(path: &Path) -> Result<()> {
    let i = inspect_step_brep(path)?;
    if i.solid_count != 1 {
        return Err(OcctError::Geometry(format!(
            "Expected one STEP solid, found {}. Select a part_id from cad_import_step.",
            i.solid_count
        )));
    }
    if !i.brep_valid || i.volume_cm3 <= 0. || !i.volume_cm3.is_finite() || i.face_count == 0 {
        return Err(OcctError::Geometry(
            "STEP solid failed topology or volume checks".into(),
        ));
    }
    Ok(())
}

/// Resolve from current source bytes, never construct a path from a caller's part ID.
/// A saved selection may be reused only if the active occurrence still matches.
pub fn dfm_input(
    input: &Path,
    id: Option<&str>,
    expected: Option<&str>,
    active: Option<&AssemblyGraph>,
) -> Result<PathBuf> {
    if let Some(sha) = expected {
        if digest(input)? != sha {
            return Err(OcctError::Geometry(
                "Source changed since selection. Import again.".into(),
            ));
        }
    }
    let Some(id) = id else {
        return Ok(input.to_owned());
    };
    if !input
        .extension()
        .and_then(|ext| ext.to_str())
        .is_some_and(|ext| ext.eq_ignore_ascii_case("step") || ext.eq_ignore_ascii_case("stp"))
    {
        return Err(OcctError::Geometry(
            "part_id selects a STEP occurrence. For meshes, supply the component mesh directly.".into(),
        ));
    }
    let bin = locate_occt_cli().ok_or(OcctError::BinaryNotFound)?;
    let root = solid_domain::resolve_solidworks_home()
        .join("out/step_cache")
        .join(sanitize_dir_stem(input));
    let t = solid_geometry::step::tessellate(&bin, input, &root, 0.45).map_err(OcctError::Geometry)?;
    if expected.is_some_and(|sha| sha != t.manifest.input_sha256) {
        return Err(OcctError::Geometry("STEP changed during selection".into()));
    }
    let p = t
        .manifest
        .parts
        .iter()
        .find(|p| p.part_id == id)
        .ok_or_else(|| OcctError::Geometry(format!("No STEP occurrence {id}")))?;
    let path = p.brep_path.as_deref().map(PathBuf::from).ok_or_else(|| {
        OcctError::Geometry(format!(
            "No unique STEP body for {id}. Use the selected mesh for inspection."
        ))
    })?;
    let sha = digest(&path)?;
    if p.brep_sha256.as_deref() != Some(&sha) {
        return Err(OcctError::Geometry("STEP body changed during selection".into()));
    }
    if let Some(asm) = active {
        let input = std::fs::canonicalize(input)?;
        if std::fs::canonicalize(&asm.source_path).ok().as_ref() == Some(&input) {
            let part = asm
                .parts
                .iter()
                .find(|q| q.part_id == id)
                .ok_or_else(|| OcctError::Geometry(format!("No active STEP occurrence {id}")))?;
            if digest(Path::new(&part.source_mesh_path))? != sha {
                return Err(OcctError::Geometry(
                    "Active STEP selection is stale. Import again.".into(),
                ));
            }
        }
    }
    Ok(path)
}

// The helper may reduce a fillet to fit a short edge or leave an operation unapplied.
// A valid round-trip alone proves neither the modification nor the requested radius.
pub(super) fn check_operations(
    edit: &RawOcctEditOutput,
    draft: f64,
    radius: f64,
    wall: f64,
    shrink: f64,
    core: f64,
) -> Result<()> {
    let ops = &edit.operations_applied;
    let positive = |op: &str, field: &str| {
        op.split_once(field)
            .and_then(|(_, n)| n.strip_suffix(')'))
            .and_then(|n| n.parse::<usize>().ok())
            .is_some_and(|n| n > 0)
    };
    let applied = |prefix: &str, value: f64, field: &str| {
        ops.iter().any(|op| {
            let Some((actual, _)) = op.strip_prefix(prefix).and_then(|s| s.split_once(',')) else {
                return false;
            };
            let Ok(actual) = actual.parse::<f64>() else {
                return false;
            };
            (actual - value).abs() <= 0.005001 && positive(op, field)
        })
    };
    let max_r = (edit.before.dims_mm.iter().copied().fold(f64::INFINITY, f64::min) * 0.12).max(0.25);
    let reason = if !edit.valid_solid
        || !edit.brep_check_passed
        || edit.before.solid_count != 1
        || edit.after.solid_count != 1
        || !edit.after.brep_valid
        || !edit.roundtrip_reread_ok
    {
        "STEP edit failed single-solid validation"
    } else if radius > 0.
        && (radius > max_r + 0.00005
            || !applied("BRepFilletAPI_MakeFillet(radius_mm=", radius, "edges_modified="))
    {
        "OCCT could not apply the requested radius"
    } else if draft > 0. && !applied("BRepOffsetAPI_DraftAngle(deg=", draft, "faces_modified=") {
        "OCCT could not apply the requested draft"
    } else if wall > 0.
        && !ops
            .iter()
            .any(|op| op.starts_with("BRepOffsetAPI_MakeThickSolid(") && op.ends_with(",applied=true)"))
    {
        "OCCT could not apply the requested shell"
    } else if core > 0.
        && (core > edit.before.dims_mm[2] * 0.35 + 0.00005
            || !ops
                .iter()
                .any(|op| op.starts_with("BRepAlgoAPI_Cut(coring_mm=") && op.ends_with(",applied=true)"))
            || (draft == 0.
                && wall == 0.
                && radius == 0.
                && edit.after.volume_cm3
                    >= edit.before.volume_cm3 * edit.scale_factor_applied.powi(3) - 1e-6))
    {
        "OCCT could not remove material at the requested depth"
    } else if (edit.scale_factor_applied - (1. + shrink / 100.)).abs() > 0.000001
        || (shrink > 0.
            && !ops
                .iter()
                .any(|op| op.starts_with("BRepBuilderAPI_Transform(shrinkage_pct=")))
    {
        "OCCT did not apply the requested scale"
    } else if ops.iter().any(|op| op.ends_with(",applied=false)")) {
        "OCCT reported an unapplied edit"
    } else {
        return Ok(());
    };
    Err(OcctError::Geometry(format!(
        "{reason}. Operations: {}",
        ops.join(", ")
    )))
}

/// An independently re-read STEP is authoritative even when the native
/// command uses its in-memory solid for the "after" metrics.
pub(super) fn verify_output(
    edit: &RawOcctEditOutput,
    input: &Path,
    step: &Path,
    stl: Option<&Path>,
) -> Result<OcctInspectReport> {
    if Path::new(&edit.input_path) != input
        || Path::new(&edit.output_step_path) != step
        || edit.output_stl_path.as_deref().map(Path::new) != stl
    {
        return Err(OcctError::Geometry(
            "OCCT returned files for a different request".into(),
        ));
    }
    let r = inspect_step_brep(step)?;
    if !r.brep_valid
        || r.solid_count != 1
        || r.volume_cm3 <= 0.
        || r.face_count == 0
        || (r.volume_cm3 - edit.after.volume_cm3).abs() > 0.001
        || r.face_count != edit.after.face_count
        || (0..3).any(|k| {
            (r.bbox_min_mm[k] - edit.after.bbox_min_mm[k]).abs() > 0.001
                || (r.bbox_max_mm[k] - edit.after.bbox_max_mm[k]).abs() > 0.001
        })
    {
        return Err(OcctError::Geometry("Edited STEP failed reinspection".into()));
    }
    if let Some(path) = stl {
        let tris = read_triangles_mm(path).map_err(OcctError::Geometry)?;
        let m = summarize_tris(&tris);
        // The helper tessellates this visualization with a 0.35 mm chord bound.
        if m.tri_count == 0
            || !(m.volume_cm3 > 0.)
            || (0..3).any(|k| {
                (m.bbox_min[k] - r.bbox_min_mm[k]).abs() > 0.351
                    || (m.bbox_max[k] - r.bbox_max_mm[k]).abs() > 0.351
            })
        {
            return Err(OcctError::Geometry(
                "STL bounds disagree with the re-read STEP".into(),
            ));
        }
    }
    Ok(r)
}

#[cfg(test)]
mod tests {
    use super::*;
    const INSTANCES: &str = include_str!("../../../../shared/solid-geometry/tests/data/instances.step");

    #[test]
    fn edits_select_one_occurrence_and_preserve_other_bodies() {
        if !occt_available() {
            assert!(std::env::var_os("SOLID_STRICT").is_none(), "Missing OCCT");
            return;
        }
        let dir = std::env::temp_dir().join(format!(
            "solid-step-edit-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        std::fs::create_dir(&dir).unwrap();
        let src = dir.join("assembly.step");
        std::fs::write(&src, INSTANCES).unwrap();
        let (import, graph) = import_step_assembly(&src, 0.2, 123, Some(&dir.join("import"))).unwrap();
        assert_eq!(import.part_count, 4);
        let dest = dir.join("edit");
        let request = CadApplyDfmBrepRequest {
            input_path: &src,
            process: "mold",
            draft_deg: 0.,
            fillet_mm: 0.,
            shell_wall_mm: 0.,
            shrinkage_pct: 0.55,
            cnc_corner_r_mm: 0.,
            out_dir: Some(&dest),
        };
        assert!(cad_apply_dfm_brep(&request).is_err());
        assert!(!dest.join("assembly_dfm.step").exists());
        assert!(dfm_input(&src, Some("no-such-part"), None, None).is_err());
        let mut edited = Vec::new();
        for p in &import.parts {
            let selected =
                dfm_input(&src, Some(&p.part_id), Some(&import.input_sha256), graph.as_ref()).unwrap();
            assert_eq!(p.step_instance_path.len(), 2);
            assert_eq!(p.brep_sha256.as_ref(), Some(&digest(&selected).unwrap()));
            let r = cad_apply_dfm_brep(&CadApplyDfmBrepRequest {
                input_path: &selected,
                ..request.clone()
            })
            .unwrap();
            let file = PathBuf::from(r.output_step_path.unwrap());
            assert!(r.valid_solid && r.roundtrip_reread_ok);
            let inspect = inspect_step_brep(&file).unwrap();
            assert_eq!(inspect.solid_count, 1);
            assert!((inspect.volume_cm3 - p.volume_cm3 * 1.0055_f64.powi(3)).abs() < 0.001);
            for axis in 0..3 {
                let delta = inspect.bbox_min_mm[axis] + inspect.bbox_max_mm[axis]
                    - p.bbox_min_mm[axis]
                    - p.bbox_max_mm[axis];
                assert!(delta.abs() < 0.001, "misplaced {}", p.part_id);
            }
            edited.push((file, r.output_step_sha256.unwrap()));
        }
        let component = Path::new(import.parts[0].brep_path.as_ref().unwrap());
        let shell = CadApplyDfmBrepRequest {
            input_path: component,
            shell_wall_mm: 2.2,
            ..request.clone()
        };
        let issued = cad_apply_dfm_brep(&shell).unwrap();
        let cut = issued.cavity_measurement.unwrap();
        assert_eq!(cut.sides.len(), 2);
        assert!((cut.measured_part_mm - 2.2).abs() < 0.005);
        assert!(cut.removed_mm3 > 7000.);
        let spec_path = Path::new(&issued.spec_json_path);
        let spec: serde_json::Value = serde_json::from_slice(&std::fs::read(spec_path).unwrap()).unwrap();
        for key in ["output_step", "output_stl", "output_meshbin"] {
            let path = spec_path
                .parent()
                .unwrap()
                .join(spec[format!("{key}_path")].as_str().unwrap());
            assert_eq!(digest(&path).unwrap(), spec[format!("{key}_sha256")]);
        }
        let core = OcctDfmEditRequest {
            input_step: component.display().to_string(),
            output_step: dir.join("core.step").display().to_string(),
            output_stl: Some(dir.join("core.stl").display().to_string()),
            coring_mm: Some(1.),
            fillet_mm: None,
            draft_deg: None,
            shrinkage_pct: None,
        };
        let pocket = apply_dfm_edit(&core).unwrap();
        assert!((pocket.cavity_measurement.unwrap().measured_part_mm - 1.).abs() < 0.005);
        // A second caller may never replace either member of a published pair.
        assert!(apply_dfm_edit(&core).is_err());
        assert_eq!(
            digest(Path::new(&core.output_step)).unwrap(),
            pocket.output_step_sha256
        );
        let previous = std::fs::read_dir(&dest).unwrap().count();
        // OCCT may report applied=true for this no-op offset, or silently
        // clamp the requested radius. No new output revision is valid.
        for (shell_wall_mm, fillet_mm) in [(35., 0.), (0., 10.)] {
            assert!(cad_apply_dfm_brep(&CadApplyDfmBrepRequest {
                shell_wall_mm,
                fillet_mm,
                ..shell.clone()
            })
            .is_err());
        }
        assert_eq!(previous, std::fs::read_dir(&dest).unwrap().count());
        for p in &import.parts {
            let path = Path::new(p.brep_path.as_ref().unwrap());
            assert_eq!(Some(digest(path).unwrap()), p.brep_sha256);
        }
        for (file, sha) in edited {
            assert_eq!(digest(&file).unwrap(), sha);
        }
        assert_eq!(digest(&src).unwrap(), import.input_sha256);
        std::fs::write(&src, format!("{}\n", INSTANCES)).unwrap();
        assert!(dfm_input(&src, Some("part_001"), Some(&import.input_sha256), None).is_err());
        std::fs::remove_dir_all(dir).unwrap();
    }
}
