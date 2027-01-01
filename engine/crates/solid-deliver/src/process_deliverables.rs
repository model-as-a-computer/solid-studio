//! Per-process artifacts, component reinspection and an indexed release
//! manifest. Files with incomplete validation may only be issued as drafts.

use crate::fab_beads::{slice_oriented, FabSliceRequest};
use crate::iso_drawing_pdf::{draw_part, generate_assembly_guide_pdf, Iso2dDrawingRequest};
use crate::release::{self, Revision};
use crate::step::write_faceted_brep_step;
use crate::threemf::write_powder_3mf;
use solid_domain::{
    AssemblyGraph, DecisionState, PartNode, ProcessDeliverableFile, ProcessDeliverablesReport,
    ProcessKind,
};
use solid_ingest::assembly::{load_universal_assembly, quote_for_unit};
use solid_ingest::sha256_file;
use solid_moldflow::assembly_fit::yield_from_fit;
use solid_moldflow::bvh_undercut::analyze_ejection_with_channels;
use solid_moldflow::datum_lock::{datum_lock_and_offset, DatumLockRequest};
use solid_moldflow::materials_db::resolve_mold_grade;
use solid_moldflow::packing_cooling::{simulate_packing_and_cooling, PackingCoolingRequest};
use solid_moldflow::sla_slicer::{prepare_sla_job, read_sld1, SlaSliceTilesRequest};
use solid_moldflow::warpage_fea::{
    simulate_warpage_controlled, WarpageControls, WarpageFeaRequest,
};
use solid_occt::dfm_mesh::{read_triangles_mm, write_binary_stl};
use solid_occt::{cad_apply_dfm_brep, CadApplyDfmBrepRequest};
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};

mod bom;
mod cnc;
mod filament;
mod mold;
mod mold_report;
mod powder;
mod resin;
#[cfg(test)]
mod tests;

/// All five process writers share the same approved assembly and staging
/// directory. Only their coordinator can publish an indexed package.
struct Output<'a> {
    root: &'a Path,
    assembly: &'a AssemblyGraph,
    revision: Option<&'a Revision>,
    rates: &'a serde_json::Value,
    inspection_only: bool,
    files: &'a mut Vec<ProcessDeliverableFile>,
    sources: &'a mut crate::datum_audit::Sources,
    preview_conflicts: &'a mut Vec<String>,
}

impl<'a> Output<'a> {
    fn previews(
        &self,
        key: &str,
        process: ProcessKind,
    ) -> Result<Option<&'a serde_json::Map<String, serde_json::Value>>, String> {
        let Some(value) = self.revision.and_then(|rev| rev.settings.get(key)) else {
            return Ok(None);
        };
        let map = value
            .as_object()
            .ok_or_else(|| format!("Invalid {key} preview evidence"))?;
        if map.keys().any(|id| {
            !self
                .assembly
                .parts
                .iter()
                .any(|p| p.part_id == *id && p.assigned_process == process)
        }) {
            return Err(format!("Unexpected preview member in {key}"));
        }
        Ok(Some(map))
    }
}

fn part_mesh_path(p: &PartNode) -> PathBuf {
    PathBuf::from(&p.meshbin_path)
}

#[derive(Debug, Clone)]
pub struct ExportProcessDeliverablesRequest<'a> {
    pub assembly_path: Option<&'a Path>,
    pub active_assembly: Option<&'a AssemblyGraph>,
    pub batch_qty: u32,
    pub out_dir: Option<&'a Path>,
    pub unit_overrides: Option<&'a HashMap<String, String>>,
    pub material_id: Option<&'a str>,
}

fn round2(v: f64) -> f64 {
    (v * 100.0).round() / 100.0
}

pub(crate) use solid_domain::delivery_slug as sanitize_slug;

fn is_component_brep(path: &Path) -> bool {
    path.extension()
        .and_then(|p| p.to_str())
        .is_some_and(|e| e.eq_ignore_ascii_case("step") || e.eq_ignore_ascii_case("stp"))
}

