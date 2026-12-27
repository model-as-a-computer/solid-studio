//! Per-process artifacts, component reinspection and an indexed release
//! manifest. Files with incomplete validation may only be issued as drafts.

use crate::fab_beads::{slice_oriented, FabSliceRequest};
use crate::release::{self, Revision};
use crate::iso_drawing_pdf::{
    draw_part, generate_assembly_guide_pdf,
    Iso2dDrawingRequest,
};
use crate::step::write_faceted_brep_step;
use crate::threemf::write_powder_3mf;
use solid_moldflow::powder;
use solid_domain::{
    AssemblyGraph, DecisionState, PartNode, ProcessDeliverableFile, ProcessDeliverablesReport,
    ProcessKind,
};
use solid_ingest::assembly::{load_universal_assembly, quote_part_options};
use solid_ingest::sha256_file;
use solid_moldflow::assembly_fit::yield_from_fit;
use solid_moldflow::bvh_undercut::analyze_ejection_with_channels;
use solid_moldflow::datum_lock::{datum_lock_and_offset, DatumLockRequest};
use solid_moldflow::materials_db::resolve_mold_grade;
use solid_moldflow::packing_cooling::{simulate_packing_and_cooling, PackingCoolingRequest};
use solid_moldflow::sla_slicer::{prepare_sla_job, read_sld1, SlaSliceTilesRequest};
use solid_moldflow::warpage_fea::{simulate_warpage_controlled, WarpageControls, WarpageFeaRequest};
use solid_occt::dfm_mesh::{read_triangles_mm, write_binary_stl};
use solid_occt::{cad_apply_dfm_brep, CadApplyDfmBrepRequest};
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};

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

fn escape_html(s:&str)->String{
    s.replace('&',"&amp;").replace('<',"&lt;").replace('>',"&gt;").replace('"',"&quot;")
}

pub(crate) use solid_domain::delivery_slug as sanitize_slug;

fn is_component_brep(path:&Path)->bool {
    path.extension().and_then(|p|p.to_str()).is_some_and(|e|e.eq_ignore_ascii_case("step")||e.eq_ignore_ascii_case("stp"))
}

/// Load any `.urdf`, `.stp`/`.step`, or `.stl` into an `AssemblyGraph` for universal delivery.
pub fn load_any_assembly_for_v24(
    path: &Path,
    batch_qty: u32,
    cache_dir: &Path,
) -> Result<AssemblyGraph, String> {
    let loaded = load_universal_assembly(path, batch_qty, cache_dir, None)
        .map_err(|e| e.to_string())?;
    Ok(loaded.assembly)
}

/// Tool 54 exports a draft until the caller supplies an approved revision.
#[allow(clippy::disallowed_types, clippy::disallowed_methods)]
pub fn export_process_deliverables(
    req: &ExportProcessDeliverablesRequest<'_>,
) -> Result<ProcessDeliverablesReport, String> {
    export_revision(req, None)
}

