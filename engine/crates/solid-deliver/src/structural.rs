//! Apply the same per-member load study to design changes, advice and delivery.
use serde_json::{json, Value};
use solid_domain::{AssemblyGraph, ProcessKind};
use solid_moldflow::mechanics::Programs;
pub use solid_moldflow::member::{Results, Study, MANUFACTURED};

/// Applies only to manufactured items. Purchases retain their category.
pub(crate) fn process_pool(value: &Value) -> Result<Vec<ProcessKind>, String> {
    if value.is_null() {
        return Ok(MANUFACTURED.to_vec());
    }
    let list: Vec<ProcessKind> = serde_json::from_value(value.clone()).map_err(|_| "Invalid process pool")?;
    if list.is_empty()
        || list.len() > MANUFACTURED.len()
        || list
            .iter()
            .enumerate()
            .any(|(i, k)| !MANUFACTURED.contains(k) || list[..i].contains(k))
    {
        return Err("Select a nonempty set of manufacturing processes".into());
    }
    Ok(list)
}

/// Generate the final load report from the newly reconstructed geometry and
/// the actual manufacturing assignments. A client-side PASS has no standing.
pub fn release_study(
    g: &AssemblyGraph,
    revision: Option<&crate::release::Revision>,
) -> Result<(Programs, Value), String> {
    let count = g.parts.iter().filter(|p| !p.metrics.is_tiny_hardware).count();
    if count == 0 {
        return Ok((
            Programs::new(),
            json!({"scope":"purchased_members_only","not_applicable":true,
           "complete":true,"passed":true,"members":{},"risks":[],"errors":{}}),
        ));
    }
    let Some(r) = revision else {
        return Ok((
            Programs::new(),
            json!({"complete":false,"passed":false,"members":{},"risks":[],
           "errors":{"revision":"A release requires a bound load case for every manufactured member"}}),
        ));
    };
    let programs: Programs = serde_json::from_value(r.settings["mechanical_by_part"].clone())
        .map_err(|e| format!("Missing or invalid member load cases: {e}"))?;
    let goal = &r.settings["goal"];
    let target = goal["target_safety"]
        .as_f64()
        .ok_or("Missing target safety factor")?;
    if goal["load_kg"] != r.load_kg {
        return Err("Mechanical load differs from design target".into());
    }
    for (id, spec) in &programs {
        spec.boundary.validate()?;
        if spec.materials.filament != r.fdm.filament
            || r.settings["resin"] != spec.materials.resin
            || spec.materials.powder != crate::release::powder_grade(Some(r), id)
        {
            return Err(format!(
                "Structural material does not match manufacturing settings for {id}"
            ));
        }
    }
    let mut report = Study::run(g, Some(&programs), r.load_kg * 9.81, target, false)?.status(g);
    report["revision"] = json!(r.revision);
    report["source_sha256"] = json!(r.source_sha256);
    report["mechanical_by_part"] = json!(programs);
    Ok((programs, report))
}