/// Load any `.urdf`, `.stp`/`.step`, or `.stl` into an `AssemblyGraph` for universal delivery.
pub fn load_any_assembly_for_v24(
    path: &Path,
    batch_qty: u32,
    cache_dir: &Path,
) -> Result<AssemblyGraph, String> {
    let loaded =
        load_universal_assembly(path, batch_qty, cache_dir, None).map_err(|e| e.to_string())?;
    Ok(loaded.assembly)
}

/// Tool 54 exports a draft until the caller supplies an approved revision.
#[allow(clippy::disallowed_types, clippy::disallowed_methods)]
pub fn export_process_deliverables(
    req: &ExportProcessDeliverablesRequest<'_>,
) -> Result<ProcessDeliverablesReport, String> {
    export_revision(req, None)
}

pub fn export_revision(
    req: &ExportProcessDeliverablesRequest<'_>,
    revision: Option<&Revision>,
) -> Result<ProcessDeliverablesReport, String> {
    let t0 = std::time::Instant::now();
    let profile = revision.map(|r| r.fdm.clone()).unwrap_or_default();
    let publication = crate::publication::Publication::begin(req, revision)?;
    let batch = req.batch_qty;
    let out_dir = publication.stage.clone();
    let mut asm = if let Some(p) = req.assembly_path {
        // Place temporary assembly cache outside `out_dir` so ZERO unindexed files ever appear in `out_dir`!
        let cache = std::env::temp_dir()
            .join("solid_deliv_cache")
            .join(&publication.digest);
        load_any_assembly_for_v24(p, batch, &cache)?
    } else if let Some(a) = req.active_assembly {
        a.clone()
    } else {
        return Err("Either 'assembly_path' or an active loaded assembly is required".to_string());
    };
    asm.batch_qty = batch;

    if asm.loaded_source_sha256 != publication.digest {
        return Err("The input changed after import. Reload before exporting.".into());
    }
    let scoped = revision.and_then(|r| r.settings.get("parts_only_subsystem"));
    if let (Some(value), Some(r)) = (scoped, revision) {
        let scope: solid_domain::SubsystemIssue =
            serde_json::from_value(value.clone()).map_err(|e| e.to_string())?;
        if scope.revision()? != r.revision || !r.settings["criteria"].is_null() {
            return Err("Invalid subsystem revision or whole-robot criteria".into());
        }
        let includes = |id: &String| scope.member_paths.contains_key(id);
        for unit in &asm.units {
            if unit.locked_indivisible && unit.part_ids.iter().any(includes)
                && !unit.part_ids.iter().all(includes)
            {
                return Err(format!("Partial locked unit {}", unit.unit_id));
            }
        }
        asm.parts.retain(|p| includes(&p.part_id));
        if asm.parts.len() != scope.member_paths.len() {
            return Err("Unknown subsystem members".into());
        }
        asm.units.clear(); // bind_assignments rebuilds from the checked revision.
        asm.assembly_name = format!("Subsystem parts · {}", scope.version);
    }
    let mut nominal = asm.clone();
    release::bind_assignments(&mut asm, req.unit_overrides, revision)?;
    if scoped.is_some() {
        // Publication still verifies the original source before and after issue.
        // Do not copy the parent URDF or apply its joints to an incomplete graph.
        for graph in [&mut asm, &mut nominal] {
            graph.source_path.clear();
            graph.source_format = "subsystem".into();
            for axis in 0..3 {
                graph.bbox_min_mm[axis] = graph.parts.iter().map(|p| p.metrics.bbox_min_mm[axis]).fold(f32::INFINITY, f32::min);
                graph.bbox_max_mm[axis] = graph.parts.iter().map(|p| p.metrics.bbox_max_mm[axis]).fold(f32::NEG_INFINITY, f32::max);
            }
        }
    }
    for (design, issued) in nominal.parts.iter_mut().zip(&asm.parts) {
        design.assigned_process = issued.assigned_process;
    }
    let mut sources = crate::datum_audit::Sources::new();
    let mut preview_conflicts = Vec::new();
    let rates = revision.map_or(&serde_json::Value::Null, |r| &r.settings["quotes"]);
    release::apply_quotes(&mut asm, rates)?;
    let mut filenames = HashSet::new();
    for part in &asm.parts {
        if !filenames.insert(sanitize_slug(&part.part_id).to_lowercase()) {
            return Err(format!(
                "Conflicting artifact basename for {}",
                part.part_id
            ));
        }
        if part.assigned_process != ProcessKind::StandardHardware
            && !Path::new(&part.meshbin_path).is_file()
        {
            return Err(format!("Missing component geometry for {}", part.part_id));
        }
    }
    let invalid_solids = asm
        .parts
        .iter()
        .filter(|p| {
            p.assigned_process != ProcessKind::StandardHardware
                && !p.metrics.printable_solid()
        })
        .map(|p| p.part_id.clone())
        .collect::<Vec<_>>();
    // Visual references may include an open screen, a partial scan, or
    // intersecting shells. Preserve the assembly evidence and avoid any
    // machine job or purchasing instruction for such a revision.
    let inspect_only = !invalid_solids.is_empty();
    if inspect_only {
        for unit in &mut asm.units {
            unit.deliverable_ready = false;
            unit.deliverable_label = "仅供检查 · 未生成生产文件".into();
        }
    }
    let geometry = asm.parts.iter().map(|p|{
        let m=&p.metrics;
        if m.mesh_sha256.is_none() {
            return Err(format!("Reload {} to verify the component mesh", p.part_id));
        }
        let mesh=solid_ingest::indexed_mesh::read_part_mm(p)?;
        let mesh=mesh.into_iter().map(|t|t.map(|v|v.map(|x|x as f32))).collect::<Vec<_>>();
        Ok((&p.part_id,serde_json::json!({"triangles":m.tri_count,"bounds_mm":[m.bbox_min_mm,m.bbox_max_mm],
            "is_watertight":m.is_watertight,"unpaired_or_inconsistent_edges":m.boundary_edges,
            "volume_cm3":if m.is_watertight && m.volume_cm3>0.{Some(m.volume_cm3)}else{None},
            "slice_mesh_sha256":solid_geometry::dfm::digest(&mesh),
            "sha256":m.geometry_sha256,"requires_solid":p.assigned_process!=ProcessKind::StandardHardware})))
    }).collect::<Result<std::collections::BTreeMap<_,_>,String>>()?;
    let pending_part_count = asm
        .parts
        .iter()
        .filter(|p| revision.is_none() || p.decision_state != DecisionState::Committed)
        .count();

    let dir_bom = out_dir.join("01_bom");
    let dir_asm = out_dir.join("07_assembly");
    std::fs::create_dir_all(&dir_bom).map_err(|e| e.to_string())?;
    std::fs::create_dir_all(&dir_asm).map_err(|e| e.to_string())?;

    let mat = resolve_mold_grade(
        if asm
            .parts
            .iter()
            .any(|p| p.assigned_process == ProcessKind::Mold)
        {
            req.material_id
        } else {
            None
        },
    )?;
    let mut files: Vec<ProcessDeliverableFile> = Vec::new();
    let (programs, mut study) = crate::structural::release_study(&asm, revision)?;
    // Solver requests use absolute paths on this machine. The recipient
    // identifies the same member by the digest of the actual solver input.
    for p in &asm.parts {
        if let Some(path) = study["members"][&p.part_id]["result"]
            .get("mesh_path")
            .and_then(|v| v.as_str())
        {
            let digest = sha256_file(Path::new(path)).map_err(|e| e.to_string())?.1;
            study["members"][&p.part_id]["result"]["mesh_path"] = format!("sha256:{digest}").into();
        }
    }
    let study_path = dir_asm.join("member_static_load.json");
    let encoded = serde_json::to_vec_pretty(&study).map_err(|e| e.to_string())?;
    std::fs::write(&study_path, &encoded).map_err(|e| e.to_string())?;
    let structural_ok = study["passed"] == true && study["complete"] == true;
    files.push(record_validated_file(
        &out_dir,
        &study_path,
        "assembly",
        "STRUCTURAL",
        std::fs::read(&study_path).map_err(|e| e.to_string())? == encoded,
        format!("Independent member static load, passed {structural_ok}"),
    )?);

    // =========================================================================
    // 1. 01_bom/procurement_bom.csv (UTF-8 BOM Excel-ready multi-batch BOM)
    // =========================================================================
    let bom_csv_path = dir_bom.join(if inspect_only {
        "inspection_only.csv"
    } else {
        "procurement_bom.csv"
    });
    let specs = revision
        .map(|r| solid_domain::procurement::read(&r.settings))
        .transpose()?
        .unwrap_or_default();
    let mut missing_specs = asm
        .parts
        .iter()
        .filter(|p| p.is_purchased() && !specs.contains_key(&p.part_id))
        .map(|p| p.part_id.clone())
        .collect::<Vec<_>>();
    missing_specs.sort();
    let bom_rows = bom::write_procurement_bom_csv(
        &asm,
        &specs,
        &mat.grade_code,
        &profile.filament,
        revision,
        rates,
        inspect_only,
        &bom_csv_path,
    )?;
    files.push(record_validated_file(
        &out_dir,
        &bom_csv_path,
        "bom",
        "CSV",
        bom_rows >= 1,
        format!(
            "UTF-8 BOM CSV with {} unit rows (N=50/200/1000/5000)",
            bom_rows
        ),
    )?);

    let parts = |process| {
        asm.parts
            .iter()
            .filter(|p| p.assigned_process == process)
            .collect::<Vec<_>>()
    };
    let fdm_parts = parts(ProcessKind::Fdm);
    let mold_parts = parts(ProcessKind::Mold);
    let cnc_parts = parts(ProcessKind::Cnc);
    let sla_parts = parts(ProcessKind::Sla);
    let sls_parts = parts(ProcessKind::SlsMjf);

    let mut output = Output {
        root: &out_dir,
        assembly: &asm,
        revision,
        rates,
        inspection_only: inspect_only,
        files: &mut files,
        sources: &mut sources,
        preview_conflicts: &mut preview_conflicts,
    };
    let fdm_gcode_count = output.filament(&fdm_parts, &profile, &programs)?;
    let mold = output.mold(&mold_parts, &mat, &programs)?;
    let cnc = output.cnc(&cnc_parts)?;
    let sla = output.resin(&sla_parts)?;
    let powder = output.powder(&sls_parts)?;
    // Assembly guide PDF
    let mut datum_rep = datum_lock_and_offset(&DatumLockRequest {
        assembly: &asm,
        source_path: &asm.source_path,
        project_dir: None,
        spatial_pins: &[],
    })?;
    let audit =
        crate::datum_audit::audit(&out_dir, &asm, &nominal, revision, &sources, &mut files)?;
    // A pre-enlarged bore must not receive a second allowance in the
    // inspection guide. Give the measured digital diameter, without
    // inferring a thread specification from its new size.
    if let Some(rev) = revision {
        release::finished_datums(&mut datum_rep, &rev.settings["geometry_changes"]);
    }
    let layout = if revision.is_some_and(|r| r.settings["cooling"] == "StraightDrilled") {
        "straight"
    } else {
        "conformal"
    };
    let fit = solid_moldflow::assembly_fit::fit_with_settings(
        &asm,
        &asm.source_path,
        false,
        revision.map(|_| &programs),
        layout,
    )?;
    let mc_rep = yield_from_fit(&asm, &fit, 1000, 2026_0300)?;
    let asm_guide_path = dir_asm.join("assembly_guide_a4.pdf");
    let (guide_sz, _) = generate_assembly_guide_pdf(
        &asm,
        &datum_rep,
        if mc_rep.trials > 0 {
            mc_rep.pre_fix_yield_pct
        } else {
            f64::NAN
        },
        &asm_guide_path,
    )?;
    use solid_ingest::assembly::guide::Plan;
    let plan = Plan::read(
        Path::new(&asm.source_path),
        asm.parts.iter().map(|p| p.part_id.clone()),
    )?;
    let guide_ok = std::fs::read(&asm_guide_path)
        .map(|b| {
            guide_sz == b.len() as u64
                && crate::iso_drawing_pdf::validate_drawing_pdf(
                    &b,
                    asm.parts.len() + plan.extra_pages(),
                )
                && plan.matches(&b, |id| {
                    let part = asm.parts.iter().find(|p| p.part_id == id)?;
                    Some(Plan::part_tag(
                        id,
                        part.assigned_process.as_str(),
                        geometry.get(&part.part_id)?["slice_mesh_sha256"].as_str()?,
                    ))
                })
        })
        .unwrap_or(false);
    files.push(record_validated_file(
        &out_dir,
        &asm_guide_path,
        "assembly",
        "PDF",
        guide_ok,
        format!("A4 per-part assembly inspection PDF ({} bytes)", guide_sz),
    )?);

    // Bind release checks to the re-read inventory.
    // Reuse the exact approved mechanical settings and results from G5.
    let displacement = asm
        .parts
        .iter()
        .filter_map(|p| {
            study["members"][&p.part_id]["result"]["max_disp_mm"]
                .as_f64()
                .map(|v| (p.part_id.clone(), v))
        })
        .collect();
    let contact = solid_moldflow::assembly_fit::audit_assembly(
        &asm,
        &asm.source_path,
        revision.map_or(1.0, |r| r.load_kg),
        24,
        None,
        &displacement,
        Some(&programs),
        None,
        layout,
        Some(&fit),
    )?;
    let single = asm.parts.len() == 1;
    // Refuse a positive gate for unexamined motion. If the starting pose
    // already intersects, publish its evidence and the list still to test.
    let mut joint_tests = Vec::new();
    let mut untested = contact.joints.unresolved.clone();
    let start_clear = contact
        .frames
        .first()
        .is_some_and(|p| p.unresolved_pairs == 0 && p.penetration_count == 0);
    for joint in &contact.joints.available {
        if start_clear {
            let test = solid_moldflow::assembly_fit::audit_assembly(
                &asm,
                &asm.source_path,
                revision.map_or(1., |r| r.load_kg),
                24,
                None,
                &displacement,
                Some(&programs),
                Some(&joint.name),
                layout,
                Some(&fit),
            );
            if let Ok(report) = test {
                joint_tests.push(report);
                continue;
            }
        }
        untested.push(joint.name.clone());
    }
    let mut proof = solid_domain::fit_evidence::FitEvidence {
        revision: revision.map(|r| r.revision.clone()),
        source_sha256: publication.digest.clone(),
        members: asm
            .parts
            .iter()
            .map(|p| (p.part_id.clone(), p.assigned_process.as_str().to_owned()))
            .collect(),
        not_applicable: single,
        passed: false,
        fit,
        sampling: mc_rep,
        disassembly: contact,
        joint_tests,
        untested,
    };
    let reference = format!("sha256:{}", proof.source_sha256);
    proof.fit.source_path = reference.clone();
    proof.sampling.source_path = reference.clone();
    for result in std::iter::once(&mut proof.disassembly).chain(proof.joint_tests.iter_mut()) {
        result.source_path = reference.clone();
        if let Some(other) = &mut result.manufactured {
            other.source_path = reference.clone();
        }
    }
    proof.passed = proof.verified();
    let fit_file = dir_asm.join("fit_and_motion.json");
    let encoded = serde_json::to_vec_pretty(&proof).map_err(|e| e.to_string())?;
    std::fs::write(&fit_file, &encoded).map_err(|e| e.to_string())?;
    files.push(record_validated_file(
        &out_dir,
        &fit_file,
        "assembly",
        "FIT",
        std::fs::read(&fit_file).map_err(|e| e.to_string())? == encoded,
        "Static pairs, tolerance samples, continuous disassembly and declared joint travel".into(),
    )?);
    let robot = crate::robot_package::issue(
        &out_dir,
        &asm,
        revision.map(|r| r.revision.as_str()),
        &publication.digest,
        &mut files,
    )?;
    let criteria = crate::robot_package::evaluate(
        &out_dir,
        &asm,
        revision.map(|r| &r.settings["criteria"]),
        robot.as_ref(),
        &proof,
        &mut files,
    )?;
    let criteria_ok = criteria.as_ref().is_none_or(|c| c.passed);
    let acceptance = criteria.as_ref().map(|c| {
        serde_json::json!({"profile_sha256":c.profile_sha256,
        "checks":c.checks.len(),"failed":c.failed,"unverified":c.unverified,"passed":c.passed})
    });
    let robot_assets = robot.as_ref().map_or(0, |r| r.assets.len());
    let collision_review = robot
        .as_ref()
        .map_or(&[][..], |r| r.collision_review.as_slice());
    let inertia_review = robot
        .as_ref()
        .map_or(&[][..], |r| r.inertia_review.as_slice());
    let robot_ok = collision_review.is_empty() && inertia_review.is_empty();
    let indexed = release::inventory_matches(&out_dir, &files)?;
    let outputs = solid_domain::release_index::Outputs {
        fdm:fdm_parts.len(),cnc:cnc_parts.len(),sla:sla_parts.len(),
        mold:mold_parts.len(),sls:sls_parts.len(),
        fill:mold.expected_fill,masks:sla.expected_masks,trays:powder.tray_count,
        robot:robot.is_some(),robot_assets,criteria:criteria.is_some(),
    };
    let all_files_valid = !inspect_only && outputs.complete(&files);
    let all_parts_committed = pending_part_count == 0;
    let no_fake_cnc_nc = !files.iter().any(|f| f.relative_path.ends_with(".nc"));
    // A predicted compensation cannot substitute for a measurement on the finished part.
    let edits_pending = revision.is_some_and(|r| {
        r.settings["wall_recipes"]
            .as_object()
            .is_some_and(|m| !m.is_empty())
    });
    let datums_ok = !inspect_only
        && !edits_pending
        && audit["passed"] == true
        && datum_rep.deleted_part_residue_count == 0;
    let closure = missing_specs.is_empty()
        && bom_rows == asm.units.len()
        && bom_rows > 0
        && asm.units.iter().map(|u| u.part_ids.len()).sum::<usize>() == asm.parts.len();
    let measured_yield = proof.measured_yield();
    let processes_complete = criteria_ok
        && robot_ok
        && structural_ok
        && preview_conflicts.is_empty()
        && all_files_valid
        && no_fake_cnc_nc
        && mold.risks.is_empty()
        && mold.missing_gate.is_empty()
        && mold.missing_source_step.is_empty()
        && invalid_solids.is_empty()
        && cnc.review.is_empty()
        && sla.review.is_empty()
        && powder.packed.len() == sls_parts.len()
        && powder.review.is_empty();
    let release_gates = vec![
        serde_json::json!({"id":"G1","name":"bom_closed_sum","passed":closure,"missing_purchase_specs":missing_specs}),
        serde_json::json!({"id":"G2","name":"parts_committed","passed":all_parts_committed,"pending_parts":pending_part_count}),
        serde_json::json!({"id":"G3","name":"datum_locks_verified","passed":datums_ok,"features_measured":audit["measured"],"details":audit["errors"],"wall_changes_pending":edits_pending}),
        serde_json::json!(proof.release_gate()),
        serde_json::json!({
            "id":"G5", "name":"process_outputs_complete", "passed":processes_complete,
            "structural_passed":structural_ok, "structural_risks":study["risks"],
            "structural_errors":study["errors"], "preview_conflicts":preview_conflicts,
            "robot_collision_review":collision_review, "robot_inertia_review":inertia_review,
            "acceptance":acceptance, "powder_review":powder.review, "sla_review":sla.review,
            "cnc_review":cnc.review, "invalid_solids":invalid_solids,
            "mold_review":mold.risks, "mold_missing_source_step":mold.missing_source_step,
            "mold_missing_gate":mold.missing_gate
        }),
        serde_json::json!({"id":"G6","name":"assembly_guide_pdf_valid","passed":guide_ok,
            "sequence":plan, "sequence_sha256":plan.digest()?,"operations":plan.extra_pages(),
            "scope":"Dependency and geometry inspection. Physical installation requires access and retention review."}),
        serde_json::json!({"id":"G7","name":"all_deliverables_validated","passed":all_files_valid}),
        serde_json::json!({"id":"G8","name":"manifest_100pct_indexed","passed":indexed}),
    ];
    let release_gates_passed = solid_domain::release_index::passed_count(&release_gates)?;
    let release_gates_total = solid_domain::release_index::GATES.len();
    let all_validated =
        all_files_valid && all_parts_committed && release_gates_passed == release_gates_total;

    let manifest_path = out_dir.join("manifest.json");
    let manifest_doc = serde_json::json!({
        "schema_version": "3.0",
        "engine_version": "3.0.0",
        "assembly_name": asm.assembly_name,
        "batch_qty": batch,
        "pending_parts": pending_part_count,
        "inspection_only":inspect_only,"geometry":geometry,
        "unpriced_part_ids":asm.rollup.unpriced_part_ids,
        "batch_assembly_yield_pct": measured_yield,
        "revision":revision.map(|r| &r.revision),
        "source_sha256":publication.digest,
        "inputs": revision,
        "part_processes": asm.parts.iter().map(|p|(p.part_id.clone(),p.assigned_process.as_str())).collect::<std::collections::BTreeMap<_,_>>(),
        "units":asm.units,
        "status":if all_validated {"validated"} else {"draft"},
        "release_gates_passed": release_gates_passed,
        "release_gates_total": release_gates_total,
        "release_gates": release_gates,
        "total_files": files.len(),
        "all_validated": all_validated,
        "files": files
    });
    solid_domain::release_index::audit_manifest(&manifest_doc)?;
    std::fs::write(
        &manifest_path,
        serde_json::to_vec_pretty(&manifest_doc).map_err(|e| e.to_string())?,
    )
    .map_err(|e| e.to_string())?;
    let (_, manifest_sha256) = sha256_file(&manifest_path).map_err(|e| e.to_string())?;

    // The per-process tools consume placed mesh files over a potentially
    // long interval. Recheck their identities before publishing any files.
    for part in &asm.parts {
        solid_ingest::indexed_mesh::read_part_mm(part)?;
    }
    publication.finish(ProcessDeliverablesReport {
        assembly_name: asm.assembly_name,
        batch_qty: batch,
        out_dir: out_dir.display().to_string(),
        manifest_path: manifest_path.display().to_string(),
        manifest_sha256,
        solve_time_ms: t0.elapsed().as_millis() as u64,
        bom_csv_path: bom_csv_path.display().to_string(),
        mold_report_md_path: mold.md_path,
        mold_report_html_path: mold.html_path,
        cnc_setup_sheet_path: cnc.setup_sheet_path,
        sla_exposure_spec_path: sla.spec_path,
        fdm_gcode_count,
        mold_asset_count: files.iter().filter(|f| f.category == "mold").count(),
        cnc_nc_count: 0,
        sla_supported_stl_count: sla.supported_stl_count,
        cnc_drawing_pdf_count: cnc.drawing_pdf_count,
        sls_3mf_count: powder.tray_count,
        sla_ctb_count: sla.ctb_count,
        assembly_guide_pdf_path: Some(asm_guide_path.display().to_string()),
        release_gates_passed,
        release_gates_total,
        total_files: files.len(),
        all_validated,
        files,
    })
}
pub(crate) fn record_validated_file(
    root: &Path,
    path: &Path,
    category: &str,
    format: &str,
    validated: bool,
    validation_note: String,
) -> Result<ProcessDeliverableFile, String> {
    let (size_bytes, sha256) = sha256_file(path).map_err(|e| e.to_string())?;
    let rel = path
        .strip_prefix(root)
        .map_err(|_| "Output is outside the staging directory")?
        .to_str()
        .ok_or("Output name is not UTF-8")?
        .replace(std::path::MAIN_SEPARATOR, "/");
    Ok(ProcessDeliverableFile {
        relative_path: rel,
        category: category.to_string(),
        format: format.to_string(),
        size_bytes,
        sha256,
        validated: validated && size_bytes > 0,
        validation_note,
    })
}
