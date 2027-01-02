//! Offline RP1 manufacturing regression. Keep reference labels out of the
//! geometry-only predictor and never use a proposed mapping as ground truth.
use serde::Deserialize;
use serde_json::{json, Value};
use solid_cli::EngineSession;
use solid_domain::ProcessKind;
use solid_ingest::{
    assembly,
    references::{
        matching::{ComponentIndex, PartIndex},
        Reference, Row,
    },
};
use std::{
    collections::{BTreeMap, BTreeSet},
    path::Path,
};

const PROFILE: &str = include_str!("../../../../../qa/rp1/benchmark.json");
const BATCH: u32 = 200;
const VARIANT: &str = "7DOF 运控头";

/// Run only on a published result. No filename, body region or BOM hints
/// enter the registration search. Keep every ambiguous match for review.
pub(super) fn verify_recovery(
    fixtures: &Path,
    dir: &Path,
    report: &assembly::recovery::Report,
) -> Result<(), String> {
    let profile: Profile = serde_json::from_str(PROFILE).map_err(|e| e.to_string())?;
    let path = dir.join(assembly::recovery::ROBOT);
    if report.source_sha256 != profile.urdf_assets_sha256
        || assembly::source_sha256(&path).map_err(|e| e.to_string())? != report.recovered_sha256
    {
        return Err("RP1 input or recovered assets do not match this run".into());
    }
    let cache = solid_domain::resolve_solidworks_home().join("out/rp1-recovery-check");
    let (_, _, bodies) = assembly::read_cad_geometry(&path, &cache).map_err(|e| e.to_string())?;
    if bodies.len() != report.parts.len() {
        return Err("Body count changed".into());
    }
    let mut index = ComponentIndex::default();
    let mut unresolved = ComponentIndex::default();
    let mut fragments = ComponentIndex::default();
    let mut rigid = Vec::new();
    let mut candidates = ComponentIndex::default();
    let mut structures = ComponentIndex::default();
    let mut supported = ComponentIndex::default();
    let mut joined = ComponentIndex::default();
    let mut structure_count = 0;
    for row in &report.structures {
        let add = |index: &mut ComponentIndex, name: &str, sha: &str| -> Result<(), String> {
            let file = dir.join(name);
            check_file(&file, sha)?;
            let mut mesh =
                assembly::parse_stl_triangles(&std::fs::read(file).map_err(|e| e.to_string())?)
                    .map_err(|e| e.to_string())?;
            report.place_local_mm(&row.target, &mut mesh)?;
            index.add_body(&row.target, row.patch_no, &mesh);
            Ok(())
        };
        if let Some(c) = &row.candidate {
            add(&mut structures, &c.file, &c.sha256)?;
            structure_count += 1;
        }
        if let Some(c) = &row.supported {
            add(&mut supported, &c.file, &c.sha256)?;
        }
        if let Some(c) = &row.joined {
            add(&mut joined, &c.file, &c.sha256)?;
        }
    }
    let mut generated = 0;
    for t in &report.completion.transfers {
        if let Some(h) = &t.reconstruction {
            let file = dir.join(&h.file);
            check_file(&file, &h.sha256)?;
            let mut mesh =
                assembly::parse_stl_triangles(&std::fs::read(file).map_err(|e| e.to_string())?)
                    .map_err(|e| e.to_string())?;
            report.place_local_mm(&t.target, &mut mesh)?;
            candidates.add_body(&t.target, t.patch_no, &mesh);
            generated += 1;
        }
    }
    for (body, record) in bodies.iter().zip(&report.parts) {
        if body.part_id != record.id {
            return Err("Body identity changed".into());
        }
        if record.closed_candidate {
            index.add_body(&record.id, record.component, &body.triangles_mm);
        } else if record.patch_sizes.is_empty() {
            unresolved.add_body(&record.id, record.component, &body.triangles_mm);
        } else {
            let mut start = 0;
            for (i, &n) in record.patch_sizes.iter().enumerate() {
                let end = start + n;
                let patch = body.triangles_mm.get(start..end).ok_or("残片面序错误")?;
                fragments.add_body(&record.id, i + 1, patch);
                start = end;
            }
            if start != body.triangles_mm.len() {
                return Err("残片面数错误".into());
            }
        }
    }
    let mut samples = Vec::new();
    let mut extra = Vec::new();
    for sample in &profile.samples {
        let (relative, sha) = profile
            .files
            .iter()
            .find(|(key, _)| key.rsplit('/').next() == Some(sample.file.as_str()))
            .ok_or("Unpinned STEP")?;
        let file = if fixtures.join("01_Mechanic").is_dir() {
            fixtures.join(relative)
        } else {
            fixtures.join(&sample.file)
        };
        check_file(&file, sha)?;
        let mut session = EngineSession::default();
        let result = session.cad_import_step(&file, 0.10, BATCH, Some(&cache))?;
        let graph = session.assembly.as_ref().ok_or("No STEP assembly")?;
        if result.input_sha256 != *sha
            || result.parts.len() != 1
            || !result.parts[0].brep_valid
            || graph.parts.len() != 1
        {
            return Err(format!("Invalid reference {}", sample.file));
        }
        let mesh = solid_ingest::indexed_mesh::read_part_mm(&graph.parts[0])?;
        let matches = index.suggest(&mesh);
        rigid.push(json!({"file":sample.file,"sha256":sha,
            "closed":index.physical_review(&mesh)?,
            "unresolved":unresolved.physical_review(&mesh)?,
            "fragments":fragments.physical_review(&mesh)?,
            "structures":structures.physical_review(&mesh)?,
            "supported":supported.physical_review(&mesh)?,
            "joined":joined.physical_review(&mesh)?,
            "hypotheses":candidates.physical_review(&mesh)?}));
        extra.push(json!({"file":sample.file,"sha256":sha,"hypotheses":candidates.suggest(&mesh)}));
        samples.push(json!({"file":sample.file,"sha256":sha,"candidates":matches}));
    }
    let physical = json!({"revision":profile.revision,"input":report.source_sha256,
        "recovery":report.recovered_sha256,"review_only":true,"scale":1,"structures_scanned":structure_count,
        "p95_each_mm":0.5,"peak_mm":1.0,"samples":rigid});
    std::fs::write(
        dir.join("rigid-review.json"),
        serde_json::to_vec_pretty(&physical).map_err(|e| e.to_string())?,
    )
    .map_err(|e| e.to_string())?;
    let masked = assembly::recovery::evaluate_masked(report, &bodies)?;
    let supplemental = json!({"revision":profile.revision,"input":report.source_sha256,
        "hypotheses_scanned":generated,"review_only":true,"samples":extra,"masked":masked});
    std::fs::write(
        dir.join("completion-review.json"),
        serde_json::to_vec_pretty(&supplemental).map_err(|e| e.to_string())?,
    )
    .map_err(|e| e.to_string())?;
    let review = json!({
        "revision":profile.revision,"input":report.source_sha256,"recovery":report.recovered_sha256,
        "closed_bodies_scanned":report.closed_candidates,"review_only":true,"samples":samples
    });
    std::fs::write(
        dir.join("step-review.json"),
        serde_json::to_vec_pretty(&review).map_err(|e| e.to_string())?,
    )
    .map_err(|e| e.to_string())
}