pub fn export_revision(req:&ExportProcessDeliverablesRequest<'_>, revision:Option<&Revision>)
    -> Result<ProcessDeliverablesReport,String> {
    let t0 = std::time::Instant::now();
    let profile = revision.map(|r|r.fdm.clone()).unwrap_or_default();
    let publication=crate::publication::Publication::begin(req,revision)?;
    let batch=req.batch_qty;
    let out_dir=publication.stage.clone();
    let mut asm = if let Some(p) = req.assembly_path {
        // Place temporary assembly cache outside `out_dir` so ZERO unindexed files ever appear in `out_dir`!
        let cache = std::env::temp_dir().join("solid_deliv_cache").join(&publication.digest);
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
    let mut nominal=asm.clone();
    release::bind_assignments(&mut asm, req.unit_overrides, revision)?;
    for (design,issued) in nominal.parts.iter_mut().zip(&asm.parts){
        design.assigned_process=issued.assigned_process;
    }
    let mut sources=crate::datum_audit::Sources::new();
    let mut preview_conflicts=Vec::new();
    let previews=revision.and_then(|rev|rev.settings.get("fdm_previews"))
        .map(|v|v.as_object().ok_or("Invalid FDM preview evidence")).transpose()?;
    if previews.is_some_and(|v|v.keys().any(|id|!asm.parts.iter().any(|p|p.part_id==*id && p.assigned_process==ProcessKind::Fdm))) {
        return Err("Unexpected FDM preview member".into());
    }
    let resin_previews=revision.and_then(|rev|rev.settings.get("sla_previews"))
        .map(|v|v.as_object().ok_or("Invalid SLA preview evidence")).transpose()?;
    if resin_previews.is_some_and(|v|v.keys().any(|id|!asm.parts.iter().any(|p|p.part_id==*id && p.assigned_process==ProcessKind::Sla))) {
        return Err("Unexpected SLA preview member".into());
    }
    let rates=revision.map_or(&serde_json::Value::Null,|r|&r.settings["quotes"]);
    release::apply_quotes(&mut asm,rates)?;
    let mut filenames = HashSet::new();
    for part in &asm.parts {
        if !filenames.insert(sanitize_slug(&part.part_id)) {
            return Err(format!("Conflicting artifact basename for {}",part.part_id));
        }
        if part.assigned_process != ProcessKind::StandardHardware && !Path::new(&part.meshbin_path).is_file() {
            return Err(format!("Missing component geometry for {}", part.part_id));
        }
    }
    let invalid_solids=asm.parts.iter().filter(|p|p.assigned_process!=ProcessKind::StandardHardware &&
        (!p.metrics.is_watertight || p.metrics.volume_cm3<=0.))
        .map(|p|p.part_id.clone()).collect::<Vec<_>>();
    // Visual references may include an open screen, a partial scan, or
    // intersecting shells. Preserve the assembly evidence and avoid any
    // machine job or purchasing instruction for such a revision.
    let inspect_only = !invalid_solids.is_empty();
    if inspect_only {
        for unit in &mut asm.units {
            unit.deliverable_ready=false;
            unit.deliverable_label="仅供检查 · 未生成生产文件".into();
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
    let pending_part_count = asm.parts.iter()
        .filter(|p| revision.is_none() || p.decision_state != DecisionState::Committed).count();

    let dir_bom = out_dir.join("01_bom");
    let dir_fdm = out_dir.join("02_fdm");
    let dir_mold = out_dir.join("03_mold");
    let dir_cnc = out_dir.join("04_cnc");
    let dir_sla = out_dir.join("05_sla");
    let dir_sls = out_dir.join("06_sls_mjf");
    let dir_asm = out_dir.join("07_assembly");
    std::fs::create_dir_all(&dir_bom).map_err(|e| e.to_string())?;
    std::fs::create_dir_all(&dir_asm).map_err(|e| e.to_string())?;

    let mat = resolve_mold_grade(if asm.parts.iter().any(|p|p.assigned_process==ProcessKind::Mold){req.material_id}else{None})?;
    let mut files: Vec<ProcessDeliverableFile> = Vec::new();
    let (programs,mut study)=crate::structural::release_study(&asm,revision)?;
    // Solver requests use absolute paths on this machine. The recipient
    // identifies the same member by the digest of the actual solver input.
    for p in &asm.parts{
        if let Some(path)=study["members"][&p.part_id]["result"].get("mesh_path").and_then(|v|v.as_str()){
            let digest=sha256_file(Path::new(path)).map_err(|e|e.to_string())?.1;
            study["members"][&p.part_id]["result"]["mesh_path"]=format!("sha256:{digest}").into();
        }
    }
    let study_path=dir_asm.join("member_static_load.json");
    let encoded=serde_json::to_vec_pretty(&study).map_err(|e|e.to_string())?;
    std::fs::write(&study_path,&encoded).map_err(|e|e.to_string())?;
    let structural_ok=study["passed"]==true && study["complete"]==true;
    files.push(record_validated_file(&out_dir,&study_path,"assembly","STRUCTURAL",
        std::fs::read(&study_path).map_err(|e|e.to_string())?==encoded,
        format!("Independent member static load, passed {structural_ok}"))?);

    // =========================================================================
    // 1. 01_bom/procurement_bom.csv (UTF-8 BOM Excel-ready multi-batch BOM)
    // =========================================================================
    let bom_csv_path = dir_bom.join(if inspect_only {"inspection_only.csv"} else {"procurement_bom.csv"});
    let specs=revision.map(|r| solid_domain::procurement::read(&r.settings))
        .transpose()?.unwrap_or_default();
    let mut missing_specs=asm.parts.iter().filter(|p|p.is_purchased() && !specs.contains_key(&p.part_id))
        .map(|p|p.part_id.clone()).collect::<Vec<_>>();
    missing_specs.sort();
    let bom_rows = write_procurement_bom_csv(&asm, &specs, &mat.grade_code, &profile.filament, revision, rates, inspect_only, &bom_csv_path)?;
    files.push(record_validated_file(
        &out_dir,
        &bom_csv_path,
        "bom",
        "CSV",
        bom_rows >= 1,
        format!("UTF-8 BOM CSV with {} unit rows (N=50/200/1000/5000)", bom_rows),
    )?);

    let part_mesh_path = |p: &PartNode| PathBuf::from(&p.meshbin_path);

    // P0-05: Derive deliverables STRICTLY from the active BOM's actual `assigned_process`!
    // NEVER emit unrelated process folders (e.g., all-Mold BOM emits ONLY 01_bom + 03_mold + 07_assembly!).
    let fdm_parts: Vec<&PartNode> = asm
        .parts
        .iter()
        .filter(|p| p.assigned_process == ProcessKind::Fdm)
        .collect();
    let mold_parts: Vec<&PartNode> = asm
        .parts
        .iter()
        .filter(|p| p.assigned_process == ProcessKind::Mold)
        .collect();
    let cnc_parts: Vec<&PartNode> = asm
        .parts
        .iter()
        .filter(|p| p.assigned_process == ProcessKind::Cnc)
        .collect();
    let sla_parts: Vec<&PartNode> = asm
        .parts
        .iter()
        .filter(|p| p.assigned_process == ProcessKind::Sla)
        .collect();
    let sls_parts: Vec<&PartNode> = asm
        .parts
        .iter()
        .filter(|p| p.assigned_process == ProcessKind::SlsMjf)
        .collect();

    // =========================================================================
    // 2. 02_fdm/*.gcode + *.sbd + *.beads + *.gcode.3mf (ALL indexed!)
    // =========================================================================
    let mut fdm_gcode_count = 0usize;
    if !inspect_only && !fdm_parts.is_empty() {
        std::fs::create_dir_all(&dir_fdm).map_err(|e| e.to_string())?;
        for p in &fdm_parts {
            let mp = part_mesh_path(p);
            if !mp.is_file() {
                return Err(format!("Component mesh disappeared during export for {}", p.part_id));
            }
            let slug = sanitize_slug(&p.part_id);
            let angle=programs.get(&p.part_id).map_or(0,|s|s.boundary.fdm_orientation_deg);
            let rep = slice_oriented(&FabSliceRequest {
                part_id: &slug,
                input_mesh_path: &mp,
                out_dir: &dir_fdm,
                layer_height_mm: profile.layer_height_mm,
                nozzle_mm: profile.nozzle_mm,
                infill_pct: profile.infill_pct,
                infill_pattern: &profile.infill_pattern,
                wall_loops: profile.wall_loops,
                support_enabled: profile.support_enabled,
            }, &profile.filament,angle)?;
            if p.decision_state==DecisionState::Committed && previews.is_some_and(|m|m.contains_key(&p.part_id)){
                let usage=solid_geometry::printing::Usage::Fdm{minutes:rep.print_time_min,
                    material_cny:rep.material_cost_cny,filament_g:rep.filament_g};
                release::check_print_quote(rates,p,usage)?;
            }
            let sbd_path = dir_fdm.join(format!("{}.sbd", slug));
            std::fs::copy(&rep.beads_path, &sbd_path)
                .map_err(|e| format!("Failed copying SBD1 to {}: {}", sbd_path.display(), e))?;
            let checks=release::verify_fdm(p,&slug,&profile,&rep,angle).and_then(|note|{
                if let Some(e)=previews.and_then(|v|v.get(&p.part_id)) {
                    if e["sha256"]!=rep.beads_sha256 || e["layers"]!=rep.layer_count || e["moves"]!=rep.total_moves {
                        preview_conflicts.push(p.part_id.clone());
                        return Err(format!("{} · preview and exported toolpaths differ",p.part_id));
                    }
                }else if previews.is_some() && p.decision_state==DecisionState::Committed{
                    preview_conflicts.push(p.part_id.clone());
                    return Err(format!("{} · no confirmed toolpath",p.part_id));
                }
                Ok(note)
            });
            let sbd_ok=checks.is_ok() && solid_ingest::sha256_file(&sbd_path)
                .is_ok_and(|(n,h)|n==rep.beads_size_bytes && h==rep.beads_sha256);
            let gcode_p=PathBuf::from(&rep.gcode_path);
            if sbd_ok{sources.insert(p.part_id.clone(),crate::datum_audit::Source::Beads(sbd_path.clone(),angle));}
            let gcode_ok=checks.is_ok();
            let beads_p = PathBuf::from(&rep.beads_path);
            let g3mf_p = PathBuf::from(&rep.gcode_3mf_path);

            files.push(record_validated_file(
                &out_dir,
                &gcode_p,
                "fdm",
                "GCODE",
                gcode_ok,
                format!(
                    "{} layers, {} moves, {:.1}g, {:.1} min (Makepad Fab)",
                    rep.layer_count, rep.total_moves, rep.filament_g, rep.print_time_min
                ),
            )?);
            files.push(record_validated_file(
                &out_dir,
                &sbd_path,
                "fdm",
                "SBD1",
                sbd_ok,
                format!("SBD1 binary 3D extruded beads ({} segments)", rep.total_moves),
            )?);
            if beads_p.is_file() {
                files.push(record_validated_file(
                    &out_dir,
                    &beads_p,
                    "fdm",
                    "BEADS",
                    sbd_ok,
                    "Primary Makepad Fab SBD1 beads stream".to_string(),
                )?);
            }
            if g3mf_p.is_file() {
                files.push(record_validated_file(
                    &out_dir,
                    &g3mf_p,
                    "fdm",
                    "GCODE_3MF",
                    checks.is_ok(),
                    checks.unwrap_or_else(|e|format!("Unverified plate: {e}")),
                )?);
            }
            fdm_gcode_count += 1;
        }
    }

    // =========================================================================
    // 3. 03_mold/ — Real Mold DFM + STEP/STL for EVERY assigned Mold part (ALL indexed!)
    // =========================================================================
    let mut mold_risks=Vec::new();
    let mut missing_gate=Vec::new();
    let mut missing_source_step=Vec::new();
    let fill_jobs=revision.and_then(|r|r.settings.get("fill_jobs")).map(|j|
        j.as_object().ok_or("Invalid filling plan map")).transpose()?;
    if fill_jobs.is_some_and(|jobs|jobs.keys().any(|id| !mold_parts.iter().any(|p|p.part_id==*id))){
        return Err("Filling plan without a matching injection member".into());
    }
    let expected_fill=fill_jobs.map_or(0,|jobs|jobs.len());
    let mut mold_md_path_str = String::new();
    let mut mold_html_path_str = String::new();
    if !inspect_only && !mold_parts.is_empty() {
        std::fs::create_dir_all(&dir_mold).map_err(|e| e.to_string())?;
        let (layout,pin_diameter)=if let Some(r)=revision {
            let layout=match r.settings["cooling"].as_str(){
                Some("Conformal")=>"conformal",Some("StraightDrilled")=>"straight",
                _=>return Err("Missing selected cooling layout".into())
            };
            if r.settings["resin"]!=mat.material_id {return Err("Resin does not match the submitted revision".into());}
            let dia=r.settings["ejector"].as_f64().ok_or("Missing revision pin diameter")?;
            (layout,dia)
        }else{("conformal",4.)};
        for (part_index,&mp_part) in mold_parts.iter().enumerate(){
        let slug=sanitize_slug(&mp_part.part_id);
        let dir_mold=if part_index==0{dir_mold.clone()}else{dir_mold.join(&slug)};
        std::fs::create_dir_all(&dir_mold).map_err(|e|e.to_string())?;
        let p_mesh=part_mesh_path(mp_part);
        let mold=programs.get(&mp_part.part_id).map(|s|s.mold.clone()).unwrap_or_default();
        let mut cycle_from_fill=None;
        let mut flow_rate=None;
        let mut estimates=Vec::new();
        let mut fronts=None;
        if let Some(job)=fill_jobs.and_then(|jobs|jobs.get(&mp_part.part_id)){
            use solid_moldflow::surface_fill::{Plan,Surface,METHOD};
            let plan:Plan=serde_json::from_value(job.clone()).map_err(|e|e.to_string())?;
            let surface=Surface::from_path(&p_mesh)?;
            if plan.mesh_sha256!=surface.mesh_sha256 || plan.material_id!=mat.material_id || plan.feed()!=mold.feed ||
                !revision.is_some_and(|r|r.settings["cavities"]==plan.cavities){
                return Err(format!("{} · 改模、模穴或材料已变更，请重新选择浇口",mp_part.part_id));
            }
            let results=surface.compare_studies(&mat.material_id,plan.cavities,&plan.layout,mold.tool,layout=="conformal")?;
            estimates=results.iter().map(|result|result.metrics.clone()).collect();
            let metrics=&results[plan.layout.selected].metrics;
            fronts=Some(results[plan.layout.selected].fronts.clone());
            let (price,tool)=release::quoted_price(rates,&mp_part.part_id,ProcessKind::Mold,batch)
                .ok_or("Missing fill quote")?;
            cycle_from_fill=Some(metrics.cycle_s);
            flow_rate=Some(metrics.quote());
            if plan.rate(mold.tool,layout=="conformal")!=flow_rate ||
                metrics.quote().iter().zip(plan.quote).any(|(a,b)|(*a-b).abs()>0.000001) ||
                rates[&mp_part.part_id][ProcessKind::Mold.as_str()][0].as_f64()
                    .is_none_or(|base|(base-metrics.piece_cny).abs()>1e-6) ||
                price!=solid_geometry::machining::quote(true,metrics.piece_cny,tool,batch as f64).0{
                return Err(format!("{} · 浇口估算与报价不同",mp_part.part_id));
            }
            let path=dir_mold.join(format!("{slug}_fill.json"));
            let evidence=serde_json::json!({"method":METHOD,"verified_volume_solve":false,
                "mold_inputs":mold,"cooling_layout":layout,"cycle_model":"rust_fvm_3d_tool_paths",
                "part_id":mp_part.part_id,"mesh_sha256":surface.mesh_sha256,"layout":plan.layout,
                "batch_qty":batch,"amortized_unit_cny":price,"tooling_cny":tool,
                "thickness_mm":surface.thickness_mm,"vertices_mm":surface.nodes,"triangles":surface.triangles,
                "fields":["arrival_s","front_temperature_c","cavity_pressure_mpa"],"solutions":results});
            let bytes=serde_json::to_vec(&evidence).map_err(|e|e.to_string())?;
            std::fs::write(&path,&bytes).map_err(|e|e.to_string())?;
            let check=std::fs::read(&path).map_err(|e|e.to_string())?;
            let parsed:serde_json::Value=serde_json::from_slice(&check).map_err(|e|e.to_string())?;
            let valid=bytes==check && parsed["solutions"].as_array().is_some_and(|a|a.len()==4 && a.iter().all(|r|
                r["scalars"].as_array().is_some_and(|values|values.len()==surface.nodes.len())));
            files.push(record_validated_file(&out_dir,&path,"mold","FILL",valid,
                format!("{} · G{} · Four surface filling estimates. Volume solve not verified.",mp_part.part_id,plan.layout.selected))?);
        }
        if let Some(r)=revision{
            release::check_mold_quote(r,mp_part,&mat,&mold,layout=="conformal",flow_rate)?;
        }
        let mut pc_rep = simulate_packing_and_cooling(&PackingCoolingRequest {
            mold_inputs:mold.clone(),
            mesh_path: &p_mesh,
            part_id: &mp_part.part_id,
            material_id: Some(&mat.material_id),
            packing_pressure_mpa: Some(65.0),
            coolant_inlet_c: Some(22.0),
            coolant_flow_lpm: Some(6.0),
            batch_qty: batch,
            write_openfoam_case: false,
            run_openfoam: false,
            out_dir: None,
        })?;
        pc_rep.select_layout(layout)?;
        let controls=WarpageControls{mold_inputs:mold.clone(),..Default::default()};
        let solve=|channel:&str|simulate_warpage_controlled(&WarpageFeaRequest {
            mesh_path: &p_mesh,
            part_id: &mp_part.part_id,
            material_id: Some(&mat.material_id),
            cooling_layout:channel,
            tolerance_mm: Some(0.50),
            export_calculix_inp: false,
            out_dir: None,
        },&controls);
        let warp_conf=solve("conformal")?;
        let warp_str=solve("straight")?;
        let uc_rep = analyze_ejection_with_channels(
            &p_mesh,
            &mp_part.part_id,
            "z",
            Some(&mat.material_id),
            Some(pin_diameter),layout,
        )?;
        let active=if layout=="straight"{&warp_str}else{&warp_conf};
        let cycle=if layout=="straight"{&pc_rep.straight}else{&pc_rep.conformal};
        if cycle_from_fill.is_some_and(|t|(t-cycle.total_cycle_s).abs()>1e-7)
            || cycle.thermal.as_ref().is_none_or(|t|t.start.mold_inputs!=mold)
            || !pc_rep.complete() || !uc_rep.complete() || !warp_conf.complete() || !warp_str.complete() ||
            serde_json::to_value(&cycle.thermal).ok()!=serde_json::to_value(&active.thermal).ok() ||
            (std::env::var_os("SOLID_CCX").is_some() && active.calculix_comparison.is_none()){
            return Err(format!("{} · Thermal and structural evidence do not match the selected study",mp_part.part_id))
        }
        let gate_clear=mold.feed.as_ref().is_none_or(|feed|
            estimates.get(feed.candidate).is_some_and(|m|m.warning.is_empty()));
        let passed=gate_clear && pc_rep.sink_mark_pass && active.pass && active.pcg_residual<=1e-5 &&
            cycle.center_temperature_c<=cycle.ejection_temperature_c &&
            uc_rep.ejection_pass && !uc_rep.ejector_pins.is_empty() && uc_rep.ejector_pins.iter()
                .all(|pin|(pin.dia_mm as f64-pin_diameter).abs()<0.001);
        let body=Path::new(&mp_part.source_mesh_path);
        let original_step=is_component_brep(body);
        if original_step && !release::valid_component_step(body,mp_part) {
            return Err(format!("Invalid source for {}. Reload the component.",mp_part.part_id));
        }
        let source_check=if original_step{solid_geometry::draw::inspect(body).ok()}else{None};
        let checked_source=original_step && release::agree_with_kernel(body,source_check.as_ref());
        let eligible=passed && checked_source && mold.feed.is_some();
        if !passed{mold_risks.push(mp_part.part_id.clone());}
        if !original_step{missing_source_step.push(mp_part.part_id.clone());}
        if mold.feed.is_none(){missing_gate.push(mp_part.part_id.clone());}
        let evidence=dir_mold.join(format!("{slug}_thermal.json"));
        let design_sha=sha256_file(&p_mesh).map_err(|e|e.to_string())?.1;
        let source_sha=if original_step{Some(sha256_file(body).map_err(|e|e.to_string())?.1)}else{None};
        let mut checks=serde_json::json!({"part_id":mp_part.part_id,"material_id":mat.material_id,
            "design_mesh_sha256":design_sha,"source_step_sha256":source_sha,
            "source_kernel":source_check,
            "geometry_basis":if original_step{"source_step"}else{"faceted_reconstruction"},
            "gate_selected":mold.feed.is_some(),"mold_requirements_met":eligible,
            "planning_shots_per_tool":mold.tool.shots(),"tool_sets":batch.div_ceil(mold.tool.capacity(mold.cavities)),
            "cooling_layout":layout,"pin_diameter_mm":pin_diameter,"passed":passed,
            "cost_basis":if flow_rate.is_some(){"selected_gate_and_cycle"}else{"preliminary_no_gate"},
            "mold_inputs":mold,
            "packing":pc_rep,"warpage":active,"ejection":uc_rep});
        for key in ["packing","warpage","ejection"]{
            checks[key]["mesh_path"]=format!("sha256:{design_sha}").into();
        }
            let dfm_input=if original_step{body}else{p_mesh.as_path()};
            let dfm_res = cad_apply_dfm_brep(&CadApplyDfmBrepRequest {
                input_path: dfm_input,
                process: "mold",
                // The approved finished part already contains its chosen changes.
                draft_deg: 0.,
                fillet_mm: 0.,
                shell_wall_mm: 0.0,
                shrinkage_pct: mat.shrink_flow_pct,
                cnc_corner_r_mm: 0.0,
                out_dir: Some(&dir_mold),
            })
            .map_err(|e| e.to_string())?;

            let mold_step=dfm_res.output_step_path.as_ref().map(PathBuf::from)
                .unwrap_or_else(||dir_mold.join(format!("{}_mold_dfm.step", slug)));
            sources.insert(mp_part.part_id.clone(),crate::datum_audit::Source::Cavity(mold_step.clone(),PathBuf::from(&dfm_res.output_stl_path),1.+mat.shrink_flow_pct/100.));
            if dfm_res.output_step_path.is_none() {
                let dfm_tris=read_triangles_mm(Path::new(&dfm_res.output_stl_path)).map_err(|e|e.to_string())?;
                write_faceted_brep_step(&mold_step,&mp_part.part_id,
                    "Mold cavity faceted reconstruction for review",&[(mp_part.part_id.clone(),dfm_tris)])?;
            }
            let readback=solid_geometry::draw::inspect(&mold_step).ok();
            let checked_cavity=dfm_res.valid_solid && release::agree_with_kernel(&mold_step,readback.as_ref());
            checks["cavity_kernel"]=serde_json::json!(readback);
            checks["mold_requirements_met"]=(eligible && checked_cavity).into();
            files.push(record_validated_file(&out_dir,&mold_step,"mold","STEP",
                checked_cavity && (!original_step || checked_source),
                format!("{} ({})", if original_step {"OCCT B-Rep DFM STEP"}
                    else {"Review only, faceted mold cavity STEP"},mp_part.part_id))?);
        std::fs::write(&evidence,serde_json::to_vec_pretty(&checks).map_err(|e|e.to_string())?).map_err(|e|e.to_string())?;
        let check:serde_json::Value=serde_json::from_slice(&std::fs::read(&evidence).map_err(|e|e.to_string())?)
            .map_err(|e|e.to_string())?;
        files.push(record_validated_file(&out_dir,&evidence,"mold","THERMAL",
            serde_json::to_vec_pretty(&checks).is_ok_and(|expected|std::fs::read(&evidence).is_ok_and(|b|b==expected)) &&
            check["part_id"]==mp_part.part_id && check["passed"]==passed &&
            check["warpage"]["cooling_layout"]==layout && check["ejection"]["material_id"]==mat.material_id,
            format!("{} · {} · Ø{pin_diameter} · {}",mp_part.part_id,layout,if passed{"pass"}else{"review"}))?);
            for (path_s, fmt, note) in [
                (&dfm_res.output_stl_path, "STL", "DFM-modified mold STL"),
                (&dfm_res.output_meshbin_path, "MESHBIN", "DFM-modified SM3D meshbin"),
                (&dfm_res.spec_json_path, "JSON", "DFM transformation spec JSON"),
            ] {
                let pp = PathBuf::from(path_s);
                if pp.is_file() {
                    files.push(record_validated_file(
                        &out_dir,
                        &pp,
                        "mold",
                        fmt,
                        dfm_res.valid_solid || fmt == "JSON",
                        format!("{} ({})", note, mp_part.part_id),
                    )?);
                }
            }
            let dfm_res=&dfm_res;
            let digest=checks["design_mesh_sha256"].as_str().ok_or("Missing design mesh digest")?;
            let study=crate::iso_drawing_pdf::mold_report::Study{
                revision:revision.map_or("draft",|r|r.revision.as_str()),mesh_digest:digest,
                material:&mat,mold:&mold,packing:&pc_rep,conformal:&warp_conf,straight:&warp_str,eject:&uc_rep,
                prices:release::quoted_price(rates,&mp_part.part_id,ProcessKind::Mold,batch),
                estimates:&estimates,fronts:fronts.as_ref(),passed,original_step,
            };
            let pdf=dir_mold.join(format!("{slug}_mold_review.pdf"));
            let pdf_ok=study.write(&p_mesh,&pdf)?;
            files.push(record_validated_file(&out_dir,&pdf,"mold","PDF",pdf_ok,
                format!("{} · A4 process review with cooling, warpage and ejection",mp_part.part_id))?);
            let feed=mold.feed.as_ref().map_or_else(||"未指定浇口，按等效浇口与均匀初温进行初估".into(),
                |f|format!("G{} · {} 个浇口 · 表面充模估算，未校核三维充模",f.candidate,f.gates.len()));
            let lineage=if original_step{"已核对源 STEP"}else{"网格重建，仅限评审，需关联源 STEP"};
            let verdict=format!("{lineage} · {} · {} · Ø{pin_diameter} mm · 缩痕 {:.3} mm · 翘曲 {:.3} mm · 顶白 {} 处 · 顶穿 {} 处 · {}",
                mat.material_id,if layout=="straight"{"直钻"}else{"随形"},pc_rep.max_sink_mark_mm,active.max_warpage_mm,
                uc_rep.whitening_risk_count,uc_rep.punching_risk_count,if passed {"估算符合限值"} else {"需复核"});
            let balance=cycle.thermal.as_ref().ok_or("Missing heat balance")?;
            let structural=active.calculix_comparison.as_ref().map_or_else(||"C3D8I · 未运行位移数值对照".to_owned(),
                |c|format!("C3D8I 与 CalculiX {} 同网格同载荷对照 {} 个节点，最大位移差 {:.3e} mm，实物翘曲仍需测量",c.version,c.nodes_checked,c.max_vector_error_mm));
            let details=format!("充模 {:.2} s · 保压 {:.2} s · 保压后冷却 {:.2} s · 开合模和顶出 {:.2} s，共 {:.2} s。热模型 {} 个单元，热平衡相对误差 {:.2e}。{}。顶针座 {}/{}，{}，{}。{feed}。单周期估算采用{}（{} 穴）的局部导热路径与串联水路。未验证三域流固耦合、模具寿命或工厂量产能力。",
                pc_rep.fill_time_s,pc_rep.gate_freeze_time_s,cycle.after_pack_s,pc_rep.open_close_s,cycle.total_cycle_s,
                balance.active_cells,balance.relative_energy_error,structural,uc_rep.ejector_pins.len(),uc_rep.requested_pin_count,
                if uc_rep.reactions_balanced{"反力平衡"}else{"反力未平衡"},if uc_rep.direct_pull_clear{"未检测到直出倒扣"}else{"存在倒扣，直出未通过"},study.tool_name(),mold.cavities);
            let mold_md_path = dir_mold.join("mold_dfm_report.md");
            let mold_html_path = dir_mold.join("mold_dfm_report.html");
            let mut md_body = render_mold_dfm_markdown(
                &asm, mp_part, &mat, &pc_rep, &warp_conf, &warp_str, &uc_rep, dfm_res,
            );
            let html_body = render_mold_dfm_html(
                &asm, mp_part, &mat, &pc_rep, &warp_conf, &warp_str, &uc_rep, dfm_res,rates,
            );
            md_body.insert_str(0,&format!("**{verdict}**\n\n{details}\n\n{}\n\n{}\n\n",pc_rep.provenance,active.provenance));
            let html_body=html_body.replacen("<body>",&format!("<body><p><b>{}</b></p><p>{}</p><p>{}</p><p>{}</p>",escape_html(&verdict),
                escape_html(&details),escape_html(&pc_rep.provenance),escape_html(&active.provenance)),1);
            std::fs::write(&mold_md_path, &md_body).map_err(|e| e.to_string())?;
            std::fs::write(&mold_html_path, &html_body).map_err(|e| e.to_string())?;
            if part_index==0{
                mold_md_path_str = mold_md_path.display().to_string();
                mold_html_path_str = mold_html_path.display().to_string();
            }

            files.push(record_validated_file(
                &out_dir,
                &mold_md_path,
                "mold",
                "MARKDOWN",
                md_body.contains("## ") && md_body.len() > 200,
                "Chinese factory Mold DFM + Cooling/Warpage/Ejector spec".to_string(),
            )?);
            files.push(record_validated_file(
                &out_dir,
                &mold_html_path,
                "mold",
                "HTML",
                html_body.contains("<!DOCTYPE html>") && html_body.contains("<svg"),
                "Printable standalone HTML with 3 embedded inline SVG charts".to_string(),
            )?);
        }
    }

    // =========================================================================
    // 4. 04_cnc/ — ADR-24 Factory-Ready CNC Pack: ZERO fake .nc!
    //    Emit lossless real .step + auto-generated ISO 128 2D Tolerance Drawing PDF + setup card!
    // =========================================================================
    let cnc_nc_count = 0usize;
    let mut cnc_review=Vec::new();
    let mut cnc_drawing_pdf_count = 0usize;
    let mut cnc_setup_sheet_path_str = String::new();
    if !inspect_only && !cnc_parts.is_empty() {
        std::fs::create_dir_all(&dir_cnc).map_err(|e| e.to_string())?;
        let mut setup_sheet_sections: Vec<String> = Vec::new();
        for p in &cnc_parts {
            let mp = part_mesh_path(p);
            if !mp.is_file() {
                return Err(format!("Component mesh disappeared during export for {}", p.part_id));
            }
            use solid_geometry::dfm::{self,Measurement,Recipe,Method};
            let slug = sanitize_slug(&p.part_id);
            let tris = read_triangles_mm(&mp)?;
            let design=tris.iter().map(|t|t.map(|p|p.map(|x|x as f32))).collect::<Vec<_>>();
            let approved=revision.and_then(|r|r.settings["geometry_changes"].get(&p.part_id))
                .and_then(|c|c.get("adaptation")).filter(|v|v["process"]=="cnc");
            let proof:Measurement=if let Some(v)=approved{
                let proof=serde_json::from_value(v.clone()).map_err(|e|e.to_string())?;
                dfm::verify(&design,&proof)?;
                proof
            }else{dfm::manufacture(&design,Recipe::cnc(Method::FiveAxis))?.1};
            let (method,corner)=match proof.recipe.method {
                Method::FiveAxis=>("C-A 五轴","保留原角"),
                Method::ThreeAxisR3=>("C-B 三轴","内角 R3.0 mm"),
                Method::ThreeAxisPreserve=>("C-C 三轴","保留原角"),
                Method::Mold=>return Err("Cannot apply mold operation as CNC method".into()),
            };
            let step_path = dir_cnc.join(format!("{}.step", slug));
            let body=Path::new(&p.source_mesh_path);
            if is_component_brep(body) {
                std::fs::copy(body,&step_path).map_err(|e|e.to_string())?;
            } else {
                write_faceted_brep_step(&step_path, &p.part_id,"ADR-24 CNC faceted STEP",
                    &[(p.part_id.clone(), tris)])?;
            }
            // DRAW checks the delivered bytes as a separately loaded solid,
            // including exact curve/surface consistency and intersections.
            let projection=solid_geometry::draw::project(&step_path).map_err(|error|{
                eprintln!("{} · {error}",p.part_id);
                error
            }).ok();
            let kernel=projection.as_ref().map(|p|p.inspection.clone())
                .or_else(||solid_geometry::draw::inspect(&step_path).ok());
            let valid=release::valid_component_step(&step_path,p)
                && release::agree_with_kernel(&step_path,kernel.as_ref());
            if valid{sources.insert(p.part_id.clone(),crate::datum_audit::Source::Step(step_path.clone()));}
            let undersize=proof.cnc_features.as_ref().ok_or("Missing tool clearance evidence")?.undersize(3.);
            let rate=solid_geometry::machining::estimate(proof.recipe.method,p.metrics.bbox_size_mm,p.metrics.volume_cm3,
                p.metrics.surface_area_cm2,undersize,1.);
            let clearance=solid_geometry::mill_access::survey(&design,proof.recipe.method,6.)?;
            if clearance.mesh_sha256!=proof.finished_sha256 {return Err("Mismatched machining surface".into());}
            let feasible=valid && projection.is_some() && proof.accessible() && undersize==0 && clearance.passed() &&
                (proof.recipe.method!=Method::ThreeAxisR3 || (!proof.radii.is_empty() && proof.radii.iter()
                    .all(|r|r.internal && (r.radius_mm-3.).abs()<0.01)));
            if !feasible {cnc_review.push(p.part_id.clone());}
            let detail=dir_cnc.join(format!("{slug}_features.json"));
            let doc=serde_json::json!({"part_id":p.part_id,"method":method,"corner_policy":corner,
                "step_sha256":sha256_file(&step_path).map_err(|e|e.to_string())?.1,
                "kernel_check":kernel,"projection":projection.as_ref().map(|p|p.proof()),
                "step_basis":if is_component_brep(body){"source_step"}else{"faceted_from_approved_mesh"},
                "step_matches_part":valid,"geometry_screen_passed":feasible,
                "tool_diameter_mm":6.0,"features_below_tool_radius":undersize,
                "stock_mm":rate.stock_mm,"removed_percent":rate.removed_percent,
                "estimated_unit_cny":rate.single_piece_cny*solid_geometry::machining::quantity_factor(batch as f64),
                "fixture_and_toolholder_collision_verified":false,"clearance":clearance,
                "scope":"Sampled ball-end and cylindrical holder approaches against finished geometry. No stock, inter-site moves, machine travel or fixtures checked.",
                "measurements":proof});
            std::fs::write(&detail,serde_json::to_vec_pretty(&doc).map_err(|e|e.to_string())?).map_err(|e|e.to_string())?;
            let result:serde_json::Value=serde_json::from_slice(&std::fs::read(&detail).map_err(|e|e.to_string())?).map_err(|e|e.to_string())?;
            files.push(record_validated_file(&out_dir,&detail,"cnc","FEATURES",
                result["geometry_screen_passed"]==feasible && result["measurements"]["setups"]==proof.setups
                && serde_json::from_value::<solid_geometry::mill_access::Survey>(result["clearance"].clone()).ok().as_ref()==Some(&clearance),
                format!("{method} · {corner} · {} faces · {} blocked",proof.checked_faces,proof.inaccessible_faces.len()))?);
            files.push(record_validated_file(
                &out_dir,
                &step_path,
                "cnc",
                "STEP",
                valid,
                format!(
                    "CNC component STEP, independent validity and dimensions required ({:.1}% removal, {} setups)",
                    rate.removed_percent, proof.setups
                ),
            )?);

            let pdf_path = dir_cnc.join(format!("{}_iso_drawing.pdf", slug));
            let pdf_rep = draw_part(&Iso2dDrawingRequest {
                input_path: &mp,
                part_id: Some(&p.part_id),
                out_pdf_path: &pdf_path,
                material_label: Some("AL 6061-T6"),
                finish_spec: None,
                batch_qty: batch,
                process_hint: Some(ProcessKind::Cnc),
            },projection.as_ref())?;
            files.push(record_validated_file(
                &out_dir,
                &pdf_path,
                "cnc",
                "PDF",
                pdf_rep.valid_pdf_header && pdf_rep.vector_segment_count>0,
                format!(
                    "ISO 128 2D Tolerance Engineering Drawing PDF ({} views, {} callouts, {} vector segs)",
                    pdf_rep.views_rendered.len(),
                    pdf_rep.callout_count,
                    pdf_rep.vector_segment_count
                ),
            )?);
            cnc_drawing_pdf_count += 1;

            setup_sheet_sections.push(format!(
                "## {} · {method}\n\n- {slug}.step · {slug}_iso_drawing.pdf\n- {corner} · {} 次装夹 · 已复测 {} 处圆角\n- 6061-T6 · 毛坯 {:.2} × {:.2} × {:.2} mm · 预计去料 {:.1}%\n- {} 个检查面，{} 面刀轴不可达，{} 处需小刀或清根。{}\n- Ø6 球头刀 · 伸出 25 mm · Ø20 圆柱刀柄 · {}。\n- 仅复核成品曲面采样点进退刀。夹具、余料、连刀、机床行程、表面处理与配合公差仍需工厂复核。\n\n{}",
                p.part_id,proof.setups,proof.radii.len(),rate.stock_mm[0],
                rate.stock_mm[1],rate.stock_mm[2],rate.removed_percent,
                proof.checked_faces,proof.inaccessible_faces.len(),undersize,
                if feasible {"几何检查通过"}else{"禁止按此方案直接加工"},clearance.description(),clearance.feature_table()));
        }
        let cnc_setup_sheet_path = dir_cnc.join("cnc_setup_sheet.md");
        let setup_md = format!(
            "# CNC 加工方案与 2D 工程图（`{}` · 批量 `N = {}`）\n\n{}\n",
            asm.assembly_name,
            batch,
            setup_sheet_sections.join("\n")
        );
        std::fs::write(&cnc_setup_sheet_path, &setup_md).map_err(|e| e.to_string())?;
        cnc_setup_sheet_path_str = cnc_setup_sheet_path.display().to_string();
        files.push(record_validated_file(
            &out_dir,
            &cnc_setup_sheet_path,
            "cnc",
            "MARKDOWN",
            std::fs::read_to_string(&cnc_setup_sheet_path).is_ok_and(|s|s==setup_md) && !setup_sheet_sections.is_empty(),
            "CNC STEP + ISO 2D Drawing factory handoff sheet".to_string(),
        )?);
    }

    // =========================================================================
    // 5. 05_sla/ — P1-12 Unified Revision + ADR-24 Binary .ctb + .sld + Watertight *_supported.stl
    // =========================================================================
    let mut sla_supported_stl_count = 0usize;
    let mut sla_ctb_count = 0usize;
    let mut sla_spec_path_str = String::new();
    let mut sla_review=Vec::new();
    let mut expected_masks=0usize;
    if !inspect_only && !sla_parts.is_empty() {
        std::fs::create_dir_all(&dir_sla).map_err(|e| e.to_string())?;
        let mut sla_part_specs: Vec<serde_json::Value> = Vec::new();
        let mut sla_dfm_audits: Vec<serde_json::Value> = Vec::new();
        for p in &sla_parts {
            let mp = part_mesh_path(p);
            if !mp.is_file() {
                return Err(format!("Component mesh disappeared during export for {}", p.part_id));
            }
            let settings=revision.map(|r|&r.settings).unwrap_or(&serde_json::Value::Null);
            let tilt_deg=match settings["sla_variant"].as_str().unwrap_or("Tilt35Hollow"){
                "Tilt35Hollow"=>35., "Tilt45Cosmetic"=>45., "Flat0Solid"=>0.,
                _=>return Err("Unrecognized SLA orientation".into())
            };
            let laser=match settings["sla_arch"].as_str().unwrap_or("BottomUpMsla"){
                "BottomUpMsla"=>false,"TopDownLaser"=>true,
                _=>return Err("Unrecognized SLA architecture".into())
            };
            let hollow=tilt_deg!=0. && settings["sla_hollow"].as_bool().unwrap_or(true);
            let drain=hollow && settings["sla_drain"].as_bool().unwrap_or(true);
            let lattice=hollow && settings["sla_lattice"].as_bool().unwrap_or(true);
            let slug=sanitize_slug(&p.part_id);
            let sld_path=dir_sla.join(format!("{slug}.sld"));
            let mesh=solid_moldflow::bvh_undercut::load_tri_mesh_mm(&mp)?;
            let orig_tri_count=mesh.tris.len();
            let job=prepare_sla_job(&mesh,&p.part_id,&SlaSliceTilesRequest{
                mesh_path:mp.clone(),part_id:Some(p.part_id.clone()),tilt_deg,
                layer_height_mm:if laser{0.10}else{0.05},
                hollow_enabled:hollow,wall_thickness_mm:2.,lattice_infill:lattice,drain_holes_enabled:drain,
                printer_arch:if laser{"top_down_laser"}else{"bottom_up_msla"}.into(),
                out_sld_path:Some(sld_path.clone())
            })?;
            let sld_rep=job.report;
            let reread=read_sld1(&sld_path)?;
            if p.decision_state==DecisionState::Committed && resin_previews.is_some_and(|m|m.contains_key(&p.part_id)){
                release::check_print_quote(rates,p,solid_geometry::printing::Usage::Sla{resin_cm3:sld_rep.cured_resin_cm3()})?;
            }
            let matches_preview=match resin_previews.and_then(|v|v.get(&p.part_id)){
                Some(e)=>e["sha256"]==job.stream_sha256 && e["layers"]==sld_rep.physical_layer_count,
                None=>resin_previews.is_none() || p.decision_state!=DecisionState::Committed
            };
            if !matches_preview{preview_conflicts.push(p.part_id.clone());}
            let sld_ok=matches_preview && reread.layers==job.layers && reread.hatches==job.hatches && reread.rects==job.rects &&
                reread.layers.len()==sld_rep.physical_layer_count as usize && reread.layers.iter().zip(&sld_rep.layer_areas_cm2)
                    .all(|(r,&a)|r.area_cm2==a);
            files.push(record_validated_file(
                &out_dir,
                &sld_path,
                "sla",
                "SLD1",
                sld_ok,
                format!(
                    "Pure-Rust SLD1 SLA slices ({} phys / {} stored layers, {} RLE rects, {} hatch vectors)",
                    sld_rep.physical_layer_count,
                    sld_rep.sliced_layer_count,
                    sld_rep.total_rle_rects,
                    sld_rep.total_hatch_vectors
                ),
            )?);

            let mut mask_path=None;
            let mut mask_check=None;
            if !laser{
                expected_masks+=1;
                let path=dir_sla.join(format!("{slug}.ctb"));
                let checked=crate::ctb::write_masks(&reread,&path)?;
                files.push(record_validated_file(&out_dir,&path,"sla","CTB",sld_ok,
                    format!("{} × {} · {} CTB v2 masks decoded and matched. Review profile, device compatibility unverified.",
                        checked.resolution[0],checked.resolution[1],checked.layer_count))?);
                sla_ctb_count+=1;
                mask_path=Some(format!("05_sla/{slug}.ctb"));
                mask_check=Some(checked);
            }
            // STL is a reference for the external shape and the same oriented
            // posts. Internal lattice and drain masks live in the slice job.
            let mut joined=job.oriented;
            joined.extend(job.supports);
            let merged_tri_count=joined.len();
            let sup_stl_path=dir_sla.join(format!("{slug}_supported.stl"));
            write_binary_stl(&joined,&sup_stl_path)?;
            let read=read_triangles_mm(&sup_stl_path)?;
            let sup_ok=read.len()==joined.len() && solid_occt::dfm_mesh::count_boundary_edges_mm(&read)==0 &&
                read.iter().zip(&joined).all(|(a,b)|a.map(|p|p.map(|x|x as f32))==b.map(|p|p.map(|x|x as f32)));
            files.push(record_validated_file(&out_dir,&sup_stl_path,"sla","STL",sup_ok,
                format!("External reference · {tilt_deg} deg, {} support contacts. Use SLD1 for internal geometry.",sld_rep.support_tips_mm.len()))?);
            sla_supported_stl_count+=1;
            sla_review.push(serde_json::json!({
                "part_id":p.part_id,"printer_arch":sld_rep.printer_arch,
                "open_review":"Device profile, exposure calibration and support adequacy require operator verification",
                "islands":sld_rep.island_count,"trapped_sections":sld_rep.suction_cups_after_drain
            }));

            sla_dfm_audits.push(serde_json::json!({
                "part_id": p.part_id,
                "sld_file": format!("05_sla/{}.sld", slug),
                "ctb_file":mask_path,"ctb_readback":mask_check,"printer_arch":sld_rep.printer_arch,
                "analysis_pitch_mm":sld_rep.analysis_pitch_mm,"support_tips_mm":sld_rep.support_tips_mm,
                "support_pixels":sld_rep.support_pixels,"hollow":hollow,"lattice":lattice,
                "peak_area_layer_1_based":sld_rep.peak_layer+1,"peak_force_layer_1_based":sld_rep.peak_force_layer+1,
                "sld_size_bytes": sld_rep.sld_size_bytes,
                "sld_sha256": sld_rep.sld_sha256,
                "tilt_deg": sld_rep.tilt_deg,
                "layer_height_mm": sld_rep.layer_height_mm,
                "physical_layer_count": sld_rep.physical_layer_count,
                "sliced_layer_count": sld_rep.sliced_layer_count,
                "grid_nx": sld_rep.grid_nx,
                "grid_ny": sld_rep.grid_ny,
                "tile_pitch_mm": sld_rep.tile_pitch_mm,
                "solid_volume_cm3": sld_rep.solid_volume_cm3,
                "hollow_volume_cm3": sld_rep.hollow_volume_cm3,
                "cured_resin_cm3": sld_rep.cured_resin_cm3(),
                "resin_savings_pct": sld_rep.resin_savings_pct,
                "wall_tile_count": sld_rep.wall_tile_count,
                "lattice_tile_count": sld_rep.lattice_tile_count,
                "total_rle_rects": sld_rep.total_rle_rects,
                "total_hatch_vectors": sld_rep.total_hatch_vectors,
                "island_count": sld_rep.island_count,
                "islands": sld_rep.islands,
                "suction_cups_before_drain": sld_rep.suction_cups_before_drain,
                "suction_cups_after_drain": sld_rep.suction_cups_after_drain,
                "drain_holes_mm": sld_rep.drain_holes_mm,
                "peak_layer": sld_rep.peak_layer,
                "peak_area_cm2": sld_rep.peak_area_cm2,
                "peak_peel_force_n": sld_rep.peak_peel_force_n
            }));

            // P1-12: Exposure spec shares the EXACT same `physical_layer_count` & `drain_holes_mm` as SLD1 & audit!
            sla_part_specs.push(serde_json::json!({
                "part_id": p.part_id,
                "supported_stl": format!("05_sla/{}_supported.stl", slug),
                "sld_slice_file": format!("05_sla/{}.sld", slug),
                "ctb_slice_file":mask_path,"exposure_profile":mask_check,"printer_arch":sld_rep.printer_arch,
                "hollow":hollow,"lattice":lattice,"drains_enabled":drain,"layer_height_mm":sld_rep.layer_height_mm,
                "original_triangles": orig_tri_count,
                "supported_triangles": merged_tri_count,
                "support_contacts":sld_rep.support_tips_mm.len(),
                "tilt_deg": sld_rep.tilt_deg,
                "total_layers":sld_rep.physical_layer_count,
                "drain_hole_diameter_mm": 4.0,
                "drain_holes_mm": sld_rep.drain_holes_mm,
            }));
        }

        let sla_dfm_audit_path = dir_sla.join("sla_dfm_audit.json");
        let sla_dfm_audit_doc = serde_json::json!({
            "schema_version": "3.0",
            "solver_backend": "pure_rust_sld1_tile_laser_slicer",
            "assembly_name": asm.assembly_name,
            "batch_qty": batch,
            "part_count": sla_dfm_audits.len(),
            "parts": sla_dfm_audits
        });
        std::fs::write(
            &sla_dfm_audit_path,
            serde_json::to_vec_pretty(&sla_dfm_audit_doc).map_err(|e| e.to_string())?,
        )
        .map_err(|e| e.to_string())?;
        files.push(record_validated_file(
            &out_dir,
            &sla_dfm_audit_path,
            "sla",
            "JSON",
            !sla_dfm_audits.is_empty() && serde_json::from_slice::<serde_json::Value>(
                &std::fs::read(&sla_dfm_audit_path).map_err(|e|e.to_string())?).map_err(|e|e.to_string())?["parts"]
                .as_array().is_some_and(|v|v.len()==sla_parts.len()),
            "Photopolymer DFM audit synchronized with SLD1 & CTB".to_string(),
        )?);

        let sla_spec_path = dir_sla.join("sla_exposure_spec.json");
        let sla_spec_json = serde_json::json!({
            "assembly_name": asm.assembly_name,
            "batch_qty": batch,
            "status":"review_required",
            "device_interoperability_verified":false,
            "external_stl_includes_internal_masks":false,
            "parts": sla_part_specs
        });
        let sla_spec_bytes = serde_json::to_vec_pretty(&sla_spec_json).map_err(|e| e.to_string())?;
        std::fs::write(&sla_spec_path, &sla_spec_bytes).map_err(|e| e.to_string())?;
        sla_spec_path_str = sla_spec_path.display().to_string();
        files.push(record_validated_file(
            &out_dir,
            &sla_spec_path,
            "sla",
            "JSON",
            !sla_part_specs.is_empty() && std::fs::read(&sla_spec_path).map_err(|e|e.to_string())?==sla_spec_bytes,
            "Selected SLA exposure parameters and machine review requirements".to_string(),
        )?);
    }

    // =========================================================================
    // 6. 06_sls_mjf/ — ADR-24 Nested PA12-GF .3mf Powder-Bed Pack + Powder-Escape Checklist
    // =========================================================================
    let mut sls_3mf_count=0;
    let mut powder_review=Vec::new();
    let mut packed=HashSet::new();
    if !inspect_only && !sls_parts.is_empty(){
        std::fs::create_dir_all(&dir_sls).map_err(|e|e.to_string())?;
        let mut inputs=Vec::new();
        for p in &sls_parts{
            let material=release::powder_grade(revision,&p.part_id).to_string();
            if let Some(r)=revision {
                let id=&p.part_id;
                let q=&rates[id][ProcessKind::SlsMjf.as_str()];
                let (price,_)=powder::quote(&material,p.metrics.volume_cm3,p.metrics.surface_area_cm2)?;
                if r.settings["powder_materials"][id]!=material ||
                    q[0].as_f64().is_none_or(|v|(v-price).abs()>1e-6) || q[1].as_f64()!=Some(0.) {
                    return Err(format!("{id} · Powder grade or price differs from the selected member"))
                }
            }
            inputs.push(powder::Input{id:p.part_id.clone(),material,mesh:read_triangles_mm(&part_mesh_path(p))?});
        }
        let plan=powder::plan(&inputs)?;
        let mut checklist=format!(
            "# SLS/MJF 抽粉通道几何筛查 · {}\n\n每台一套，批量 {}。粉箱 350 × 350 × 350 mm，包络间隙和边距均 ≥ 5 mm。\n\n\
            封闭空腔采用外部六邻域连通性检查。Ø3 mm 球形探针估算可达性。结果受采样分辨率影响，仍需供应商复核材料与清粉工艺。\n\n\
            | 箱 | 零件 | 粉材 | 平移 (mm) | 体积 (cm³) | 采样 (mm) | 估算滞留 (mm³) | 结论 |\n\
            |---|---|---|---|---:|---:|---:|---|\n",asm.assembly_name,batch);
        for tray in &plan{
            let tag=if tray.material==powder::GF{"pa12gf"}else{"pa12"};
            let path=dir_sls.join(format!("sls_mjf_{tag}_nested_{:03}.3mf",tray.tray));
            write_powder_3mf(&path,&format!("{} SLS/MJF {} tray {}",asm.assembly_name,tray.material,tray.tray),tray,&inputs)?;
            for p in &tray.placements{
                sources.insert(p.part_id.clone(),crate::datum_audit::Source::Powder(path.clone(),p.translation_mm));
                let e=&p.powder_escape;
                if !packed.insert(p.part_id.clone()){return Err("Duplicate powder member".into())}
                if !e.clear(){powder_review.push(serde_json::json!({"part_id":p.part_id,"escape":e}));}
                let [x,y,z]=p.translation_mm;
                checklist.push_str(&format!("| {} | {} | {} | {x:.4}, {y:.4}, {z:.4} | {:.3} | {} | {:.3} | {} · {} |\n",
                    tray.tray,p.part_id,p.material,p.volume_mm3*0.001,
                    if e.pitch_mm>0.{format!("{:.2}",e.pitch_mm)}else{"—".into()},e.trapped_mm3,e.label(),e.method));
            }
            sls_3mf_count+=1;
            files.push(record_validated_file(&out_dir,&path,"sls_mjf","3MF",true,
                format!("Reimported {} powder objects. Transforms, bounds, base material, source mesh, spacing and powder access checked.",tray.placements.len()))?);
        }
        let check=dir_sls.join("sls_powder_escape_checklist.md");
        std::fs::write(&check,&checklist).map_err(|e|e.to_string())?;
        files.push(record_validated_file(&out_dir,&check,"sls_mjf","MARKDOWN",
            packed.len()==sls_parts.len() && std::fs::read_to_string(&check).map_err(|e|e.to_string())?==checklist,
            format!("{} builds, {} parts requiring powder review",sls_3mf_count,powder_review.len()))?);
    }

    // =========================================================================
    // 7. 07_assembly/assembly_guide_a4.pdf — Real A4 Vector Assembly & 4x Junction Guide PDF
    // =========================================================================
    let mut datum_rep = datum_lock_and_offset(&DatumLockRequest {
        assembly: &asm,
        source_path: &asm.source_path,
        project_dir: None,
        spatial_pins: &[],
    })?;
    let audit=crate::datum_audit::audit(&out_dir,&asm,&nominal,revision,&sources,&mut files)?;
    // A pre-enlarged bore must not receive a second allowance in the
    // inspection guide. Give the measured digital diameter, without
    // inferring a thread specification from its new size.
    if let Some(rev)=revision {
        release::finished_datums(&mut datum_rep,&rev.settings["geometry_changes"]);
    }
    let layout=if revision.is_some_and(|r|r.settings["cooling"]=="StraightDrilled"){"straight"}else{"conformal"};
    let fit=solid_moldflow::assembly_fit::fit_with_settings(&asm,&asm.source_path,false,
        revision.map(|_|&programs),layout)?;
    let mc_rep=yield_from_fit(&asm,&fit,1000,2026_0300)?;
    let asm_guide_path = dir_asm.join("assembly_guide_a4.pdf");
    let (guide_sz, _) =
        generate_assembly_guide_pdf(&asm, &datum_rep,
            if mc_rep.trials>0{mc_rep.pre_fix_yield_pct}else{f64::NAN}, &asm_guide_path)?;
    use solid_ingest::assembly::guide::Plan;
    let plan=Plan::read(Path::new(&asm.source_path),asm.parts.iter().map(|p|p.part_id.clone()))?;
    let guide_ok = std::fs::read(&asm_guide_path)
        .map(|b| guide_sz==b.len() as u64 &&
             crate::iso_drawing_pdf::validate_drawing_pdf(&b,asm.parts.len()+plan.extra_pages()) &&
             plan.matches(&b, |id| {
                 let part=asm.parts.iter().find(|p|p.part_id==id)?;
                 Some(Plan::part_tag(id,part.assigned_process.as_str(),
                     geometry.get(&part.part_id)?["slice_mesh_sha256"].as_str()?))
             }))
        .unwrap_or(false);
    files.push(record_validated_file(
        &out_dir,
        &asm_guide_path,
        "assembly",
        "PDF",
        guide_ok,
        format!(
            "A4 per-part assembly inspection PDF ({} bytes)",
            guide_sz
        ),
    )?);

    // =========================================================================
    // 8. Unified 8/8 Release Gates & Top-level manifest.json (100% file coverage!)
    // =========================================================================
    // Reuse the exact approved mechanical settings and results from G5.
    let displacement=asm.parts.iter().filter_map(|p|
        study["members"][&p.part_id]["result"]["max_disp_mm"].as_f64()
            .map(|v|(p.part_id.clone(),v))).collect();
    let contact = solid_moldflow::assembly_fit::audit_assembly(
        &asm,&asm.source_path,revision.map_or(1.0, |r|r.load_kg),24,None,&displacement,Some(&programs),None,layout,Some(&fit))?;
    let single = asm.parts.len()==1;
    // Refuse a positive gate for unexamined motion. If the starting pose
    // already intersects, publish its evidence and the list still to test.
    let mut joint_tests=Vec::new();
    let mut untested=contact.joints.unresolved.clone();
    let start_clear=contact.frames.first().is_some_and(|p|p.unresolved_pairs==0 && p.penetration_count==0);
    for joint in &contact.joints.available{
        if start_clear{
            let test=solid_moldflow::assembly_fit::audit_assembly(&asm,&asm.source_path,
                revision.map_or(1.,|r|r.load_kg),24,None,&displacement,Some(&programs),Some(&joint.name),layout,Some(&fit));
            if let Ok(report)=test{joint_tests.push(report);continue}
        }
        untested.push(joint.name.clone());
    }
    let mut proof=solid_domain::fit_evidence::FitEvidence{
        revision:revision.map(|r|r.revision.clone()),source_sha256:publication.digest.clone(),
        members:asm.parts.iter().map(|p|(p.part_id.clone(),p.assigned_process.as_str().to_owned())).collect(),
        not_applicable:single,passed:false,fit,sampling:mc_rep,disassembly:contact,joint_tests,untested,
    };
    let reference=format!("sha256:{}",proof.source_sha256);
    proof.fit.source_path=reference.clone();
    proof.sampling.source_path=reference.clone();
    for result in std::iter::once(&mut proof.disassembly).chain(proof.joint_tests.iter_mut()){
        result.source_path=reference.clone();
        if let Some(other)=&mut result.manufactured{other.source_path=reference.clone();}
    }
    proof.passed=proof.verified();
    let fit_file=dir_asm.join("fit_and_motion.json");
    let encoded=serde_json::to_vec_pretty(&proof).map_err(|e|e.to_string())?;
    std::fs::write(&fit_file,&encoded).map_err(|e|e.to_string())?;
    files.push(record_validated_file(&out_dir,&fit_file,"assembly","FIT",
        std::fs::read(&fit_file).map_err(|e|e.to_string())?==encoded,
        "Static pairs, tolerance samples, continuous disassembly and declared joint travel".into())?);
    let robot=crate::robot_package::issue(&out_dir,&asm,
        revision.map(|r|r.revision.as_str()),&publication.digest,&mut files)?;
    let criteria=crate::robot_package::evaluate(&out_dir,&asm,revision.map(|r|&r.settings["criteria"]),
        robot.as_ref(),&proof,&mut files)?;
    let criteria_ok=criteria.as_ref().is_none_or(|c|c.passed);
    let acceptance=criteria.as_ref().map(|c|serde_json::json!({"profile_sha256":c.profile_sha256,
        "checks":c.checks.len(),"failed":c.failed,"unverified":c.unverified,"passed":c.passed}));
    let robot_count=usize::from(robot.is_some());
    let robot_assets=robot.as_ref().map_or(0,|r|r.assets.len());
    let collision_review=robot.as_ref().map_or(&[][..],|r|r.collision_review.as_slice());
    let inertia_review=robot.as_ref().map_or(&[][..],|r|r.inertia_review.as_slice());
    let robot_ok=collision_review.is_empty() && inertia_review.is_empty();
    let indexed = release::inventory_matches(&out_dir,&files)?;
    let valid = |category:&str,kind:&str| files.iter()
        .filter(|f| f.category==category && f.format==kind && f.validated).count();
    let required = [("bom","CSV",1),("assembly","PDF",1),("cnc","MARKDOWN",usize::from(!cnc_parts.is_empty())),
        ("assembly","ACCEPTANCE",usize::from(criteria.is_some())),("assembly","URDF",robot_count),("assembly","KINEMATICS",robot_count),
        ("assembly","URDF_ASSET",robot_assets),("assembly","FIT",1),("assembly","DATUM",1),("assembly","STRUCTURAL",1),("fdm","GCODE",fdm_parts.len()),("fdm","GCODE_3MF",fdm_parts.len()),
        ("fdm","SBD1",fdm_parts.len()),("fdm","BEADS",fdm_parts.len()),
        ("mold","PDF",mold_parts.len()),("mold","HTML",mold_parts.len()),("mold","MARKDOWN",mold_parts.len()),
        ("mold","MESHBIN",mold_parts.len()),("mold","JSON",mold_parts.len()),("mold","FILL",expected_fill),("mold","THERMAL",mold_parts.len()),("mold","STEP",mold_parts.len()),("mold","STL",mold_parts.len()),
        ("cnc","FEATURES",cnc_parts.len()),("cnc","STEP",cnc_parts.len()),("cnc","PDF",cnc_parts.len()),
        ("sla","STL",sla_parts.len()),("sla","CTB",expected_masks),("sla","SLD1",sla_parts.len()),
        ("sla","JSON",if sla_parts.is_empty(){0}else{2}),
        ("sls_mjf","3MF",sls_3mf_count),("sls_mjf","MARKDOWN",usize::from(!sls_parts.is_empty()))];
    let complete = !inspect_only && required.iter().all(|(c,k,n)|valid(c,k)==*n);
    let all_files_valid = complete && files.iter().all(|f| f.validated);
    let all_parts_committed = pending_part_count == 0;
    let no_fake_cnc_nc = !files.iter().any(|f| f.relative_path.ends_with(".nc"));
    // A predicted compensation cannot substitute for a measurement on the finished part.
    let edits_pending=revision.is_some_and(|r|r.settings["wall_recipes"].as_object().is_some_and(|m|!m.is_empty()));
    let datums_ok = !inspect_only && !edits_pending && audit["passed"]==true && datum_rep.deleted_part_residue_count == 0;
    let closure = missing_specs.is_empty() && bom_rows==asm.units.len() && bom_rows>0 &&
        asm.units.iter().map(|u|u.part_ids.len()).sum::<usize>() == asm.parts.len();
    let measured_yield=proof.measured_yield();
    let release_gates = vec![
        serde_json::json!({"id":"G1","name":"bom_closed_sum","passed":closure,"missing_purchase_specs":missing_specs}),
        serde_json::json!({"id":"G2","name":"parts_committed","passed":all_parts_committed,"pending_parts":pending_part_count}),
        serde_json::json!({"id":"G3","name":"datum_locks_verified","passed":datums_ok,"features_measured":audit["measured"],"details":audit["errors"],"wall_changes_pending":edits_pending}),
        serde_json::json!(proof.release_gate()),
        serde_json::json!({"id":"G5","name":"process_outputs_complete","structural_passed":structural_ok,
            "structural_risks":study["risks"],"structural_errors":study["errors"],"preview_conflicts":preview_conflicts,"robot_collision_review":collision_review,
            "robot_inertia_review":inertia_review,"acceptance":acceptance,"passed":criteria_ok && robot_ok && structural_ok && preview_conflicts.is_empty() && all_files_valid && no_fake_cnc_nc && mold_risks.is_empty() && missing_gate.is_empty() && missing_source_step.is_empty() && invalid_solids.is_empty() && cnc_review.is_empty() && sla_review.is_empty() && packed.len()==sls_parts.len() && powder_review.is_empty(),"powder_review":powder_review,"sla_review":sla_review,"cnc_review":cnc_review,"invalid_solids":invalid_solids,"mold_review":mold_risks,
            "mold_missing_source_step":missing_source_step,"mold_missing_gate":missing_gate}),
        serde_json::json!({"id":"G6","name":"assembly_guide_pdf_valid","passed":guide_ok,
            "sequence":plan, "sequence_sha256":plan.digest()?,"operations":plan.extra_pages(),
            "scope":"Dependency and geometry inspection. Physical installation requires access and retention review."}),
        serde_json::json!({"id":"G7","name":"all_deliverables_validated","passed":all_files_valid}),
        serde_json::json!({"id":"G8","name":"manifest_100pct_indexed","passed":indexed}),
    ];
    let release_gates_passed = solid_domain::release_index::passed_count(&release_gates)?;
    let release_gates_total = solid_domain::release_index::GATES.len();
    let all_validated = all_files_valid && all_parts_committed && release_gates_passed == release_gates_total;

    let manifest_path = out_dir.join("manifest.json");
    let manifest_doc = serde_json::json!({
        "schema_version": "3.0",
        "engine_version": "3.0.0",
        "assembly_name": asm.assembly_name,
        "batch_qty": batch,
        "pending_parts": pending_part_count,
        "inspection_only":inspect_only,"geometry":geometry,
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
        mold_report_md_path: mold_md_path_str,
        mold_report_html_path: mold_html_path_str,
        cnc_setup_sheet_path: cnc_setup_sheet_path_str,
        sla_exposure_spec_path: sla_spec_path_str,
        fdm_gcode_count,
        mold_asset_count:files.iter().filter(|f|f.category=="mold").count(),
        cnc_nc_count,
        sla_supported_stl_count,
        cnc_drawing_pdf_count,
        sls_3mf_count,
        sla_ctb_count,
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
        .unwrap_or(path)
        .display()
        .to_string();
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

fn unit_quote(unit_parts:&[&PartNode],process:ProcessKind,rates:&serde_json::Value,qty:u32)->(f64,f64,u32){
            let mut u_cost = 0.0_f64;
            let mut capex = 0.0_f64;
            for p in unit_parts {
                if let Some((price,tool))=release::quoted_price(rates,&p.part_id,process,qty) {
                    u_cost+=price;capex+=tool;continue;
                }
                let (_, opts) = quote_part_options(&p.metrics, qty);
                if let Some(opt) = opts.iter().find(|o| o.process == process) {
                    u_cost += opt.unit_cost_cny;
                    capex += opt.tooling_cost_cny;
                }
            }
            let lead = match process {
                ProcessKind::Mold => 14,
                ProcessKind::Cnc => 7,
                ProcessKind::SlsMjf => 4,
                ProcessKind::Sla => 4,
                ProcessKind::Fdm => 3,
                ProcessKind::StandardHardware => 2,
            };
            (round2(u_cost), round2(capex), lead)
}

fn write_procurement_bom_csv(
    asm: &AssemblyGraph,
    specs:&solid_domain::procurement::Specifications,
    mold_resin: &str,
    filament: &str,
    revision:Option<&Revision>,
    rates:&serde_json::Value,
    inspect_only:bool,
    out_path: &Path,
) -> Result<usize, String> {
    let part_map: HashMap<&str, &PartNode> =
        asm.parts.iter().map(|p| (p.part_id.as_str(), p)).collect();
    // UTF-8 BOM prefix (`\u{FEFF}`) for clean Chinese display in Microsoft Excel & WPS
    let mut csv = String::from(
        "\u{FEFF}unit_name,indivisible_lock,part_count,process,material,qty_50_cny,qty_200_cny,qty_1000_cny,qty_5000_cny,mold_capex_cny,lead_time_days,batch_qty,current_unit_cny,part_ids,unit_id,scope\n",
    );
    let mut row_count = 0usize;
    for unit in &asm.units {
        if unit.part_ids.is_empty() {
            continue;
        }
        let unit_parts: Vec<&PartNode> = unit
            .part_ids
            .iter()
            .filter_map(|pid| part_map.get(pid.as_str()).copied())
            .collect();

        let quote_at = |qty: u32| -> (f64, f64, u32) {
            unit_quote(&unit_parts,unit.process,rates,qty)
        };

        let (c50, _, _) = quote_at(50);
        let (c200, _, lead_days) = quote_at(200);
        let (c1000, _, _) = quote_at(1000);
        let (c5000, _, _) = quote_at(5000);
        let hardware;
        let material = match unit.process {
            ProcessKind::Mold => mold_resin,
            ProcessKind::Cnc => "Al 6061-T6",
            ProcessKind::SlsMjf => release::powder_grade(revision,&unit.part_ids[0]),
            ProcessKind::Fdm => filament,
            ProcessKind::Sla => "Tough 2000 Resin",
            ProcessKind::StandardHardware => {
                hardware=solid_domain::procurement::description(&unit.part_ids,specs);
                &hardware
            },
        };
        let safe_name = unit.display_name.replace('"',"\"\"");
        let ids=unit.part_ids.join("|").replace('"',"\"\"");
        let (current,capex,_)=quote_at(asm.batch_qty);
        let uid=unit.unit_id.replace('"',"\"\"");
        let scope=if inspect_only{"inspection_only"}else{"cost_estimate"};
        csv.push_str(&format!(
            "\"{}\",{},{},{},\"{}\",{:.2},{:.2},{:.2},{:.2},{:.2},{},{},{:.2},\"{}\",\"{}\",{}\n",
            safe_name,
            unit.locked_indivisible,
            unit_parts.len(),
            unit.process.as_str(),
            material.replace('"',"\"\""),
            c50,
            c200,
            c1000,
            c5000,
            capex,
            lead_days,asm.batch_qty,current,ids,uid,scope
        ));
        row_count += 1;
    }
    std::fs::write(out_path, csv.as_bytes()).map_err(|e| e.to_string())?;
    Ok(row_count)
}

fn pin_status(p:&solid_domain::EjectorPinSpec)->&'static str{
    if !(p.whitening_risk || p.punching_risk){"局部应力符合限值"}
    else if !p.recommended_diameter_fits{"建议径空间不足，需重新布置"}
    else if p.punching_risk && p.whitening_risk{"顶白和顶穿风险"}
    else if p.punching_risk{"顶穿风险"}else{"顶白风险"}
}

#[allow(clippy::too_many_arguments)]
fn render_mold_dfm_markdown(
    asm: &AssemblyGraph,
    part: &PartNode,
    mat: &solid_domain::MaterialEntry50,
    pc: &solid_domain::PackingCoolingReport,
    w_conf: &solid_domain::WarpageFeaReport,
    w_str: &solid_domain::WarpageFeaReport,
    uc: &solid_domain::UndercutEjectorReport,
    dfm: &solid_domain::CadApplyDfmBrepReport,
) -> String {
    let mut md = format!(
        "# 注塑开模 DFM / 保压冷却 / 翘曲顶出工程对账报告\n\n\
         - **装配体**：`{}`（批量 `N = {}`）\n\
         - **当前开模件**：`{}`（尺寸 `{:.1} × {:.1} × {:.1} mm`，体积 `{:.2} cm³`）\n\
         - **选用树脂（50 材料库）**：`{}`（`{}` · 熔温 `{:.0}°C` / 模温 `{:.0}°C` / 顶出 `{:.0}°C` / 缩水 `{:.2}%/{:.2}%` / 单价 `¥{:.1}/kg`）\n\
         - **几何改模内核**：`{}`（实体闭合 `valid_solid = {}`，体积变化 `{:+.2}%`）\n\n\
         ## 一、保压、缩痕与随形水路 vs 直钻水路冷却对比\n\n\
         | 指标 | 随形水路 (Conformal) | 钻孔直水路 (Straight) | 直钻减随形 |\n\
         |---|---:|---:|---:|\n\
         | 冷却时间 (s) | **{:.2} s** | {:.2} s | **{:+.2} s ({:+.1}%)** |\n\
         | 每模成型周期 (s) | **{:.2} s** | {:.2} s | 机时费差 **¥{:+.2}/件** (批量 ¥{:+.2}) |\n\
         | 模壁温差 ΔT (°C) | **{:.2} °C** | {:.2} °C | 温差估计 |\n\
         | 冷却液雷诺数 Re | {:.0} (湍流={}) | {:.0} (湍流={}) | 按雷诺数判断 |\n\
         | 当前选定水路 | 体收缩 {:.2}% | 最大缩痕 **{:.3} mm** (Pass={}) | 浇口冻结 {:.2} s |\n\n\
         ## 二、3D Hex8 热力耦合翘曲有限元分析\n\n\
         - **随形冷却方案**：最大翘曲 **`{:.3} mm`**，平面度误差 **`{:.3} mm`**（公差 `{:.2} mm`，结论：**`{}`**），反向位移预览 `[{:+.3}, {:+.3}, {:+.3}] mm`\n\
         - **直钻水路对照**：最大翘曲 `{:.3} mm`，平面度误差 `{:.3} mm`（网格 `{}` `HEX8` 单元，`{}` DOFs，PCG 残差 `{:.2e}`）\n\n\
         ## 三、BVH 双向开模倒扣滑块与顶针发白校核\n\n\
         - **开模方向**：`{}` 轴 | **倒扣三角面**：`{}` / `{}` (`{:.2}%`) | **倒扣投影面积**：`{:.1} mm²` | **滑块口袋数**：`{}`\n\
         - **脱模力 `F_demold`**：`{:.3} kN` | **顶出许用应力 `0.65·σ_y`**：`{:.2} MPa` | **发白风险顶针数**：`{}` / `{}`\n\n",
        asm.assembly_name,
        asm.batch_qty,
        part.part_id,
        part.metrics.bbox_size_mm[0],
        part.metrics.bbox_size_mm[1],
        part.metrics.bbox_size_mm[2],
        part.metrics.volume_cm3,
        mat.display_name_zh,
        mat.grade_code,
        mat.melt_temp_c,
        mat.mold_temp_c,
        mat.eject_temp_c,
        mat.shrink_flow_pct,
        mat.shrink_trans_pct,
        mat.cost_cny_per_kg,
        dfm.geometry_backend,
        dfm.valid_solid,
        dfm.volume_delta_pct,
        pc.conformal.cooling_time_s,
        pc.straight.cooling_time_s,
        pc.straight.cooling_time_s-pc.conformal.cooling_time_s,
        100.*(pc.straight.cooling_time_s-pc.conformal.cooling_time_s)/pc.straight.cooling_time_s.max(1e-6),
        pc.conformal.total_cycle_s,
        pc.straight.total_cycle_s,
        pc.unit_cost_savings_cny,
        pc.batch_cost_savings_cny,
        pc.conformal.mold_wall_delta_c,
        pc.straight.mold_wall_delta_c,
        pc.conformal.coolant_reynolds,
        pc.conformal.turbulent_flow,
        pc.straight.coolant_reynolds,
        pc.straight.turbulent_flow,
        pc.volumetric_shrinkage_pct,
        pc.max_sink_mark_mm,
        pc.sink_mark_pass,
        pc.gate_freeze_time_s,
        w_conf.max_warpage_mm,
        w_conf.flatness_error_mm,
        w_conf.tolerance_mm,
        if w_conf.pass { "PASS" } else { "REVIEW" },
        w_conf.inverse_camber_compensation_mm[0],
        w_conf.inverse_camber_compensation_mm[1],
        w_conf.inverse_camber_compensation_mm[2],
        w_str.max_warpage_mm,
        w_str.flatness_error_mm,
        w_str.hex_element_count,
        w_str.dof_count,
        w_str.pcg_residual,
        uc.pull_axis.to_uppercase(),
        uc.undercut_tri_count,
        uc.total_tri_count,
        uc.undercut_pct,
        uc.projected_undercut_area_mm2,
        uc.pocket_count,
        uc.demold_force_kn,
        uc.allowable_pin_stress_mpa,
        uc.whitening_risk_count,
        uc.ejector_pins.len()
    );
    if !uc.pockets.is_empty() {
        md.push_str("### 滑块口袋清单\n| 编号 | 倒扣面数 | 投影面积 (mm²) | 滑块方向 | 最小抽芯行程 (mm) |\n|---:|---:|---:|---|---:|\n");
        for pk in &uc.pockets {
            md.push_str(&format!(
                "| S{:02} | {} | {:.1} | `[{:.2}, {:.2}, {:.2}]` | **{:.1} mm** |\n",
                pk.pocket_id,
                pk.tri_count,
                pk.projected_area_mm2,
                pk.slider_dir[0],
                pk.slider_dir[1],
                pk.slider_dir[2],
                pk.required_slider_stroke_mm
            ));
        }
        md.push('\n');
    }
    md.push_str("### 顶针布置与顶白应力校核\n| 顶针 | 坐标 (mm) | 局部壁厚 (mm) | 现选径 (mm) | 接触应力 (MPa) | 推荐径 (mm) | 状态 |\n|---:|---|---:|---:|---:|---:|---|\n");
    for pin in &uc.ejector_pins {
        md.push_str(&format!(
            "| E{:02} | `({:.1}, {:.1}, {:.1})` | {:.2} | Ø{:.1} | {:.2} | Ø{:.1} | {} |\n",
            pin.pin_id,
            pin.x,
            pin.y,
            pin.z,
            pin.local_wall_mm,
            pin.dia_mm,
            pin.stress_mpa,
            pin.recommended_dia_mm,
            pin_status(pin)
        ));
    }
    md
}

#[allow(clippy::too_many_arguments)]
fn render_mold_dfm_html(
    asm: &AssemblyGraph,
    part: &PartNode,
    mat: &solid_domain::MaterialEntry50,
    pc: &solid_domain::PackingCoolingReport,
    w_conf: &solid_domain::WarpageFeaReport,
    w_str: &solid_domain::WarpageFeaReport,
    uc: &solid_domain::UndercutEjectorReport,
    dfm: &solid_domain::CadApplyDfmBrepReport,
    rates:&serde_json::Value,
) -> String {
    let max_cool = pc.straight.total_cycle_s.max(pc.conformal.total_cycle_s).max(1.0);
    let w_conf_bar = (pc.conformal.total_cycle_s / max_cool * 220.0).clamp(0.0, 220.0);
    let w_str_bar = (pc.straight.total_cycle_s / max_cool * 220.0).clamp(0.0, 220.0);

    let max_warp = w_str
        .max_warpage_mm
        .max(w_conf.max_warpage_mm)
        .max(w_conf.tolerance_mm)
        .max(0.1);
    let warp_c_bar = (w_conf.max_warpage_mm / max_warp * 220.0).clamp(0.0, 220.0);
    let warp_s_bar = (w_str.max_warpage_mm / max_warp * 220.0).clamp(0.0, 220.0);
    let tol_x = 95.0 + (w_conf.tolerance_mm / max_warp * 220.0).clamp(0.0, 220.0);

    let map:HashMap<_,_>=asm.parts.iter().map(|p|(&p.part_id,p)).collect();
    let tco_vals=[50,200,1000,5000].map(|q|round2(asm.units.iter().map(|u|{
        let members=u.part_ids.iter().filter_map(|id|map.get(id).copied()).collect::<Vec<_>>();
        unit_quote(&members,u.process,rates,q).0
    }).sum::<f64>()));
    let tco_max = tco_vals.iter().copied().fold(1.0_f64, f64::max);
    let pts: Vec<String> = tco_vals
        .iter()
        .enumerate()
        .map(|(i, &v)| {
            let x = 55.0 + i as f64 * 95.0;
            let y = 125.0 - (v / tco_max * 88.0);
            format!("{:.1},{:.1}", x, y)
        })
        .collect();

    let mut pin_rows = String::new();
    for pin in &uc.ejector_pins {
        pin_rows.push_str(&format!(
            "<tr><td>E{:02}</td><td>({:.1}, {:.1}, {:.1})</td><td>{:.2} mm</td><td>Ø{:.1}</td><td>{:.2} MPa</td><td>Ø{:.1}</td><td class='{}'>{}</td></tr>\n",
            pin.pin_id,
            pin.x,
            pin.y,
            pin.z,
            pin.local_wall_mm,
            pin.dia_mm,
            pin.stress_mpa,
            pin.recommended_dia_mm,
            if pin.whitening_risk || pin.punching_risk { "warn" } else { "ok" },
            pin_status(pin)
        ));
    }

    format!(
        r##"<!DOCTYPE html>
<html lang="zh-CN">
<head>
<meta charset="utf-8" />
<title>注塑开模 DFM 与冷却翘曲工程报告 — {asm}</title>
<style>
  body {{ font-family: -apple-system, BlinkMacSystemFont, "PingFang SC", "Helvetica Neue", sans-serif; color: #1e293b; background: #f8fafc; margin: 0; padding: 28px; }}
  .sheet {{ max-width: 980px; margin: 0 auto; background: #ffffff; border: 1px solid #e2e8f0; border-radius: 12px; padding: 32px; box-shadow: 0 4px 18px rgba(15,23,42,0.06); }}
  h1 {{ margin: 0 0 8px 0; font-size: 22px; color: #0f172a; }}
  h2 {{ margin: 24px 0 10px 0; font-size: 16px; border-left: 4px solid #0284c7; padding-left: 10px; color: #0f172a; }}
  .meta {{ display: grid; grid-template-columns: repeat(3, 1fr); gap: 12px; margin: 16px 0; }}
  .card {{ background: #f1f5f9; border-radius: 8px; padding: 12px 14px; font-size: 13px; }}
  .card b {{ display: block; font-size: 17px; color: #0f172a; margin-top: 4px; }}
  .charts {{ display: grid; grid-template-columns: 1fr 1fr; gap: 16px; margin-top: 12px; }}
  .chart-box {{ border: 1px solid #e2e8f0; border-radius: 8px; padding: 12px; background: #ffffff; }}
  table {{ width: 100%; border-collapse: collapse; font-size: 13px; margin-top: 10px; }}
  th, td {{ border: 1px solid #cbd5e1; padding: 7px 10px; text-align: left; }}
  th {{ background: #f1f5f9; font-weight: 600; }}
  .ok {{ color: #15803d; font-weight: 600; }}
  .warn {{ color: #b45309; font-weight: 600; }}
  @media print {{ body {{ background: #fff; padding: 0; }} .sheet {{ box-shadow: none; border: none; }} }}
</style>
</head>
<body>
<div class="sheet">
  <h1>注塑开模 DFM · 保压冷却 · 3D 翘曲与顶出工程报告</h1>
  <p style="color:#475569;font-size:13px;margin:0;">装配体：<b>{asm}</b> · 当前开模件：<b>{part}</b> · 树脂：<b>{mat_zh} ({mat_grade})</b> · 改模内核：<b>{backend}</b> (实体闭合={valid})</p>

  <div class="meta">
    <div class="card">直钻减随形 · 周期差<b>{saved_s:+.2} s ({red_pct:+.1}%)</b>估算机时费差 ¥{unit_save:+.2}/件</div>
    <div class="card">3D HEX8 已选水路翘曲<b>{selected_w:.3} mm (平面度 {selected_f:.3} mm)</b>公差 ≤ {tol:.2} mm</div>
    <div class="card">BVH 倒扣与脱模力<b>{uc_n} 倒扣面 · {pockets} 滑块</b>F_demold = {fd:.2} kN</div>
  </div>

  <h2>一、随形冷却 vs 直水路周期与 3D 翘曲对比（内嵌矢量图表）</h2>
  <div class="charts">
    <div class="chart-box">
      <svg viewBox="0 0 380 140" width="100%" height="140">
        <text x="10" y="18" font-size="12" font-weight="600" fill="#0f172a">每模周期对比 (s)</text>
        <text x="10" y="58" font-size="11" fill="#334155">随形水路</text>
        <rect x="95" y="44" width="{w_conf_bar:.1}" height="20" rx="4" fill="#0ea5e9" />
        <text x="{w_conf_tx:.1}" y="58" font-size="11" font-weight="600" fill="#0369a1">{c_cyc:.1}s</text>
        <text x="10" y="98" font-size="11" fill="#334155">钻孔直水路</text>
        <rect x="95" y="84" width="{w_str_bar:.1}" height="20" rx="4" fill="#94a3b8" />
        <text x="{w_str_tx:.1}" y="98" font-size="11" fill="#475569">{s_cyc:.1}s</text>
      </svg>
    </div>
    <div class="chart-box">
      <svg viewBox="0 0 380 140" width="100%" height="140">
        <text x="10" y="18" font-size="12" font-weight="600" fill="#0f172a">3D Hex8 翘曲对比 (mm)</text>
        <text x="10" y="58" font-size="11" fill="#334155">随形冷却</text>
        <rect x="95" y="44" width="{warp_c_bar:.1}" height="20" rx="4" fill="#10b981" />
        <text x="{warp_c_tx:.1}" y="58" font-size="11" font-weight="600" fill="#047857">{wc:.3}mm</text>
        <text x="10" y="98" font-size="11" fill="#334155">直钻冷却</text>
        <rect x="95" y="84" width="{warp_s_bar:.1}" height="20" rx="4" fill="#f59e0b" />
        <text x="{warp_s_tx:.1}" y="98" font-size="11" fill="#b45309">{ws:.3}mm</text>
        <line x1="{tol_x:.1}" y1="30" x2="{tol_x:.1}" y2="120" stroke="#ef4444" stroke-dasharray="4 3" stroke-width="1.5" />
        <text x="{tol_x:.1}" y="132" font-size="10" fill="#dc2626">公差 {tol:.2}mm</text>
      </svg>
    </div>
  </div>

  <h2>二、整机分批量单价（N = 50 / 200 / 1,000 / 5,000）</h2>
  <div class="chart-box">
    <svg viewBox="0 0 420 155" width="100%" height="155">
      <line x1="45" y1="125" x2="385" y2="125" stroke="#cbd5e1" />
      <polyline fill="none" stroke="#2563eb" stroke-width="2.5" points="{tco_pts}" />
      <text x="42" y="144" font-size="11" fill="#475569">N=50 (¥{t0:.2})</text>
      <text x="132" y="144" font-size="11" fill="#475569">N=200 (¥{t1:.2})</text>
      <text x="222" y="144" font-size="11" fill="#475569">N=1k (¥{t2:.2})</text>
      <text x="318" y="144" font-size="11" fill="#475569">N=5k (¥{t3:.2})</text>
    </svg>
  </div>

  <h2>三、顶针排布与顶白应力验证（许用 ≤ {allow_mpa:.2} MPa）</h2>
  <table>
    <thead><tr><th>顶针</th><th>坐标 (mm)</th><th>局部壁厚</th><th>现选径</th><th>接触应力</th><th>推荐径</th><th>状态</th></tr></thead>
    <tbody>{pin_rows}</tbody>
  </table>
</div>
</body>
</html>
"##,
        asm = escape_html(&asm.assembly_name),
        part = escape_html(&part.part_id),
        mat_zh = mat.display_name_zh,
        mat_grade = mat.grade_code,
        backend = dfm.geometry_backend,
        valid = dfm.valid_solid,
        saved_s = pc.cycle_time_saved_s,
        red_pct = pc.cycle_reduction_pct,
        unit_save = pc.unit_cost_savings_cny,
        wc = w_conf.max_warpage_mm,
        ws = w_str.max_warpage_mm,
        selected_w = if pc.sink_layout=="straight"{w_str.max_warpage_mm}else{w_conf.max_warpage_mm},
        selected_f = if pc.sink_layout=="straight"{w_str.flatness_error_mm}else{w_conf.flatness_error_mm},
        tol = w_conf.tolerance_mm,
        uc_n = uc.undercut_tri_count,
        pockets = uc.pocket_count,
        fd = uc.demold_force_kn,
        w_conf_bar = w_conf_bar,
        w_conf_tx = 100.0 + w_conf_bar,
        c_cyc = pc.conformal.total_cycle_s,
        w_str_bar = w_str_bar,
        w_str_tx = 100.0 + w_str_bar,
        s_cyc = pc.straight.total_cycle_s,
        warp_c_bar = warp_c_bar,
        warp_c_tx = 100.0 + warp_c_bar,
        warp_s_bar = warp_s_bar,
        warp_s_tx = 100.0 + warp_s_bar,
        tol_x = tol_x,
        tco_pts = pts.join(" "),
        t0 = tco_vals[0],
        t1 = tco_vals[1],
        t2 = tco_vals[2],
        t3 = tco_vals[3],
        allow_mpa = uc.allowable_pin_stress_mpa,
        pin_rows = pin_rows
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn export_all_five_processes_indexes_outputs_but_unsigned_parts_cannot_release() {
        let tmp = std::env::temp_dir().join(format!("solid_v30_deliv_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&tmp);
        std::fs::create_dir_all(&tmp).unwrap();

        let synth_stl = tmp.join("test_gimbal.stl");
        let mut ascii = String::new();
        for (name, dims, shift) in [
            ("housing", [110.0, 70.0, 32.0], [0.0, 0.0, 16.0]),
            ("mount", [36.0, 24.0, 12.0], [0.0, 0.0, 44.0]),
            ("arm", [85.0, 18.0, 14.0], [50.0, 0.0, 16.0]),
            ("cover", [48.0, 36.0, 10.0], [-50.0, 0.0, 16.0]),
            ("bracket", [28.0, 22.0, 12.0], [0.0, 45.0, 16.0]),
        ] {
            let tris = solid_ingest::assembly::make_box_triangles(dims);
            ascii.push_str(&format!("solid {}\n", name));
            for [a, b, c] in tris {
                ascii.push_str("  facet normal 0 0 1\n    outer loop\n");
                for p in [a, b, c] {
                    ascii.push_str(&format!(
                        "      vertex {:.4} {:.4} {:.4}\n",
                        p[0] + shift[0],
                        p[1] + shift[1],
                        p[2] + shift[2]
                    ));
                }
                ascii.push_str("    endloop\n  endfacet\n");
            }
            ascii.push_str(&format!("endsolid {}\n", name));
        }
        std::fs::write(&synth_stl, ascii).unwrap();

        let mut overrides = HashMap::new();
        overrides.insert("housing".to_string(), "mold".to_string());
        overrides.insert("mount".to_string(), "cnc".to_string());
        overrides.insert("arm".to_string(), "sls_mjf".to_string());
        overrides.insert("cover".to_string(), "sla".to_string());
        overrides.insert("bracket".to_string(), "fdm".to_string());

        let out_dir = tmp.join("pack");
        let rep = export_process_deliverables(&ExportProcessDeliverablesRequest {
            assembly_path: Some(&synth_stl),
            active_assembly: None,
            batch_qty: 200,
            out_dir: Some(&out_dir),
            unit_overrides: Some(&overrides),
            material_id: Some("pc_abs"),
        })
        .expect("export_process_deliverables must succeed");

        assert!(!rep.all_validated);
        let manifest:serde_json::Value=serde_json::from_slice(&std::fs::read(&rep.manifest_path).unwrap()).unwrap();
        assert_eq!(manifest["status"],"draft");
        assert_eq!(manifest["pending_parts"],5);
        assert_eq!(manifest["release_gates"][1]["passed"],false);
        assert_eq!(manifest["release_gates"][7]["passed"],true);
        assert!(release::inventory_matches(&out_dir,&rep.files).unwrap());
        let extra=out_dir.join("old-job.gcode");
        std::fs::write(&extra,b"stale").unwrap();
        assert!(!release::inventory_matches(&out_dir,&rep.files).unwrap());
        std::fs::remove_file(extra).unwrap();
        let path=out_dir.join(&rep.files[0].relative_path);
        let mut original=std::fs::read(&path).unwrap();
        original[0]^=1;
        std::fs::write(&path,original).unwrap();
        assert!(!release::inventory_matches(&out_dir,&rep.files).unwrap());
        assert_eq!(rep.cnc_nc_count, 0, "ADR-24: zero fake .nc files in CNC deliverables");
        assert!(rep.cnc_drawing_pdf_count >= 1);
        assert!(rep.fdm_gcode_count >= 1);
        assert!(rep.mold_asset_count >= 2);
        assert!(rep.sls_3mf_count >= 1);
        assert!(rep.sla_supported_stl_count >= 1);
        assert!(rep.sla_ctb_count >= 1);
        assert!(rep.release_gates_passed < 8);
        assert_eq!(rep.release_gates_total, 8);
        assert!(Path::new(&rep.bom_csv_path).is_file());
        assert!(Path::new(&rep.mold_report_html_path).is_file());
        assert!(Path::new(&rep.cnc_setup_sheet_path).is_file());
        assert!(Path::new(&rep.sla_exposure_spec_path).is_file());
        assert!(Path::new(rep.assembly_guide_pdf_path.as_ref().unwrap()).is_file());
        assert!(Path::new(&rep.manifest_path).is_file());

        let _ = std::fs::remove_dir_all(&tmp);
    }
}
