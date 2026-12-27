//! Join one Studio revision to the active assembly and audit the emitted bytes.
//! This module never infers approval from the existence of an output file.
use serde::{Deserialize, Serialize};
use solid_domain::{
    AssemblyGraph, DecisionState, ManufacturingUnit, PartNode, ProcessDeliverableFile, ProcessKind,
};
use solid_ingest::sha256_file;
use std::collections::{HashMap, HashSet};
use std::path::Path;

#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct SliceProfile {
    pub layer_height_mm: f32,
    pub nozzle_mm: f32,
    pub infill_pct: f32,
    pub infill_pattern: String,
    pub wall_loops: usize,
    pub support_enabled: bool,
    pub filament: String,
}

impl Default for SliceProfile {
    fn default() -> Self {
        Self {
            layer_height_mm: 0.2,
            nozzle_mm: 0.4,
            infill_pct: 20.0,
            infill_pattern: "gyroid".into(),
            wall_loops: 2,
            support_enabled: true,
            filament: "PETG".into(),
        }
    }
}

#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct Unit {
    pub id: String,
    pub label: String,
    pub locked: bool,
    pub members: Vec<String>,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct Revision {
    pub revision: String,
    pub source_sha256: String,
    pub committed: Vec<String>,
    pub units: Vec<Unit>,
    pub fdm: SliceProfile,
    pub powder: String,
    pub load_kg: f64,
    pub settings: serde_json::Value,
}

pub fn powder_grade<'a>(rev: Option<&'a Revision>, id: &str) -> &'a str {
    rev.map_or("PA12-GF", |r| {
        r.settings["powder_materials"][id].as_str().unwrap_or(&r.powder)
    })
}