#[derive(Deserialize)]
struct Profile {
    revision: String,
    urdf_sha256: String,
    urdf_assets_sha256: String,
    bom_rows_sha256: String,
    review_baseline: ReviewBaseline,
    files: BTreeMap<String, String>,
    units: BTreeMap<String, [u32; 2]>,
    samples: Vec<Sample>,
}

// These observations are for regression detection only. They are never
// submitted to the matcher and do not assert manufacturer-approved links.
#[derive(Deserialize)]
struct ReviewBaseline {
    region_rows: usize,
    geometry_hints: BTreeMap<String, Vec<String>>,
}

#[derive(Deserialize)]
struct Sample {
    file: String,
    code: String,
    kind: String,
    qty_7dof: u32,
    material: String,
    volume_cm3: f64,
    dims_mm: [f64; 3],
}

fn check_file(path: &Path, sha: &str) -> Result<(), String> {
    let (_, digest) = solid_ingest::sha256_file(path).map_err(|e| e.to_string())?;
    if digest != sha {
        return Err(format!("Unexpected revision of {}", path.display()));
    }
    Ok(())
}

fn category(p: ProcessKind) -> &'static str {
    match p {
        ProcessKind::Cnc => "cnc",
        ProcessKind::SlsMjf | ProcessKind::Fdm | ProcessKind::Sla => "3d_print",
        _ => p.as_str(),
    }
}

