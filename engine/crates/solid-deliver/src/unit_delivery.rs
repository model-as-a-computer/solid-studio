//! ADR-15 Downstream Manufacturing Delivery Packaged Strictly by Atomic / Manufacturing Units.
//!
//! Every selected member gets a checked copy of its placed mesh.
//! A failed solid check anywhere in the assembly limits the entire export
//! to inspection files. This older API has no signed release revision.

use crate::fab_beads::{slice_part_to_sbd1_beads, FabSliceRequest};
use crate::process_deliverables::ExportProcessDeliverablesRequest;
use crate::publication::Publication;
use crate::step::write_faceted_brep_step;
use solid_domain::{
    AssemblyGraph, AtomicUnitsDeliveryReport, PartNode, ProcessKind, UnitDeliverableFile,
    UnitDeliverablePackage,
};
use solid_ingest::assembly::{compute_part_metrics, export_sm3d_v2_mm};
use solid_ingest::indexed_mesh::read_part_mm;
use solid_ingest::sha256_file;
use std::collections::{HashMap, HashSet};
use std::path::Path;

/// Export downstream manufacturing deliverables strictly grouped by `ManufacturingUnit`.
pub fn export_deliverables_by_atomic_units(
    assembly: &AssemblyGraph,
    out_dir: &Path,
    unit_ids_filter: Option<&[String]>,
) -> Result<AtomicUnitsDeliveryReport, String> {
    let destination = out_dir;
    let publication = Publication::begin(
        &ExportProcessDeliverablesRequest {
            assembly_path: None,
            active_assembly: Some(assembly),
            batch_qty: assembly.batch_qty,
            out_dir: Some(destination),
            unit_overrides: None,
            material_id: None,
        },
        None,
    )?;
    let out_dir = &publication.stage;
    let mut checked = assembly.clone();
    let selected = unit_ids_filter.unwrap_or_default();
    if unit_ids_filter.is_some() && selected.is_empty() {
        return Err("Specify a nonempty selection or omit unit_ids".into());
    }
    if selected.iter().collect::<HashSet<_>>().len() != selected.len()
        || selected
            .iter()
            .any(|id| !checked.units.iter().any(|u| u.unit_id == *id))
    {
        return Err("Unknown or duplicate manufacturing unit selection".into());
    }
    let requested: HashSet<_> = checked
        .units
        .iter()
        .filter(|u| selected.is_empty() || selected.contains(&u.unit_id))
        .flat_map(|u| u.part_ids.iter().cloned())
        .collect();
    crate::release::bind_assignments(&mut checked, None, None)?;
    let mut invalid = Vec::new();
    for p in &mut checked.parts {
        if p.metrics.mesh_sha256.is_none() {
            return Err(format!("Reload {} to verify the component mesh", p.part_id));
        }
        let triangles = read_part_mm(p)?;
        let measured = compute_part_metrics(&triangles, &p.part_id, &p.source_mesh_path);
        if p.assigned_process != ProcessKind::StandardHardware
            && (!measured.is_watertight || measured.volume_cm3 <= 0.)
        {
            invalid.push(p.part_id.clone());
        }
        p.metrics = measured;
    }
    let assembly = &checked;
    let part_map: HashMap<_, _> = assembly.parts.iter().map(|p| (&p.part_id, p)).collect();
    let status = if invalid.is_empty() {
        "draft"
    } else {
        "inspection_only"
    };
    let mut slugs = HashSet::new();
    let mut packages: Vec<UnitDeliverablePackage> = Vec::new();
    let mut total_files = 0usize;

    for unit in &assembly.units {
        if !unit.part_ids.iter().any(|id| requested.contains(id)) {
            continue;
        }
        let slug = sanitize_slug(&unit.unit_id);
        if !slugs.insert(slug.clone()) {
            return Err(format!("Ambiguous output directory for {}", unit.unit_id));
        }
        let udir = out_dir.join(&slug);
        std::fs::create_dir(&udir).map_err(|e| e.to_string())?;
        let unit_parts: Vec<&PartNode> = unit
            .part_ids
            .iter()
            .map(|id| part_map.get(id).copied().ok_or("Missing unit member"))
            .collect::<Result<_, _>>()?;
        let mut files = Vec::new();
        let mut geometry = Vec::new();
        let mut snapshots = Vec::new();
        let mut solids = Vec::new();
        for (index, part) in unit_parts.iter().enumerate() {
            let mesh = read_part_mm(part)?;
            let file = udir.join(format!("component_{index:04}.meshbin"));
            export_sm3d_v2_mm(&mesh, &file).map_err(|e| e.to_string())?;
            let entry = record_file(out_dir, &file, "placed_mesh_mm")?;
            let m = &part.metrics;
            geometry.push(serde_json::json!({
                "part_id":part.part_id, "path":entry.rel_path, "sha256":entry.sha256,
                "is_watertight":m.is_watertight, "unpaired_or_inconsistent_edges":m.boundary_edges,
                "triangles":m.tri_count, "volume_cm3":(m.volume_cm3>0.).then_some(m.volume_cm3),
                "decision_state":part.decision_state,
            }));
            files.push(entry);
            snapshots.push(file);
            if invalid.is_empty() && matches!(unit.process, ProcessKind::Mold | ProcessKind::Cnc) {
                solids.push((part.part_id.clone(), mesh));
            }
        }
        let review = udir.join("inspection.json");
        let info = serde_json::json!({
            "status":status, "unit_id":unit.unit_id, "parts":geometry,
            "invalid_solid_ids":invalid, "source_sha256":publication.digest,
        });
        atomic_write(
            &review,
            &serde_json::to_vec_pretty(&info).map_err(|e| e.to_string())?,
        )?;
        files.push(record_file(out_dir, &review, "inspection")?);
        match unit.process {
            _ if !invalid.is_empty() => {}
            ProcessKind::Mold => {
                let step_path = udir.join(format!("{}_mold_cavity.step", slug));
                write_faceted_brep_step(
                    &step_path,
                    &unit.display_name,
                    "Draft mold unit faceted geometry",
                    &solids,
                )?;
                files.push(record_file(out_dir, &step_path, "step_ap242")?);
                let mut md = format!(
                    "# Mold Unit Delivery — {} (`{}`)\n\n\
                     - **Assembly**: `{}` (Batch `N = {}`)\n\
                     - **Indivisible Atomic Unit**: `{}`\n\
                     - **Parts Included**: {}\n\
                     - **Estimated Tooling**: ¥{:.2} | **Unit Amortized Cost**: ¥{:.2}\n\n\
                     | Part ID | Dimensions (mm) | Volume (cm³) | Surface (cm²) | Thin Shell | Recommended Shrinkage |\n\
                     |---|---|---:|---:|---|---|\n",
                    unit.display_name,
                    unit.unit_id,
                    assembly.assembly_name,
                    assembly.batch_qty,
                    unit.locked_indivisible,
                    unit_parts.len(),
                    unit.tooling_cost_cny,
                    unit.unit_cost_cny
                );
                for p in &unit_parts {
                    md.push_str(&format!(
                        "| `{}` | {:.1}×{:.1}×{:.1} | {:.2} | {:.1} | {} | 0.55% (PC/ABS) |\n",
                        p.part_id,
                        p.metrics.bbox_size_mm[0],
                        p.metrics.bbox_size_mm[1],
                        p.metrics.bbox_size_mm[2],
                        p.metrics.volume_cm3,
                        p.metrics.surface_area_cm2,
                        p.metrics.is_thin_shell
                    ));
                }
                let md_path = udir.join("moldflow_unit_spec.md");
                atomic_write(&md_path, md.as_bytes())?;
                files.push(record_file(out_dir, &md_path, "moldflow_spec")?);
            }
            ProcessKind::Cnc => {
                let step_path = udir.join(format!("{}_cnc_6061.step", slug));
                write_faceted_brep_step(
                    &step_path,
                    &unit.display_name,
                    "Draft CNC unit faceted geometry",
                    &solids,
                )?;
                files.push(record_file(out_dir, &step_path, "step_ap242")?);
                let card = serde_json::json!({
                    "unit_id": unit.unit_id,
                    "material": "Al 6061-T6",
                    "general_tolerance": "ISO 2768-mK",
                    "critical_bore_tolerance": "H7 (+0.015 / -0.000 mm)",
                    "surface_finish_ra_um": 1.6,
                    "batch_qty": assembly.batch_qty,
                    "unit_cost_cny": unit.unit_cost_cny,
                    "parts": unit_parts.iter().map(|p| serde_json::json!({
                        "part_id": p.part_id,
                        "bbox_mm": p.metrics.bbox_size_mm,
                        "volume_cm3": p.metrics.volume_cm3,
                        "design_mesh_sha256": p.metrics.mesh_sha256,
                    })).collect::<Vec<_>>()
                });
                let card_path = udir.join("cnc_tolerance_card.json");
                atomic_write(
                    &card_path,
                    &serde_json::to_vec_pretty(&card).map_err(|e| e.to_string())?,
                )?;
                files.push(record_file(out_dir, &card_path, "cnc_tolerance_card")?);
            }
            ProcessKind::SlsMjf => {
                let layout = serde_json::json!({
                    "unit_id": unit.unit_id,
                    "material": "PA12-GF (Glass-Filled Nylon Sintering)",
                    "tolerance_mm": 0.15,
                    "isotropic_strength_factor": 0.92,
                    "powder_escape_min_hole_mm": 3.0,
                    "batch_qty": assembly.batch_qty,
                    "unit_cost_cny": unit.unit_cost_cny,
                    "parts": unit_parts.iter().map(|p| serde_json::json!({
                        "part_id": p.part_id,
                        "bbox_mm": p.metrics.bbox_size_mm,
                        "volume_cm3": p.metrics.volume_cm3,
                    })).collect::<Vec<_>>()
                });
                let layout_path = udir.join("sls_mjf_nesting_spec.json");
                atomic_write(
                    &layout_path,
                    &serde_json::to_vec_pretty(&layout).map_err(|e| e.to_string())?,
                )?;
                files.push(record_file(out_dir, &layout_path, "sls_mjf_spec")?);
            }
            ProcessKind::Fdm => {
                let mut slice_summaries = Vec::new();
                let mut stems = HashSet::new();
                for (p, mesh_src) in unit_parts.iter().zip(&snapshots) {
                    if !stems.insert(sanitize_slug(&p.part_id)) {
                        return Err(format!("Ambiguous toolpath file for {}", p.part_id));
                    }
                    let mut rep = slice_part_to_sbd1_beads(&FabSliceRequest {
                        part_id: &p.part_id,
                        input_mesh_path: mesh_src,
                        out_dir: &udir,
                        layer_height_mm: 0.20,
                        nozzle_mm: 0.40,
                        infill_pct: 20.0,
                        infill_pattern: "gyroid",
                        wall_loops: 2,
                        support_enabled: true,
                    })?;
                    for (path, kind) in [
                        (&mut rep.beads_path, "sbd1_beads"),
                        (&mut rep.gcode_path, "gcode"),
                        (&mut rep.gcode_3mf_path, "gcode_3mf"),
                    ] {
                        let file = record_file(out_dir, Path::new(path), kind)?;
                        *path = file.rel_path.clone();
                        files.push(file);
                    }
                    slice_summaries.push(rep);
                }
                let summary_path = udir.join("fdm_unit_slice_manifest.json");
                let summary_json = serde_json::json!({
                    "unit_id": unit.unit_id,
                    "slicer_engine": "makepad-fab-slicer+toolpath+gcode",
                    "part_count": unit_parts.len(),
                    "sliced_parts": slice_summaries,
                });
                atomic_write(
                    &summary_path,
                    &serde_json::to_vec_pretty(&summary_json).map_err(|e| e.to_string())?,
                )?;
                files.push(record_file(out_dir, &summary_path, "fdm_manifest")?);
            }
            ProcessKind::Sla => {
                let layout = serde_json::json!({
                    "unit_id": unit.unit_id,
                    "resin": "Engineering Tough Gray (405 nm)",
                    "layer_height_mm": 0.05,
                    "post_cure_min": 20,
                    "batch_qty": assembly.batch_qty,
                    "unit_cost_cny": unit.unit_cost_cny,
                    "parts": unit_parts.iter().map(|p| serde_json::json!({
                        "part_id": p.part_id,
                        "bbox_mm": p.metrics.bbox_size_mm,
                        "volume_cm3": p.metrics.volume_cm3,
                        "overhang_ratio": p.metrics.overhang_ratio,
                        "tilt_deg": 35.0,
                    })).collect::<Vec<_>>()
                });
                let layout_path = udir.join("sla_resin_plate_layout.json");
                atomic_write(
                    &layout_path,
                    &serde_json::to_vec_pretty(&layout).map_err(|e| e.to_string())?,
                )?;
                files.push(record_file(out_dir, &layout_path, "sla_layout")?);
            }
            ProcessKind::StandardHardware => {
                let mut csv = String::from(
                    "part_id,display_name,bbox_mm,volume_cm3,qty_per_unit,batch_total_qty,est_unit_cost_cny,sourcing_note\n",
                );
                for p in &unit_parts {
                    let cost = p.selected_quote().map(|q| q.unit_cost_cny).unwrap_or(0.5);
                    csv.push_str(&format!(
                        "{},{},{:.1}x{:.1}x{:.1},{:.3},1,{},{:.2},Draft purchase candidate - specification required\n",
                        p.part_id,
                        p.display_name.replace(',', " "),
                        p.metrics.bbox_size_mm[0],
                        p.metrics.bbox_size_mm[1],
                        p.metrics.bbox_size_mm[2],
                        p.metrics.volume_cm3,
                        assembly.batch_qty,
                        cost
                    ));
                }
                let csv_path = udir.join("standard_hardware_bom.csv");
                atomic_write(&csv_path, csv.as_bytes())?;
                files.push(record_file(out_dir, &csv_path, "hardware_bom_csv")?);
            }
        }

        total_files += files.len();
        packages.push(UnitDeliverablePackage {
            unit_id: unit.unit_id.clone(),
            unit_slug: slug.clone(),
            display_name: unit.display_name.clone(),
            process: unit.process,
            locked_indivisible: unit.locked_indivisible,
            part_ids: unit.part_ids.clone(),
            dir_path: destination.join(&slug).display().to_string(),
            files,
        });
    }

    if packages.is_empty() {
        return Err("Select at least one nonempty unit".into());
    }
    let manifest_path = out_dir.join("units_manifest.json");
    let mut report = AtomicUnitsDeliveryReport {
        schema_version: "2.1".to_string(),
        assembly_name: assembly.assembly_name.clone(),
        out_dir: destination.display().to_string(),
        manifest_path: destination
            .join("units_manifest.json")
            .display()
            .to_string(),
        manifest_sha256: String::new(),
        source_sha256: publication.digest.clone(),
        status: status.into(),
        invalid_solid_ids: invalid,
        total_units: packages.len(),
        total_files,
        units: packages,
    };

    let manifest_bytes = serde_json::to_vec_pretty(&report).map_err(|e| e.to_string())?;
    atomic_write(&manifest_path, &manifest_bytes)?;
    report.manifest_sha256 = sha256_file(&manifest_path).map_err(|e| e.to_string())?.1;
    publication.publish()?;
    Ok(report)
}