/// A single locked group cannot describe different manufacturing processes.
/// Split unlocked mixed groups into explicit process rows for procurement.
pub fn bind_assignments(
    asm: &mut AssemblyGraph,
    assignments: Option<&HashMap<String, String>>,
    revision: Option<&Revision>,
) -> Result<(), String> {
    let ids: HashSet<_> = asm.parts.iter().map(|p| p.part_id.clone()).collect();
    if ids.len() != asm.parts.len() || ids.is_empty() {
        return Err("Part IDs must be unique and nonempty".into());
    }
    if let Some(rev) = revision {
        if rev.revision.len() != 64
            || !rev.revision.bytes().all(|b| b.is_ascii_hexdigit())
            || solid_ingest::assembly::source_sha256(Path::new(&asm.source_path))
                .map_err(|e| e.to_string())?
                != rev.source_sha256
        {
            return Err("Source or revision does not match the loaded assembly".into());
        }
        if assignments.is_none_or(|a| a.len() != ids.len() || !ids.iter().all(|id| a.contains_key(id))) {
            return Err("A release needs exactly one assignment per part".into());
        }
        let committed: HashSet<_> = rev.committed.iter().cloned().collect();
        if !committed.is_subset(&ids) || committed.len() != rev.committed.len() {
            return Err("Invalid confirmation set".into());
        }
        if let Some(grades) = rev.settings.get("powder_materials") {
            let map = grades
                .as_object()
                .ok_or("Powder settings must be keyed by member")?;
            if map
                .iter()
                .any(|(id, v)| !ids.contains(id) || !matches!(v.as_str(), Some("PA12-GF" | "PA12")))
            {
                return Err("Unsupported powder grade or unknown member".into());
            }
        }
        if !matches!(rev.powder.as_str(), "PA12-GF" | "PA12")
            || !matches!(rev.fdm.filament.as_str(), "PETG-CF" | "PLA+" | "PA12-CF" | "PETG")
            || !(0.08..=0.40).contains(&rev.fdm.layer_height_mm)
            || !(0.20..=0.80).contains(&rev.fdm.nozzle_mm)
            || !(0.0..=100.0).contains(&rev.fdm.infill_pct)
            || !(1..=6).contains(&rev.fdm.wall_loops)
            || !(f64::from(0.01_f32)..=50.0).contains(&rev.load_kg)
        {
            return Err("Unsupported material or out-of-range process setting".into());
        }
        for p in &mut asm.parts {
            p.decision_state = if committed.contains(&p.part_id) {
                DecisionState::Committed
            } else {
                DecisionState::Pending
            };
        }
    }
    if let Some(overrides) = assignments {
        for key in overrides.keys() {
            if !ids.contains(key) && !asm.units.iter().any(|u| u.unit_id == *key) {
                return Err(format!("Unknown part or unit: {key}"));
            }
        }
        for part in &mut asm.parts {
            let by_id = overrides.get(&part.part_id);
            let by_unit = if revision.is_some() {
                None
            } else {
                overrides.get(&part.unit_id)
            };
            if by_id.is_some() && by_unit.is_some() && by_id != by_unit {
                return Err(format!("Inconsistent overrides for {}", part.part_id));
            }
            if let Some(value) = by_id.or(by_unit) {
                let process =
                    ProcessKind::from_str_loose(value).ok_or_else(|| format!("Unknown process: {value}"))?;
                // An assignment alone is not a release signature.
                if revision.is_none() && part.assigned_process != process {
                    part.decision_state = DecisionState::Pending;
                }
                part.assigned_process = process;
                part.refresh_colors();
            }
        }
    }
    let input: Vec<Unit> = if let Some(rev) = revision {
        rev.units.clone()
    } else {
        asm.units
            .iter()
            .map(|u| Unit {
                id: u.unit_id.clone(),
                label: u.display_name.clone(),
                locked: u.locked_indivisible,
                members: u.part_ids.clone(),
            })
            .collect()
    };
    let mut seen = HashSet::new();
    let mut unit_ids = HashSet::new();
    let mut units = Vec::new();
    for unit in input {
        if unit.id.is_empty() || unit.members.is_empty() {
            return Err("Empty manufacturing unit".into());
        }
        let mut groups = std::collections::BTreeMap::new();
        for id in &unit.members {
            let part = asm
                .parts
                .iter()
                .find(|p| p.part_id == *id)
                .ok_or("Unresolved member")?;
            if !seen.insert(id.clone()) {
                return Err("A part belongs to multiple manufacturing units".into());
            }
            let grade = if part.assigned_process == ProcessKind::SlsMjf {
                powder_grade(revision, id)
            } else {
                ""
            };
            groups
                .entry((part.assigned_process.as_str(), grade))
                .or_insert_with(Vec::new)
                .push(id.clone());
        }
        let split = groups.len() > 1;
        if split && unit.locked {
            return Err(format!("Cannot split locked unit {}", unit.id));
        }
        for ((name, grade), members) in groups {
            let uid = if split && !grade.is_empty() {
                format!("{}-{name}-{grade}", unit.id)
            } else if split {
                format!("{}-{name}", unit.id)
            } else {
                unit.id.clone()
            };
            if !unit_ids.insert(uid.clone()) {
                return Err("Duplicate unit ID".into());
            }
            for part in &mut asm.parts {
                if members.contains(&part.part_id) {
                    part.unit_id = uid.clone();
                }
            }
            units.push(ManufacturingUnit {
                unit_id: uid,
                display_name: unit.label.clone(),
                locked_indivisible: unit.locked,
                process: ProcessKind::from_str_loose(name).ok_or("Invalid unit process")?,
                committed_count: 0,
                total_count: members.len(),
                part_ids: members,
                unit_cost_cny: 0.0,
                tooling_cost_cny: 0.0,
                deliverable_label: String::new(),
                deliverable_ready: false,
            });
        }
    }
    if seen != ids {
        return Err("Missing members in manufacturing units".into());
    }
    asm.units = units;
    if let Some(rev) = revision {
        apply_geometry(asm, rev)?;
        if let Some(value) = rev.settings.get("step_matches") {
            let links: solid_ingest::linked_step::Links =
                serde_json::from_value(value.clone()).map_err(|e| e.to_string())?;
            for (id, link) in links {
                let p = asm
                    .parts
                    .iter_mut()
                    .find(|p| p.part_id == id)
                    .ok_or("Unknown STEP reference")?;
                let mesh = solid_occt::dfm_mesh::read_triangles_mm(Path::new(&p.meshbin_path))?;
                let design = mesh
                    .iter()
                    .map(|t| t.map(|x| x.map(|v| v as f32)))
                    .collect::<Vec<_>>();
                let file = link.cached()?;
                p.source_mesh_path = file.to_string_lossy().into_owned();
                if !matches!(p.assigned_process, ProcessKind::Mold | ProcessKind::Cnc)
                    || solid_geometry::dfm::digest(&design) != link.design_sha256
                    || !valid_component_step(&file, p)
                {
                    return Err(format!("{} · Linked STEP does not match the approved part", id));
                }
            }
        }
    }
    let specs=revision.map(|r| solid_domain::procurement::read(&r.settings))
        .transpose()?.unwrap_or_default();
    solid_domain::procurement::validate(&specs,|id|asm.parts.iter().any(|p|p.part_id==id && p.is_purchased()))?;
    for p in &asm.parts {
        if p.is_purchased() && (!p.metrics.is_tiny_hardware || !p.metrics.is_watertight) {
            return Err(format!("Invalid purchase candidate {}",p.part_id));
        }
    }
    asm.recompute_rollup();
    Ok(())
}

