//! Tool 45. Measure what can be replayed on this assembly. A status flag or
//! a matching file stem supplies neither a new mesh nor a stress result.
use crate::{allocation::validate, morph::Mesh, process_stages::load_triangles_mm};
use solid_domain::{AssemblyDfmDeltaReport, AssemblyGraph, PartDfmDeltaItem, ProcessKind};
use solid_geometry::{dfm, Changes, Triangle};
use solid_ingest::assembly::{compute_part_metrics, quote_for_unit};
use solid_moldflow::{
    bvh_undercut::TriMeshMm,
    mechanics::{Programs, Spec},
    member::Study,
    structural_fea::compare_on_mesh,
};
use std::{
    collections::{BTreeMap, HashSet},
    path::{Path, PathBuf},
};

#[derive(Clone, Debug)]
pub struct IssuedEdit {
    pub original: String,
    pub finished: String,
    pub mesh: Mesh,
    pub path: PathBuf,
    pub process: ProcessKind,
}
pub type Issued = BTreeMap<String, IssuedEdit>;
pub type Proposed = BTreeMap<String, Changes>;

pub fn local_mesh(mesh: &Mesh) -> Vec<Triangle> {
    mesh.iter().map(|t| t.map(|p| p.map(|v| v as f32))).collect()
}

pub fn evaluate_assembly_dfm_delta(
    asm: &AssemblyGraph,
    batch: u32,
    ids: &HashSet<String>,
) -> Result<AssemblyDfmDeltaReport, String> {
    if !ids.is_empty() {
        return Err("An edit requires matching source and edited geometry, not just a part ID".into());
    }
    evaluate(asm, batch, 1., 1.8, None, &Issued::new(), &Proposed::new())
}

fn money(x: f64) -> f64 {
    (x * 100.).round() / 100.
}