fn measure(
    file: &Path,
    sha: &str,
    spec: &Sample,
    row: &Row,
    cache: &Path,
    deflection: f64,
    shapes: &ComponentIndex,
) -> Result<Value, String> {
    let mut session = EngineSession::default();
    let report = session.cad_import_step(file, deflection, BATCH, Some(cache))?;
    let graph = session
        .assembly
        .as_ref()
        .ok_or("missing imported assembly")?;
    let ([body], [part]) = (report.parts.as_slice(), graph.parts.as_slice()) else {
        return Err("expected a single solid".into());
    };
    let mut index = PartIndex::default();
    index.add(&part.part_id, &part.display_name);
    if report.input_sha256 != sha
        || body.brep_sha256.as_deref() != Some(sha)
        || !body.brep_valid
        || body
            .seam_correction_mm
            .is_some_and(|mm| !mm.is_finite() || !(0.0..=0.005).contains(&mm))
        || index.exact(row) != [part.part_id.as_str()]
        || (body.volume_cm3 - spec.volume_cm3).abs() > 0.0002
        || (0..3).any(|i| (body.dims_mm[i] - spec.dims_mm[i]).abs() > 0.0002)
    {
        return Err("STEP identity, name or B-Rep changed".into());
    }
    check_file(
        Path::new(body.brep_path.as_deref().ok_or("missing isolated B-Rep")?),
        sha,
    )?;
    let mesh = solid_ingest::indexed_mesh::read_part_mm(part)?;
    let m = assembly::compute_part_metrics(&mesh, &part.part_id, "");
    let error_pct = (m.volume_cm3 / spec.volume_cm3 - 1.).abs() * 100.;
    let max_dim_error = (0..3)
        .map(|i| (m.bbox_size_mm[i] as f64 - spec.dims_mm[i]).abs())
        .fold(0., f64::max);
    if !m.is_watertight
        || !part.metrics.is_watertight
        || m.boundary_edges != 0
        || m.tri_count != body.triangle_count
        || !error_pct.is_finite()
        || error_pct > 2.5
    {
        return Err(format!("mesh check failed, edges {}, volume error {error_pct}%, dimension error {max_dim_error} mm",m.boundary_edges));
    }
    let raw = part.recommended_process;
    let review = row.material_review(raw).unwrap_or(raw);
    let price = part
        .selected_quote()
        .ok_or("no default quote")?
        .unit_cost_cny;
    let review_price = part
        .options
        .iter()
        .find(|q| q.process == review)
        .ok_or("missing review quote")?
        .unit_cost_cny;
    if !price.is_finite()
        || price <= 0.
        || !graph.rollup.unpriced_part_ids.is_empty()
        || (price - graph.rollup.total_unit_cost_cny).abs() > 0.005
        || !review_price.is_finite()
        || review_price <= 0.
    {
        return Err("missing or inconsistent single-part quote".into());
    }
    let mut output = json!({
        "deflection_mm":deflection, "code":spec.code,"name":part.display_name,
        "brep_cm3":body.volume_cm3,"mesh_cm3":m.volume_cm3,"volume_error_pct":error_pct,
        "max_dim_error_mm":max_dim_error,"boundary_edges":m.boundary_edges,
        "brep_dims_mm":body.dims_mm,"mesh_dims_mm":m.bbox_size_mm,
        "seam_correction_upper_mm":body.seam_correction_mm, "occt_version":report.occt_version,
        "extent_within_screen":max_dim_error <= 2.*deflection + 0.001,
        "material":row.material,"official_category":spec.kind,
        "default":raw,"category_match":category(raw)==spec.kind,
        "review":review,"review_category_match":category(review)==spec.kind,
        "default_unit_estimate_cny":price,"review_process_unit_estimate_cny":review_price,
        "price_verified_against_supplier":false
    });
    if output["extent_within_screen"] == false {
        match solid_occt::diagnostic_spans(file, sha) {
            Ok(dims) => {
                let gap = (0..3)
                    .map(|i| (m.bbox_size_mm[i] as f64 - dims[i]).abs())
                    .fold(0., f64::max);
                output["projected_dims_mm"] = json!(dims);
                output["max_projection_gap_mm"] = json!(gap);
            }
            Err(err) => output["projection_error"] = json!(err.to_string()),
        }
    }
    if deflection == 0.10 {
        match solid_occt::inspect_step_for_drawing(file) {
            Ok(i) if i.step_sha256 == sha => {
                output["drawing_source_ok"] = json!(i.valid());
                output["drawing_inspection"] = json!(i);
            }
            Ok(_) => return Err("STEP changed during drawing check".into()),
            Err(e) => output["drawing_inspection_error"] = json!(e),
        }
        output["geometry_candidates"] = json!(shapes.suggest(&mesh));
    }
    if spec.kind == "3d_print" && deflection == 0.35 {
        let id = part.part_id.clone();
        let rep = session.fab_slice_beads(
            Some(&id),
            None,
            0.2,
            0.4,
            20.,
            "gyroid",
            2,
            true,
            Some(&cache.join("slice").join(&spec.code)),
        )?;
        check_file(Path::new(&rep.beads_path), &rep.beads_sha256)?;
        check_file(Path::new(&rep.gcode_3mf_path), &rep.gcode_3mf_sha256)?;
        if rep.layer_count == 0 || rep.total_moves == 0 || !(rep.filament_g > 0.) {
            return Err("empty print preview".into());
        }
        output["slice"] =
            json!({"layers":rep.layer_count, "filament_g":rep.filament_g, "moves":rep.total_moves});
    }
    Ok(output)
}