pub(crate) fn apply_geometry(asm: &mut AssemblyGraph, rev: &Revision) -> Result<(), String> {
    use solid_ingest::assembly::{compute_part_metrics, export_sm3d_v2_mm, quote_part_options};
    use solid_moldflow::bvh_undercut::load_tri_mesh_mm;
    let value = &rev.settings["geometry_changes"];
    if value.is_null() {
        return Ok(());
    }
    let changes: std::collections::BTreeMap<String, solid_geometry::Changes> =
        serde_json::from_value(value.clone()).map_err(|e| format!("Invalid geometry changes: {e}"))?;
    if changes.is_empty() {
        return Ok(());
    }
    let dir = std::env::temp_dir()
        .join(format!("solid-replay-{}", std::process::id()))
        .join(&rev.revision);
    std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    for (i, (id, steps)) in changes.into_iter().enumerate() {
        let p = asm
            .parts
            .iter_mut()
            .find(|p| p.part_id == id)
            .ok_or("Unknown edited component")?;
        if steps
            .allowance
            .as_ref()
            .is_some_and(|plan| plan.process != p.assigned_process.as_str())
        {
            return Err(format!(
                "Datum compensation for {id} was measured for a different process"
            ));
        }
        let changes_mesh = steps.allowance.is_some()
            || !steps.offsets.is_empty()
            || !steps.walls.is_empty()
            || steps.adaptation.as_ref().is_some_and(|a| a.recipe.changes_mesh());
        if !changes_mesh
            && steps.adaptation.is_none()
            && steps.zones.is_empty()
            && steps.finished_zones.is_empty()
        {
            continue;
        }
        let original = solid_moldflow::bvh_undercut::load_part_mesh(p)?;
        let input = original
            .tris
            .iter()
            .map(|t| t.map(|a| a.map(|x| x as f32)))
            .collect();
        let edited = solid_geometry::replay(input, &steps)?;
        if !changes_mesh {
            continue;
        }
        let tris = edited
            .iter()
            .map(|t| t.map(|a| a.map(f64::from)))
            .collect::<Vec<_>>();
        let file = dir.join(format!(
            "part-{i}-{}.meshbin",
            solid_geometry::dfm::digest(&edited)
        ));
        export_sm3d_v2_mm(&tris, &file).map_err(|e| e.to_string())?;
        if load_tri_mesh_mm(&file)?.tris != tris {
            return Err(format!("Round-trip geometry mismatch for {id}"));
        }
        p.meshbin_path = file.to_string_lossy().into_owned();
        p.source_mesh_path = p.meshbin_path.clone();
        p.metrics = compute_part_metrics(&tris, &id, &p.source_mesh_path);
        (p.recommended_process, p.options) = quote_part_options(&p.metrics, asm.batch_qty);
    }
    for i in 0..3 {
        asm.bbox_min_mm[i] = asm
            .parts
            .iter()
            .map(|p| p.metrics.bbox_min_mm[i])
            .fold(f32::INFINITY, f32::min);
        asm.bbox_max_mm[i] = asm
            .parts
            .iter()
            .map(|p| p.metrics.bbox_max_mm[i])
            .fold(f32::NEG_INFINITY, f32::max);
    }
    Ok(())
}

pub fn inventory_matches(root: &Path, files: &[ProcessDeliverableFile]) -> Result<bool, String> {
    fn scan(dir: &Path, set: &mut HashSet<std::path::PathBuf>) -> Result<(), String> {
        for e in std::fs::read_dir(dir).map_err(|e| e.to_string())? {
            let item = e.map_err(|e| e.to_string())?;
            let ty = item.file_type().map_err(|e| e.to_string())?;
            if ty.is_dir() {
                scan(&item.path(), set)?;
            } else if ty.is_file() {
                set.insert(item.path());
            } else {
                return Err(format!("Cannot index {}", item.path().display()));
            }
        }
        Ok(())
    }
    let mut disk = HashSet::new();
    scan(root, &mut disk)?;
    disk.remove(&root.join("manifest.json"));
    if files.is_empty() || files.len() != disk.len() {
        return Ok(false);
    }
    for f in files {
        let path = root.join(&f.relative_path);
        if !disk.remove(&path) || f.size_bytes == 0 {
            return Ok(false);
        }
        let (size, hash) = sha256_file(&path).map_err(|e| e.to_string())?;
        if hash != f.sha256 || size != f.size_bytes {
            return Ok(false);
        }
    }
    Ok(disk.is_empty())
}