pub fn evaluate(
    asm: &AssemblyGraph,
    batch: u32,
    load: f64,
    target: f64,
    programs: Option<&Programs>,
    applied: &Issued,
    proposed: &Proposed,
) -> Result<AssemblyDfmDeltaReport, String> {
    validate(asm, batch)?;
    if applied.keys().chain(proposed.keys()).any(|id| {
        !asm.parts
            .iter()
            .any(|p| p.part_id == *id && !p.is_purchased())
    }) {
        return Err("Edited member is not a manufactured part in this assembly".into());
    }
    if proposed.keys().any(|id| applied.contains_key(id)) {
        return Err("Compare a proposal with its source in a separate evaluation".into());
    }
    let study = Study::run(asm, programs, load * 9.81, target, false)?;
    let mut missing = Vec::new();
    let mut items = Vec::new();
    let (mut base, mut base_tool, mut current, mut tool, mut potential) = (0., 0., 0., 0., 0.);
    let mut factors = Vec::new();
    let mut count = 0;
    let mut proposed_pass = true;
    let mut pass = true;
    let default = Spec::default();
    for p in &asm.parts {
        let id = &p.part_id;
        let kind = p.assigned_process;
        let family = p
            .selected_quote()
            .filter(|_| kind == ProcessKind::Mold)
            .and_then(|q| q.steel_tool);
        let price = |m| {
            quote_for_unit(m, batch, family, asm.shares_tool(p))
                .1
                .into_iter()
                .find(|q| q.process == kind)
                .ok_or("Missing process price")
        };
        let before = price(&p.metrics)?;
        base += before.unit_cost_cny;
        base_tool += before.tooling_cost_cny;
        current += before.unit_cost_cny;
        tool += before.tooling_cost_cny;
        potential += before.unit_cost_cny;
        if p.is_purchased() {
            continue;
        }
        let prior = study.get(p, kind);
        let committed = applied.get(id);
        let pending = proposed.get(id);
        let baseline_ok = prior.is_some_and(|r| r.verdict == "PASS");
        if committed.is_none() {
            pass &= baseline_ok;
            if let Some(r) = prior {
                factors.push(r.min_fos)
            } else {
                missing.push(id.clone())
            }
        }
        if committed.is_none() && pending.is_none() {
            proposed_pass &= baseline_ok;
            continue;
        }
        let path = Path::new(&p.meshbin_path);
        let source = load_triangles_mm(path)?;
        let local = local_mesh(&source);
        let original = dfm::digest(&local);
        let (finished, label) = if let Some(edit) = committed {
            if original != edit.original
                || edit.process != kind
                || edit.finished != dfm::digest(&local_mesh(&edit.mesh))
            {
                return Err(format!("Stale or incompatible edit for {id}"));
            }
            (edit.mesh.clone(), "已核验的成品 STEP")
        } else {
            let changes = pending.unwrap();
            if changes
                .adaptation
                .as_ref()
                .is_some_and(|a| a.recipe.process() != kind.as_str())
                || changes
                    .allowance
                    .as_ref()
                    .is_some_and(|a| a.process != kind.as_str())
            {
                return Err(format!(
                    "Proposed edit does not match the assigned process for {id}"
                ));
            }
            let output = solid_geometry::replay(local.clone(), changes)
                .map_err(|e| format!("Cannot replay DFM on {id}: {e}"))?;
            (
                output.iter().map(|t| t.map(|p| p.map(f64::from))).collect(),
                "当前网格的改模预览",
            )
        };
        let result = local_mesh(&finished);
        let digest = dfm::digest(&result);
        if digest == original {
            return Err(format!("No geometric change for {id}"));
        }
        let metrics = compute_part_metrics(&finished, id, &p.meshbin_path);
        if !metrics.is_watertight {
            return Err(format!("Edited mesh for {id} is not a closed solid"));
        }
        let after = price(&metrics)?;
        let spec = programs.and_then(|v| v.get(id)).unwrap_or(&default);
        let mesh = TriMeshMm::from_tris(finished)?;
        let solved = compare_on_mesh(&mesh, path, id, spec, load * 9.81, target, &[kind], None)?;
        let r = solved
            .get(&kind)
            .ok_or_else(|| format!("No valid load result for changed part {id}"))?;
        let ok = r.verdict == "PASS";
        proposed_pass &= ok;
        let unit_delta = money(after.unit_cost_cny - before.unit_cost_cny);
        let tooling_delta = money(after.tooling_cost_cny - before.tooling_cost_cny);
        potential += unit_delta;
        if committed.is_some() {
            pass &= ok;
            count += 1;
            factors.push(r.min_fos);
            current += unit_delta;
            tool += tooling_delta;
        }
        items.push(PartDfmDeltaItem {
            part_id: id.clone(),
            process: kind,
            change_label: label.into(),
            status: if committed.is_some() { "applied" } else { "pending" }.into(),
            unit_delta_cny: unit_delta,
            tooling_delta_cny: tooling_delta,
            exterior_delta_mm: dfm::rim_displacement(&local, &result).ok(),
            safety_factor: Some(r.min_fos),
            original_mesh_sha256: original,
            finished_mesh_sha256: digest,
            baseline_safety_factor: prior.map(|r| r.min_fos),
            max_displacement_mm: Some(r.max_disp_mm),
            strength_pass: ok,
        });
    }
    let pending = money(current - potential);
    let min_safety_factor = factors.into_iter().reduce(f64::min);
    let tested = min_safety_factor.is_some();
    Ok(AssemblyDfmDeltaReport{
        assembly_name:asm.assembly_name.clone(),batch_qty:batch,
        baseline_unit_tco_cny:money(base),current_unit_tco_cny:money(current),
        potential_after_all_dfm_unit_cny:money(potential),baseline_tooling_cny:money(base_tool),
        current_tooling_cny:money(tool),tooling_saved_cny:money(base_tool-tool),
        pending_unit_savings_cny:pending,pending_batch_savings_cny:money(pending*batch as f64),
        min_safety_factor,load_kg:load,required_safety_factor:target,unverified_parts:missing,
        potential_strength_pass:proposed_pass && tested,
        strength_guardrail_pass:pass && tested,applied_count:count,pending_count:items.len()-count,dfm_items:items,
        scope:"Independent static member studies. Unit and tooling deltas are new minus original, using the same assembly quote schedule. Negative savings are cost increases.".into()
    })
}