/// A round-trippable worksheet. The only binding column is intentionally
/// blank. Keep explanations and candidate IDs out of that column.
fn write_crosswalk(path: &Path, rows: &[Value], measurements: &[Value]) -> Result<(), String> {
    use solid_deliver::xlsx::{
        write_xlsx_with_widths,
        CellValue::{Number, Text},
        SheetSpec,
    };
    let headers = [
        "料号",
        "零件名称",
        "材料",
        "单机数量",
        "工艺大类",
        "URDF Link",
        "核对状态",
        "备注",
        "部位候选",
        "来源行",
    ];
    let mut table = vec![headers.map(|s| Text(s.into())).to_vec()];
    for row in rows {
        let value = |key: &str| row[key].as_str().unwrap_or_default().to_owned();
        let regions = row["region_candidates"]
            .as_array()
            .ok_or("missing candidate list")?
            .iter()
            .filter_map(Value::as_str)
            .collect::<Vec<_>>()
            .join("、");
        let fine = measurements
            .iter()
            .find(|m| m["code"] == row["code"] && m["deflection_mm"] == 0.10);
        let hints = fine
            .and_then(|m| m["geometry_candidates"].as_array())
            .into_iter()
            .flatten()
            .map(|hit| {
                format!(
                    "{} 第 {} 块 · 配准 P95 {:.3} mm",
                    hit["visual"].as_str().unwrap_or_default(),
                    hit["component"],
                    hit["registration"]["p95_mm"].as_f64().unwrap_or(f64::NAN)
                )
            })
            .collect::<Vec<_>>()
            .join("、");
        let state = if !hints.is_empty() {
            "几何候选待核对"
        } else if !regions.is_empty() {
            "部位候选待核对"
        } else {
            "未匹配"
        };
        table.push(vec![
            Text(value("code")),
            Text(value("name")),
            Text(value("material")),
            Number(row["units"].as_f64().ok_or("missing units")?),
            Text(
                if row["family"] == "CNC" {
                    "CNC"
                } else {
                    "3D 打印"
                }
                .into(),
            ),
            Text(String::new()),
            Text(state.into()),
            Text(hints),
            Text(regions),
            Text(value("origin")),
        ]);
    }
    write_xlsx_with_widths(
        path,
        &[SheetSpec {
            name: VARIANT.into(),
            rows: table,
        }],
        &[18, 36, 20, 12, 14, 34, 22, 60, 65, 24],
    )?;
    let imported = Reference::collect(path)?;
    if imported.rows.len() != rows.len()
        || imported.rows.iter().zip(rows).any(|(r, source)| {
            !r.urdf_link.is_empty()
                || source["code"] != r.name
                || source["name"] != r.description
                || source["material"] != r.material
                || source["units"] != json!(r.quantity)
        })
    {
        return Err("Generated workbook did not round-trip".into());
    }
    Ok(())
}