/// Compare DRAW's independent, non-triangulated measurements and the
/// existing converter. Its JSON rounds distances and cm³ to four places.
pub fn agree_with_kernel(file: &Path, readback: Option<&solid_geometry::draw::Inspection>) -> bool {
    let Some(body) = readback.filter(|report| report.valid()) else {
        return false;
    };
    let Ok(v) = solid_occt::inspect_step_brep(file) else {
        return false;
    };
    v.brep_valid
        && v.solid_count == body.solids
        && v.shell_count == body.shells
        && v.edge_count == body.edges
        && v.face_count == body.faces
        && (v.volume_cm3 * 1000. - body.volume_mm3).abs() <= 0.051_f64.max(body.volume_mm3 * 0.0001)
        && (v.surface_area_cm2 * 100. - body.surface_mm2).abs() <= 0.006_f64.max(body.surface_mm2 * 0.0001)
        && (0..3).all(|i| {
            (v.bbox_min_mm[i] - body.minimum_mm[i]).abs() <= 0.001
                && (v.bbox_max_mm[i] - body.maximum_mm[i]).abs() <= 0.001
        })
        && solid_ingest::sha256_file(file).is_ok_and(|(_, digest)| body.step_sha256 == digest)
}

pub fn valid_component_step(file: &Path, part: &PartNode) -> bool {
    let Ok(v) = solid_occt::inspect_step_brep(file) else {
        return false;
    };
    if !v.brep_valid || v.solid_count != 1 || v.volume_cm3 <= 0. || v.face_count == 0 || v.edge_count == 0 {
        return false;
    }
    // For a curved B-Rep, compare exact properties with the isolated source,
    // then compare its decoded triangles with the approved (tessellated) mesh.
    let native = Path::new(&part.source_mesh_path);
    if native
        .extension()
        .and_then(|e| e.to_str())
        .is_some_and(|e| e.eq_ignore_ascii_case("step") || e.eq_ignore_ascii_case("stp"))
    {
        let Ok(src) = solid_occt::inspect_step_brep(native) else {
            return false;
        };
        if !src.brep_valid
            || src.solid_count != 1
            || src.face_count != v.face_count
            || src.edge_count != v.edge_count
            || (v.volume_cm3 - src.volume_cm3).abs() > 0.0001
            || src.bbox_min_mm != v.bbox_min_mm
            || src.bbox_max_mm != v.bbox_max_mm
        {
            return false;
        }
    } else if (v.volume_cm3 - part.metrics.volume_cm3).abs() > (part.metrics.volume_cm3 * 0.001).max(0.0001)
        || (0..3).any(|i| {
            (v.bbox_min_mm[i] - part.metrics.bbox_min_mm[i] as f64).abs() > 0.01
                || (v.bbox_max_mm[i] - part.metrics.bbox_max_mm[i] as f64).abs() > 0.01
        })
    {
        return false;
    }
    let Ok(approved) = solid_occt::dfm_mesh::read_triangles_mm(Path::new(&part.meshbin_path)) else {
        return false;
    };
    same_step_surfaces(file, &approved)
}

/// Decode the STEP into model coordinates before comparing its whole boundary.
pub fn same_step_surfaces(file: &Path, approved: &[[[f64; 3]; 3]]) -> bool {
    let Some(bin) = solid_occt::locate_occt_cli() else {
        return false;
    };
    solid_geometry::step::matches_boundary(
        &bin,
        file,
        &std::env::temp_dir().join("solid-step-verification"),
        approved,
    )
    .unwrap_or(false)
}

/// The drawing and A4 guide inspect the finished geometry. A compensation
/// already present in that mesh cannot be a second operation on the same part.
pub fn finished_datums(report: &mut solid_domain::DatumLockAndOffsetReport, edits: &serde_json::Value) {
    let adjusted = |id: &str| !edits[id]["allowance"].is_null();
    report
        .cross_process_offsets
        .retain(|r| r.part_a != r.part_b || !adjusted(&r.part_a));
    report.proposed_corrections.retain(|id, _| !adjusted(id));
    for d in report.locked_datums.iter_mut().filter(|d| adjusted(&d.part_id)) {
        if let Some(mm) = d.nominal_diameter_mm {
            d.iso_fit_class = format!("digital diameter {mm:.3} mm");
            d.heat_set_insert_spec = None;
            d.pre_bore_diameter_mm = None;
        }
    }
    report.offset_rule_count = report.cross_process_offsets.len();
    report.heat_set_insert_count = report
        .locked_datums
        .iter()
        .filter(|d| d.heat_set_insert_spec.is_some())
        .count();
    report.summary_zh = format!(
        "交付网格复测 · {} 处特征 · {} 项接口或余量待核对",
        report.locked_datums.len(),
        report.offset_rule_count
    );
}