fn record_file(root: &Path, path: &Path, kind: &str) -> Result<UnitDeliverableFile, String> {
    let (size_bytes, sha256) = sha256_file(path).map_err(|e| e.to_string())?;
    let rel_path = path
        .strip_prefix(root)
        .unwrap_or(path)
        .to_string_lossy()
        .replace('\\', "/");
    Ok(UnitDeliverableFile {
        rel_path,
        kind: kind.to_string(),
        size_bytes,
        sha256,
    })
}

fn sanitize_slug(s: &str) -> String {
    let out: String = s
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || c == '_' || c == '-' {
                c.to_ascii_lowercase()
            } else {
                '_'
            }
        })
        .collect();
    if out.is_empty() {
        "unit".to_string()
    } else {
        out
    }
}

fn atomic_write(target: &Path, bytes: &[u8]) -> Result<(), String> {
    let fname = target
        .file_name()
        .map(|s| s.to_string_lossy().to_string())
        .unwrap_or_else(|| "out.bin".to_string());
    let tmp = target.with_file_name(format!(".{}.tmp", fname));
    std::fs::write(&tmp, bytes).map_err(|e| format!("write {}: {e}", tmp.display()))?;
    std::fs::rename(&tmp, target).map_err(|e| {
        let _ = std::fs::remove_file(&tmp);
        format!("rename {}: {e}", target.display())
    })
}
