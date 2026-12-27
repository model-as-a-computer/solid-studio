//! Local-only M02 reference inspection. Never update the active model
//! from a historical study or present a template as an executed case.
use serde_json::{json, Value};
use solid_moldflow::openfoam::{recording::Study, reference_selection};
use std::path::Path;

pub(super) fn text<'a>(args: &'a Value, key: &str) -> Result<Option<&'a str>, String> {
    args.get(key)
        .map(|v| {
            v.as_str()
                .filter(|s| !s.trim().is_empty())
                .ok_or_else(|| format!("Use a nonempty string for {key}"))
        })
        .transpose()
}

pub(super) fn flag(args: &Value, key: &str) -> Result<bool, String> {
    args.get(key)
        .map(|v| v.as_bool().ok_or_else(|| format!("Expected a boolean for {key}")))
        .transpose()
        .map(|v| v.unwrap_or(false))
}

pub(super) fn optional_number(args: &Value, key: &str) -> Result<Option<f64>, String> {
    args.get(key)
        .map(|v| {
            v.as_f64()
                .filter(|x| x.is_finite())
                .ok_or_else(|| format!("Expected a finite number for {key}"))
        })
        .transpose()
}

pub(super) fn vector(args: &Value, key: &str) -> Result<Option<[f64; 3]>, String> {
    args.get(key)
        .map(|v| {
            let xyz: [f64; 3] =
                serde_json::from_value(v.clone()).map_err(|_| format!("Expected three numbers for {key}"))?;
            if xyz.iter().all(|x| x.is_finite()) {
                Ok(xyz)
            } else {
                Err(format!("Nonfinite {key}"))
            }
        })
        .transpose()
}

pub(super) fn reference_part(args: &Value) -> Result<(), String> {
    if text(args, "part_id")?
        .is_some_and(|id| !matches!(id.to_ascii_lowercase().as_str(), "m02" | "m02_bottom_shell"))
    {
        return Err("This tool uses the M02 reference. To solve on an assembly member, use moldflow_drag_gate with part_id and its mesh.".into());
    }
    Ok(())
}

pub(super) fn batch(args: &Value) -> Result<Value, String> {
    reference_part(args)?;
    let resin = text(args, "resin_id")?.unwrap_or("pc_abs_pc345k");
    let material = solid_moldflow::materials::find_material(resin)?;
    let names: Option<Vec<String>> = args
        .get("gate_candidates")
        .map(|v| serde_json::from_value(v.clone()))
        .transpose()
        .map_err(|e| e.to_string())?;
    let layout = reference_selection(names.as_deref())?;
    let factory = text(args, "factory_pptx")?.map(Path::new);
    let step = text(args, "tool_step")?.map(Path::new);
    let output = text(args, "openfoam_out_dir")?.map(Path::new);
    let Some(archive) = text(args, "recording_path")? else {
        if step.is_some() {
            return Err("A tooling comparison needs recording_path".into());
        }
        let scratch = output
            .is_none()
            .then(crate::study_files::StudyFiles::new)
            .transpose()?;
        let root = output.or_else(|| scratch.as_ref().map(|s| s.path()));
        let rep = solid_moldflow::run_reference_layouts(resin, factory, None, root, 1680., names.as_deref())?;
        if let Some(scratch) = scratch {
            scratch.persist();
        }
        return Ok(json!({"reconciliation":rep,"volume_solver_executed":false,
            "case_status":"review_templates_only","can_approve":false}));
    };
    if output.is_some() {
        return Err("Do not mix an archive comparison with a template output directory".into());
    }
    if material.id != "pc_abs_pc345k" {
        return Err("M02 records require PC-345K".into());
    }
    let study = Study::load(Path::new(archive))?;
    let report = factory.map(|path| study.read_factory(path)).transpose()?;
    let preview = if let Some(path) = step {
        let helper = solid_occt::locate_occt_cli().ok_or("OCCT unavailable")?;
        let cache = solid_domain::resolve_solidworks_home().join("out/step_cache");
        let tool = study.tooling(path, &helper, &cache)?;
        Some(tool.preview(report.as_ref())?)
    } else {
        None
    };
    let mut rows = Vec::new();
    for (i, c) in study.report.candidates.iter().enumerate() {
        if !layout.contains(&c.candidate_id) {
            continue;
        }
        let surface = preview.as_ref().map(|p| {
            json!({
                "method":solid_moldflow::surface_fill::METHOD,
                "targets":p.tool.targets[i],"offsets_mm":p.tool.offsets[i],
                "review_projection":p.review_position(i),"metrics":p.solutions[i].metrics,
                "field_extents":p.fields[i].extent,"coverage_at_half_time_pct":p.time(i,50).1,
            })
        });
        rows.push(json!({"candidate_id":c.candidate_id,"surface":surface,"archive":{
            "sha256":c.mfield_sha256,"raw_peak_mpa":c.raw_openfoam_peak_p_mpa,
            "recorded_clamp_t":c.peak_clamping_ton,"fill_pct":c.final_3d_fill_pct,
            "last_time_s":study.time(i,study.steps(i)).0,"field_extents":study.fields[i].extent,
            "unfilled_vertices":study.fields[i].unfilled
        }}));
    }
    let tooling = preview.as_ref().map(|p| {
        json!({
            "step_sha256":p.tool.hash,"registration":p.tool.registration,
            "volume_cm3":p.tool.volume_cm3,"surface_triangles":p.tool.surface.original.len(),
            "computed_volume_cm3":p.tool.surface.volume_mm3/1000.,
            "collapsed_faces":p.tool.collapsed,"melt_mold_eject_c":p.temperatures,
            "report_settings_sha256":p.settings_sha256,"source_scale_changed":false,
        })
    });
    Ok(json!({"comparison":{
        "part_id":study.report.part_id,"resin":study.report.resin,
        "archive_kind":study.report.source_kind,"archive_mesh_sha256":study.report.meshbin_sha256,
        "archive_topology":study.topology,"factory_report":report,"tooling":tooling,"layouts":rows,
        "limitations":[
            "Chart readings are scale labels. The report does not identify a matching gate layout.",
            "The STEP preview uses projected nominal inlets open simultaneously on one cavity.",
            "Pressure definitions and geometry differ. No agreement score or release follows."
        ]},"volume_solver_executed":false,"can_approve":false}))
}