/// Recheck the actual package at queue time. The UI's earlier result cannot
/// authorize a file that was edited or replaced after publication.
pub fn verify_job(
    manifest: &Path,
    sha: &str,
    revision: &str,
    job: &Path,
    profile: &str,
) -> Result<String, String> {
    Ok(checked_plate(manifest, sha, revision, job, profile)?.digest)
}

pub(crate) struct ReviewedPlate {
    pub(crate) digest: String,
    pub(crate) setup: solid_fab::printer_link::VirtualSetup,
    pub(crate) print: solid_fab::printer_link::PrintJob,
    pub(crate) profile: SliceProfile,
    pub(crate) layers: u32,
}

pub(crate) fn checked_plate(
    manifest: &Path,
    sha: &str,
    revision: &str,
    job: &Path,
    profile: &str,
) -> Result<ReviewedPlate, String> {
    use sha2::Digest;

    let bytes = std::fs::read(manifest).map_err(|e| e.to_string())?;
    if manifest.file_name().and_then(|n| n.to_str()) != Some("manifest.json")
        || format!("{:x}", sha2::Sha256::digest(&bytes)) != sha
    {
        return Err("Manifest identity mismatch".into());
    }
    let root = manifest.parent().ok_or("Missing package")?;
    let m: serde_json::Value = serde_json::from_slice(&bytes).map_err(|e| e.to_string())?;
    let gates = m["release_gates"].as_array().ok_or("Missing gates")?;
    if revision.len() != 64
        || m["revision"] != revision
        || m["all_validated"] != true
        || m["status"] != "validated"
        || m["pending_parts"] != 0
        || gates.len() != 8
        || gates
            .iter()
            .enumerate()
            .any(|(i, g)| g["id"] != format!("G{}", i + 1) || g["passed"] != true)
    {
        return Err("Only a matching verified package can enter the Studio queue".into());
    }
    let files: Vec<ProcessDeliverableFile> =
        serde_json::from_value(m["files"].clone()).map_err(|e| e.to_string())?;
    if !inventory_matches(root, &files)? || !files.iter().all(|f| f.validated) {
        return Err("Package files changed after validation".into());
    }
    // Only released FDM plates have a checked device profile. A supported
    // STL is a reference surface. It has no exposure or internal drain data.
    if profile != "bambu_x1c" || m["inputs"]["settings"]["printer"] != "BambuX1C" {
        return Err("Requested device does not match a released plate profile".into());
    }
    let member = |format: &str, path: &Path| {
        files
            .iter()
            .find(|f| f.category == "fdm" && f.format == format && root.join(&f.relative_path) == path)
    };
    let code = member("GCODE", job).ok_or("Print file missing from approved plate")?;
    let plate_path = job.with_extension("gcode.3mf");
    let plate = member("GCODE_3MF", &plate_path).ok_or("Matching 3MF is missing")?;
    let data = std::fs::read(&plate_path).map_err(|e| e.to_string())?;
    if format!("{:x}", sha2::Sha256::digest(&data)) != plate.sha256 {
        return Err("Plate changed during validation".into());
    }
    let fdm: SliceProfile = serde_json::from_value(m["inputs"]["fdm"].clone()).map_err(|e| e.to_string())?;
    let name = job
        .file_stem()
        .and_then(|v| v.to_str())
        .ok_or("Invalid print name")?;
    let (setup, print) =
        solid_fab::check_virtual_package(data, name, &fdm.filament, fdm.nozzle_mm, fdm.layer_height_mm)?;
    let program = solid_fab::printer_link::package_gcode(&setup.model, print.job.bytes())?;
    if format!("{:x}", sha2::Sha256::digest(&program)) != code.sha256 {
        return Err("Queued G-code differs from approved 3MF".into());
    }
    let read = crate::printer_dispatch::inspect_gcode_file(job)?;
    if !read.fits([256.; 3])
        || read.layers == 0
        || sha256_file(job).map_err(|e| e.to_string())?.1 != code.sha256
    {
        return Err("Plate no longer matches the measured build envelope".into());
    }
    let sbd = job.with_extension("sbd");
    let proof = member("SBD1", &sbd).ok_or("Missing approved path")?;
    let bytes = std::fs::read(sbd).map_err(|e| e.to_string())?;
    if format!("{:x}", sha2::Sha256::digest(&bytes)) != proof.sha256
        || bytes.len() < 48
        || &bytes[0..4] != b"SBD1"
        || bytes[4..8] != 1_u32.to_le_bytes()
        || bytes[8..12] != read.layers.to_le_bytes()
        || !bytes[48..].chunks_exact(40).any(|s| {
            s[37] == 0
                && matches!(s[36], 0 | 1 | 2 | 5)
                && s[32..34] == [0, 0]
                && (f32::from_le_bytes(s[20..24].try_into().unwrap()) - fdm.layer_height_mm).abs() < 0.001
        })
    {
        return Err("No model extrusion on the approved first layer".into());
    }
    Ok(ReviewedPlate {
        digest: code.sha256.clone(),
        setup,
        print,
        profile: fdm,
        layers: read.layers,
    })
}

