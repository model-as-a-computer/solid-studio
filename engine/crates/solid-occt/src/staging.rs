//! Keep OCCT and mesh outputs private until all requested operations and
//! round trips succeed. In particular, native tools may write a STEP and
//! still return an invalid operation report.
use super::*;
use std::{
    fs,
    time::{SystemTime, UNIX_EPOCH},
};

pub(super) fn digest(path: &Path) -> Result<String> {
    sha256_file(path)
        .map(|(_, s)| s)
        .map_err(|e| OcctError::Hash(e.to_string()))
}

fn name() -> String {
    use std::sync::atomic::{AtomicU64, Ordering};
    static NEXT: AtomicU64 = AtomicU64::new(0);
    let n = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_nanos();
    format!(
        "{n}-{}-{}",
        std::process::id(),
        NEXT.fetch_add(1, Ordering::Relaxed)
    )
}

struct Private(PathBuf);

impl Private {
    fn create(root: &Path) -> Result<Self> {
        fs::create_dir_all(root)?;
        let path = root.join(format!(".dfm-stage-{}", name()));
        fs::create_dir(&path)?;
        Ok(Self(path))
    }
}

impl Drop for Private {
    fn drop(&mut self) {
        if !self.0.as_os_str().is_empty() {
            let _ = fs::remove_dir_all(&self.0);
        }
    }
}

fn check_source(input: &Path, expected: &str) -> Result<()> {
    if digest(input)? != expected {
        return Err(OcctError::Geometry(
            "Input changed during DFM. Re-import the selected component.".into(),
        ));
    }
    Ok(())
}

fn candidate(output: &Path) -> Result<Private> {
    if output.file_name().is_none() || output.try_exists()? {
        return Err(OcctError::Geometry(format!(
            "Select a new file for this revision. Output is in use or invalid ({})",
            output.display()
        )));
    }
    Private::create(output.parent().unwrap_or(Path::new(".")))
}

/// The legacy API accepts independent STEP and STL paths, possibly on two
/// volumes. Publish the optional preview first, then a no-clobber STEP.
pub(super) fn edit(req: &OcctDfmEditRequest) -> Result<OcctDfmEditResult> {
    let src = Path::new(&req.input_step);
    let sha = digest(src)?;
    let step = Path::new(&req.output_step);
    let stl = req.output_stl.as_deref().map(Path::new);
    if stl == Some(step) {
        return Err(OcctError::Geometry("STEP and STL require distinct paths".into()));
    }
    let step_dir = candidate(step)?;
    let stl_dir = stl.map(candidate).transpose()?;
    let staged_step = step_dir.0.join("edit.step");
    let staged_stl = stl_dir.as_ref().map(|p| p.0.join("edit.stl"));
    let mut report = super::run_edit(&OcctDfmEditRequest {
        output_step: staged_step.display().to_string(),
        output_stl: staged_stl.as_deref().map(|p| p.display().to_string()),
        ..req.clone()
    })?;
    check_source(src, &sha)?;
    let preview = staged_stl.as_deref().zip(stl);
    if let Some((data, path)) = preview {
        fs::hard_link(data, path)?;
    }
    if let Err(e) = fs::hard_link(&staged_step, step) {
        if let Some((data, path)) = preview {
            if digest(data).ok().is_some_and(|d| digest(path).ok() == Some(d)) {
                let _ = fs::remove_file(path);
            }
        }
        return Err(e.into());
    }
    report.output_step_path = req.output_step.clone();
    report.after.input_path = req.output_step.clone();
    report.output_stl_path = req.output_stl.clone();
    Ok(report)
}

/// Tool 51 publishes the entire set using one same-volume rename. The
/// on-disk spec travels with the files in the production ZIP and therefore
/// uses names relative to its own directory. The RPC returns usable paths.
pub(super) fn bundle(req: &CadApplyDfmBrepRequest<'_>, root: &Path) -> Result<CadApplyDfmBrepReport> {
    let sha = digest(req.input_path)?;
    let mut temp = Private::create(root)?;
    let dest = root.join(format!("edit-{}-{}", &sha[..16], name()));
    let mut report = super::generate_bundle(req, &temp.0)?;
    if !report.valid_solid || !report.roundtrip_reread_ok {
        return Err(OcctError::Geometry("DFM validation failed".into()));
    }
    let spec_file = PathBuf::from(&report.spec_json_path);
    let mut spec = serde_json::to_value(&report)?;
    spec["input_sha256"] = sha.clone().into();
    spec["input_path"] = req
        .input_path
        .file_name()
        .unwrap_or_default()
        .to_string_lossy()
        .to_string()
        .into();
    spec["paths_relative_to"] = "spec_directory".into();
    let mut move_file = |key: &str, path: &mut String| -> Result<()> {
        let src = Path::new(path);
        let relative = src
            .strip_prefix(&temp.0)
            .map_err(|_| OcctError::Geometry("Output outside staging directory".into()))?;
        if key != "spec_json_path" {
            let hash = digest(src)?;
            spec[format!("{}_sha256", key.trim_end_matches("_path"))] = hash.into();
        }
        spec[key] = relative.display().to_string().into();
        *path = dest.join(relative).display().to_string();
        Ok(())
    };
    if let Some(step) = &mut report.output_step_path {
        move_file("output_step_path", step)?;
    }
    move_file("output_stl_path", &mut report.output_stl_path)?;
    move_file("output_meshbin_path", &mut report.output_meshbin_path)?;
    move_file("spec_json_path", &mut report.spec_json_path)?;
    fs::write(spec_file, serde_json::to_vec_pretty(&spec)?)?;
    check_source(req.input_path, &sha)?;
    fs::rename(&temp.0, dest)?;
    temp.0.clear();
    Ok(report)
}

/// Re-import the actual STEP with finer chords than the viewport. Repeat
/// the same draft, fillet and scale without the cavity to isolate its effect.
pub(super) fn measure_step(
    reference: CadApplyDfmBrepRequest<'_>,
    step: &Path,
    shell: bool,
    requested: f64,
) -> Result<solid_geometry::dfm::cavity::Measurement> {
    let check = Private::create(
        step.parent()
            .ok_or_else(|| OcctError::Geometry("Missing working directory".into()))?,
    )?;
    let plain = super::generate_bundle(&reference, &check.0)?;
    let baseline = plain
        .output_step_path
        .ok_or_else(|| OcctError::Geometry("Missing reference STEP".into()))?;
    let bin = locate_occt_cli().ok_or(OcctError::BinaryNotFound)?;
    let reload = |input: &Path| -> Result<Vec<solid_geometry::Triangle>> {
        let t = solid_geometry::step::tessellate(&bin, input, &check.0, 0.05).map_err(OcctError::Geometry)?;
        let [part] = t.manifest.parts.as_slice() else {
            return Err(OcctError::Geometry(
                "Cavity verification requires a single solid".into(),
            ));
        };
        let triangles = read_triangles_mm(Path::new(&part.stl_path)).map_err(OcctError::Geometry)?;
        Ok(triangles
            .into_iter()
            .map(|t| t.map(|p| p.map(|v| v as f32)))
            .collect())
    };
    solid_geometry::dfm::cavity::measure(
        &reload(Path::new(&baseline))?,
        &reload(step)?,
        shell,
        requested,
        1. + reference.shrinkage_pct / 100.,
    )
    .map_err(OcctError::Geometry)
}