pub(super) fn run(fixtures: &Path, urdf: &Path) -> Result<(), String> {
    let profile: Profile = serde_json::from_str(PROFILE).map_err(|e| e.to_string())?;
    let mut assets = BTreeMap::new();
    let checkout = fixtures.join("01_Mechanic").is_dir();
    for (relative, sha) in &profile.files {
        let name = relative.rsplit('/').next().ok_or("missing filename")?;
        let path = fixtures.join(if checkout { relative.as_str() } else { name });
        check_file(&path, sha)?;
        if assets.insert(name, (path, sha)).is_some() {
            return Err("duplicate manufacturing filename".into());
        }
    }
    check_file(urdf, &profile.urdf_sha256)?;
    let assembly_sha = assembly::source_sha256(urdf).map_err(|e| e.to_string())?;
    if assembly_sha != profile.urdf_assets_sha256 {
        return Err("URDF mesh inputs changed".into());
    }
    let cache = solid_domain::resolve_solidworks_home().join("out/rp1-check");
    let (_, _, parts) = assembly::read_cad_geometry(urdf, &cache).map_err(|e| e.to_string())?;
    if parts.len() != 69 {
        return Err(format!("unexpected URDF visual count {}", parts.len()));
    }
    let mut links = PartIndex::default();
    for p in &parts {
        links.add(&p.part_id, &p.display_name);
    }
    let mut rows = BTreeMap::new();
    let mut crosswalk = vec![];
    let mut totals = BTreeMap::new();
    let mut bom_table = String::new();
    for (i, family) in ["CNC", "3D_Print"].iter().enumerate() {
        let read = |suffix: &str| {
            let name = format!("RP1_{family}_{suffix}.xlsx");
            let (path, _) = assets
                .get(name.as_str())
                .ok_or_else(|| format!("missing {name}"))?;
            Reference::collect(path)
        };
        let cmf = read("CMF_Specification")?;
        let bom = read("BOM")?;
        if cmf.rows.len() != [75, 20][i] || bom.rows.len() != [103, 37][i] {
            return Err(format!("{family} workbook row count changed"));
        }
        for (variant, expected) in &profile.units {
            let total = bom
                .rows
                .iter()
                .try_fold(0u32, |s, r| s.checked_add(r.units(Some(variant))?))
                .ok_or_else(|| format!("missing units for {variant}"))?;
            if total != expected[i] {
                return Err(format!("{family} {variant} got {total} units"));
            }
            totals.insert(format!("{family} {variant}"), total);
        }
        for row in bom.rows {
            bom_table.push_str(&format!(
                "{}\t{}\t{}\t{}\t{}\n",
                row.name,
                row.description,
                row.material,
                row.units(Some("5DOF 运控头")).ok_or("missing 5DOF units")?,
                row.units(Some(VARIANT)).ok_or("missing 7DOF units")?
            ));
            if row.units(Some(VARIANT)) == Some(0) {
                continue;
            }
            crosswalk.push(
                json!({"code":row.name,"name":row.description,"origin":row.origin,
                "units":row.units(Some(VARIANT)), "material":row.material, "family":family,
                "exact":links.exact(&row),"region_candidates":links.candidates(&row)}),
            );
            if rows.insert(row.name.clone(), (i, row)).is_some() {
                return Err("duplicate part number".into());
            }
        }
    }
    if rows.len() != 136 {
        return Err("variant part count changed".into());
    }
    let table_path = cache.join("bom_rows.tsv");
    std::fs::create_dir_all(&cache).map_err(|e| e.to_string())?;
    solid_domain::storage::atomic_write(&table_path, bom_table.as_bytes())
        .map_err(|e| e.to_string())?;
    check_file(&table_path, &profile.bom_rows_sha256)?;
    let possible: BTreeSet<_> = profile
        .samples
        .iter()
        .filter_map(|s| rows.get(&s.code))
        .flat_map(|(_, row)| links.candidates(row))
        .collect();
    let mut shapes = ComponentIndex::default();
    for p in parts {
        if possible.contains(&p.part_id) {
            shapes.add(&p.part_id, &p.triangles_mm);
        }
    }
    let mut measurements = vec![];
    let mut failures = vec![];
    let mut codes = BTreeSet::new();
    for spec in &profile.samples {
        let (i, row) = rows
            .get(&spec.code)
            .ok_or_else(|| format!("missing {}", spec.code))?;
        if !codes.insert(&spec.code)
            || spec.kind != ["cnc", "3d_print"][*i]
            || row.material != spec.material
            || row.units(Some(VARIANT)) != Some(spec.qty_7dof)
        {
            return Err(format!("BOM mismatch for {}", spec.code));
        }
        let (file, sha) = assets
            .get(spec.file.as_str())
            .ok_or("missing STEP digest")?;
        for deflection in [0.35, 0.10] {
            match measure(file, sha, spec, row, &cache, deflection, &shapes) {
                Ok(m) => measurements.push(m),
                Err(e) => failures.push(format!("{} at {deflection} mm: {e}", spec.code)),
            }
        }
    }
    let defaults: Vec<_> = measurements
        .iter()
        .filter(|m| m["deflection_mm"] == 0.35)
        .collect();
    let agreement = defaults
        .iter()
        .filter(|m| m["category_match"] == true)
        .count();
    let reviewed = defaults
        .iter()
        .filter(|m| m["review_category_match"] == true)
        .count();
    let sliced = defaults.iter().filter(|m| m.get("slice").is_some()).count();
    let region_rows = crosswalk
        .iter()
        .filter(|r| {
            r["region_candidates"]
                .as_array()
                .is_some_and(|c| !c.is_empty())
        })
        .count();
    let exact_rows = crosswalk
        .iter()
        .filter(|r| r["exact"].as_array().is_some_and(|c| !c.is_empty()))
        .count();
    let mut hints: BTreeMap<String, Vec<String>> = BTreeMap::new();
    for m in &measurements {
        if let Some(items) = m["geometry_candidates"].as_array() {
            for hit in items {
                hints
                    .entry(m["code"].as_str().ok_or("missing sample code")?.into())
                    .or_default()
                    .push(hit["visual"].as_str().ok_or("missing visual")?.into());
            }
        }
    }
    if region_rows != profile.review_baseline.region_rows
        || exact_rows != 0
        || hints != profile.review_baseline.geometry_hints
    {
        failures.push("URDF comparison changed, review candidates".into());
    }
    let dimensions_for_review: Vec<_> = measurements
        .iter()
        .filter(|m| m["extent_within_screen"] == false)
        .map(|m| {
            json!({
                "code":m["code"], "deflection_mm":m["deflection_mm"],
                "max_dim_error_mm":m["max_dim_error_mm"]
            })
        })
        .collect();
    if !dimensions_for_review.is_empty() {
        failures.push(format!(
            "Mesh extent outside regression screen on {} sample(s)",
            dimensions_for_review.len()
        ));
    }
    if codes.len() != 6 || agreement < 3 || reviewed < 6 || sliced != 3 {
        failures.push("process review or slicing regressed".to_owned());
    }
    let drawing_checks = measurements
        .iter()
        .filter(|m| m.get("drawing_source_ok").is_some())
        .count();
    let drawing_accepted = measurements
        .iter()
        .filter(|m| m["drawing_source_ok"] == true)
        .count();
    if drawing_checks != 6 {
        failures.push("Missing drawing inspection(s)".into());
    }
    let workbook = cache.join("RP1_7DOF_Review.xlsx");
    if let Err(err) = write_crosswalk(&workbook, &crosswalk, &measurements) {
        failures.push(format!("Review workbook: {err}"));
    }
    let report = json!({"revision":profile.revision,"variant":VARIANT,"batch":BATCH,
        "review_workbook":workbook,
        "drawing_checks":drawing_checks,"drawing_accepted":drawing_accepted,
        "region_rows":region_rows,"exact_rows":exact_rows,"geometry_hints":hints,
        "assembly_sha256":assembly_sha, "registration_scope":possible, "dimensions_for_review":dimensions_for_review,
        "totals":totals,"geometry_only_matches":agreement,"material_review_matches":reviewed,
        "sliced":sliced,"measurements":measurements,"urdf_comparison":crosswalk,"failures":failures});
    println!(
        "{}",
        serde_json::to_string_pretty(&report).map_err(|e| e.to_string())?
    );
    if failures.is_empty() {
        Ok(())
    } else {
        Err(failures.join("\n"))
    }
}