/// Pricing inputs are quoted base piece and tooling costs (separate from the
/// solver's material estimates). Store those inputs in the package for audit.
pub fn quoted_price(
    rates: &serde_json::Value,
    part: &str,
    process: ProcessKind,
    batch: u32,
) -> Option<(f64, f64)> {
    let r = rates.get(part)?.get(process.as_str())?;
    let piece = r[0].as_f64()?;
    let tool = r[1].as_f64()?;
    if !(0.0..=1e9).contains(&piece) || !(0.0..=1e12).contains(&tool) {
        return None;
    }
    let quantity = batch as f64;
    let count = if process == ProcessKind::Mold {
        let capacity = match rates[part].get("mold_capacity") {
            None => 0,
            Some(value) => u32::try_from(value.as_u64()?).ok().filter(|n| *n > 0)?,
        };
        solid_domain::mold_inputs::sets(capacity, quantity)
    } else {
        1.
    };
    Some(solid_geometry::machining::quote(
        process == ProcessKind::Mold,
        piece,
        tool * count,
        quantity,
    ))
}
/// Recompute the cost from the freshly sliced machine job before publishing.
pub(crate) fn check_print_quote(
    rates: &serde_json::Value,
    p: &PartNode,
    usage: solid_geometry::printing::Usage,
) -> Result<(), String> {
    let q = &rates[&p.part_id][p.assigned_process.as_str()];
    let price = usage.base_cny(p.metrics.surface_area_cm2);
    if !usage.valid() || q[0].as_f64().is_none_or(|v| (v - price).abs() > 1e-6) || q[1].as_f64() != Some(0.) {
        return Err(format!(
            "{} · Confirmed price differs from the sliced print job",
            p.part_id
        ));
    }
    Ok(())
}

pub fn apply_quotes(asm: &mut AssemblyGraph, rates: &serde_json::Value) -> Result<(), String> {
    if rates.is_null() {
        return Ok(());
    }
    for p in &mut asm.parts {
        if quoted_price(rates, &p.part_id, p.assigned_process, asm.batch_qty).is_none() {
            return Err(format!(
                "Missing quote for {} / {}",
                p.part_id,
                p.assigned_process.as_str()
            ));
        }
        for q in &mut p.options {
            if let Some((piece, tool)) = quoted_price(rates, &p.part_id, q.process, asm.batch_qty) {
                q.unit_cost_cny = piece;
                q.tooling_cost_cny = tool;
            }
        }
    }
    asm.recompute_rollup();
    Ok(())
}

/// Independently read the emitted machine job, rather than testing for a ZIP
/// signature or a single travel command. File sizes can be large, so hash the
/// embedded G-code through a reader without buffering another copy.
pub fn verify_fdm(
    part: &PartNode,
    slug: &str,
    profile: &SliceProfile,
    r: &solid_domain::FabSliceBeadsReport,
    deg: u16,
) -> Result<String, String> {
    verify_plate(part.metrics.bbox_size_mm.map(f64::from), slug, profile, r, deg)
}

pub(crate) fn verify_plate(
    mut span: [f64; 3],
    slug: &str,
    profile: &SliceProfile,
    r: &solid_domain::FabSliceBeadsReport,
    deg: u16,
) -> Result<String, String> {
    use sha2::{Digest, Sha256};
    use std::io::{Read, Seek};
    fn metadata<R: Read + Seek>(
        zip: &mut zip::ZipArchive<R>,
        path: &str,
    ) -> Result<serde_json::Value, String> {
        let file = zip.by_name(path).map_err(|e| e.to_string())?;
        serde_json::from_reader(file.take(4 * 1024 * 1024)).map_err(|e| format!("Invalid {path}: {e}"))
    }
    let gc = Path::new(&r.gcode_path);
    let plate = Path::new(&r.gcode_3mf_path);
    let sbd = Path::new(&r.beads_path);
    if sha256_file(plate).map_err(|e| e.to_string())?.1 != r.gcode_3mf_sha256
        || sha256_file(sbd).map_err(|e| e.to_string())?.1 != r.beads_sha256
    {
        return Err("Toolpath or archive changed during validation".into());
    }
    let mut file = std::fs::File::open(sbd).map_err(|e| e.to_string())?;
    let mut header = [0u8; 48];
    file.read_exact(&mut header).map_err(|e| e.to_string())?;
    let word = |i: usize| u32::from_le_bytes(header[i..i + 4].try_into().unwrap());
    if !header.starts_with(b"SBD1")
        || word(4) != 1
        || word(8) != r.layer_count
        || word(12) != r.total_moves
        || word(16) != profile.layer_height_mm.to_bits()
        || word(20) != profile.nozzle_mm.to_bits()
        || r.beads_size_bytes != 48 + 40 * r.total_moves as u64
        || r.layer_count == 0
        || r.total_moves == 0
    {
        return Err("Invalid preview stream or layer settings".into());
    }
    let mut zip = zip::ZipArchive::new(std::fs::File::open(plate).map_err(|e| e.to_string())?)
        .map_err(|e| e.to_string())?;
    if zip.file_names().collect::<HashSet<_>>().len() != zip.len() {
        return Err("Ambiguous archive entries".into());
    }
    let cfg = metadata(&mut zip, "Metadata/project_settings.config")?;
    let m = metadata(&mut zip, "Metadata/plate_1.json")?;
    let preset = solid_fab::filament(&profile.filament)?;
    for (k, expected) in [
        ("printer_model", "Bambu Lab X1 Carbon".into()),
        ("printer_variant", format!("{:.2}", profile.nozzle_mm)),
        ("filament_cost", preset.price_per_kg.to_string()),
        ("filament_settings_id", profile.filament.clone()),
        ("filament_type", profile.filament.clone()),
        ("filament_density", preset.density.into()),
        ("nozzle_temperature", preset.hotend.into()),
        ("textured_plate_temp", preset.bed.into()),
        ("nozzle_temperature_range_low", preset.hotend.into()),
        ("nozzle_temperature_range_high", preset.hotend.into()),
        ("nozzle_diameter", format!("{:.2}", profile.nozzle_mm)),
        ("layer_height", format!("{:.2}", profile.layer_height_mm)),
        (
            "initial_layer_print_height",
            format!("{:.2}", profile.layer_height_mm),
        ),
        ("wall_loops", profile.wall_loops.to_string()),
        ("sparse_infill_density", format!("{:.0}%", profile.infill_pct)),
        ("sparse_infill_pattern", profile.infill_pattern.clone()),
        (
            "enable_support",
            if profile.support_enabled { "1" } else { "0" }.into(),
        ),
    ] {
        let actual = cfg[k].as_str().or_else(|| cfg[k].get(0)?.as_str());
        if actual != Some(&expected) {
            return Err(format!("{k} expected {expected}, archived {}", cfg[k]));
        }
    }
    let gc_hash = sha256_file(gc).map_err(|e| e.to_string())?;
    let mut packaged = zip.by_name("Metadata/plate_1.gcode").map_err(|e| e.to_string())?;
    let mut sha = Sha256::new();
    if packaged.size() != gc_hash.0
        || std::io::copy(&mut packaged, &mut sha).map_err(|e| e.to_string())? != gc_hash.0
        || format!("{:x}", sha.finalize()) != gc_hash.1
    {
        return Err("Machine code differs from archived plate".into());
    }
    let read = crate::printer_dispatch::inspect_gcode_file(gc)?;
    if !read.fits([256.; 3])
        || read.layers != r.layer_count
        || (read.minutes - r.print_time_min).abs() > 0.15
        || (read.grams - r.filament_g).abs() > 0.02
    {
        return Err(format!("Build volume or telemetry mismatch, measured {read:?}"));
    }
    let objects = m["bbox_objects"].as_array().ok_or("Missing plate objects")?;
    let [object] = objects.as_slice() else {
        return Err("Expected one object per plate".into());
    };
    if object["name"] != slug
        || !object["layer_height"]
            .as_f64()
            .is_some_and(|v| (v - r.layer_height_mm as f64).abs() < 0.001)
        || !m["nozzle_diameter"]
            .as_f64()
            .is_some_and(|v| (v - r.nozzle_mm as f64).abs() < 0.001)
    {
        return Err(format!("Plate object {slug} or profile mismatch"));
    }
    let axis = solid_fab::vertical_axis(span, deg)?;
    span.swap(axis, 2);
    for i in 0..2 {
        let half = span[i] * 0.5;
        for (k, actual, expected) in [
            (i, read.model_lo[i], 128. - half),
            (i + 2, read.model_hi[i], 128. + half),
        ] {
            if !object["bbox"][k]
                .as_f64()
                .is_some_and(|v| (v - expected).abs() < 0.01)
                || (actual - expected).abs() > r.nozzle_mm as f64
                || !(0.0..=256.0).contains(&actual)
            {
                return Err(format!(
                    "Plate axis {i} edge {actual:.3}, expected {expected:.3} mm"
                ));
            }
        }
    }
    if (read.model_hi[2] - span[2]).abs() > r.layer_height_mm as f64 + 0.01 {
        return Err(format!("Model height mismatch: {:.3} mm", read.model_hi[2]));
    }
    let bytes = std::fs::read(plate).map_err(|e| e.to_string())?;
    if format!("{:x}", Sha256::digest(&bytes)) != r.gcode_3mf_sha256 {
        return Err("Plate changed before virtual preflight".into());
    }
    solid_fab::check_virtual_package(
        bytes,
        slug,
        &profile.filament,
        profile.nozzle_mm,
        profile.layer_height_mm,
    )?;
    Ok(format!("{} layers, {} / {:.2} mm nozzle / {:.2} mm layers, {deg} degrees, plate and toolpaths verified, Fab virtual preflight passed",
        read.layers,profile.filament,r.nozzle_mm,r.layer_height_mm))
}

/// Independently reconstruct the shop assumptions before accepting a
/// price. The submitted rates already include combined-tool allocation.
pub(crate) fn check_mold_quote(
    r: &Revision,
    p: &solid_domain::PartNode,
    mat: &solid_domain::MaterialEntry50,
    mold: &solid_domain::mold_inputs::MoldInputs,
    conformal: bool,
    rates: Option<[f64; 2]>,
) -> Result<(), String> {
    use solid_domain::mold_inputs::{base_tool, budget_piece, combined_tool, tool_price, MoldVariant};
    let id = &p.part_id;
    let s = &r.settings;
    if !mold.valid()
        || s["steel"] != serde_json::json!(mold.tool)
        || s["cavities"] != mold.cavities
        || mold.feed.is_some() != rates.is_some()
    {
        return Err(format!("{id} · Tool, cavity or gate settings changed"));
    }
    let variant: MoldVariant = serde_json::from_value(s["mold_methods"][id].clone())
        .map_err(|e| format!("{id} · Missing mold method: {e}"))?;
    if variant == MoldVariant::PassThrough
        && s["geometry_changes"][id]["adaptation"]["recipe"]["through"] != true
    {
        return Err(format!(
            "{id} · No applied pass-through to justify removing the slide allowance"
        ));
    }
    let combined = r
        .units
        .iter()
        .any(|u| u.locked && u.members.len() > 1 && u.members.contains(id));
    let m = &p.metrics;
    let [base, runner] = rates.unwrap_or_else(|| {
        [
            budget_piece(
                m.volume_cm3,
                mat.density_g_cm3 * mat.cost_cny_per_kg * 0.001,
                mold.cavities,
            ),
            0.,
        ]
    });
    let price = tool_price(
        base_tool(m.bbox_size_mm, m.surface_area_cm2),
        mold.tool,
        mold.cavities,
        conformal,
        variant,
    );
    let expected = combined_tool(price, runner, combined);
    let submitted = &s["quotes"][id][ProcessKind::Mold.as_str()];
    if s["quotes"][id]["mold_capacity"] != mold.tool.capacity(mold.cavities)
        || submitted[0].as_f64().is_none_or(|v| (v - base).abs() > 1.1e-6)
        || submitted[1].as_f64().is_none_or(|v| (v - expected).abs() > 1e-6)
    {
        return Err(format!("{id} · Mold tooling or per-piece rate differs from the current study (expected {base:.6}, {expected:.2})"));
    }
    Ok(())
}
