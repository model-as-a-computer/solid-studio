//! Deterministic leave-one-body-out check for the offline benchmark.
//! Use only after freezing the unmodified assembly. No masked mesh is saved.
use super::*;
use crate::assembly::RawPartMesh;
use serde_json::{json, Value};

fn mask(mesh: &[Triangle]) -> Option<([usize; 2], Vec<Triangle>)> {
    let (first, large) = mesh
        .iter()
        .enumerate()
        .max_by(|a, b| area(a.1).total_cmp(&area(b.1)))?;
    let (second, _) = mesh
        .iter()
        .enumerate()
        .filter(|(i, t)| *i != first && t.iter().filter(|p| large.contains(p)).count() == 2)
        .max_by(|a, b| area(a.1).total_cmp(&area(b.1)))?;
    let patch = mesh
        .iter()
        .enumerate()
        .filter_map(|(i, t)| (i != first && i != second).then_some(*t))
        .collect();
    Some(([first, second], patch))
}

/// Withhold two large adjacent facets, then test the same search, completion
/// and interference checks in world mm. The target is excluded by ID from
/// both reference search and collision queries. Its original axial features
/// are intentionally withheld as they might describe the removed faces.
pub fn evaluate_masked(report: &Report, bodies: &[RawPartMesh]) -> Result<Value, String> {
    if report.parts.len() != bodies.len() {
        return Err("遮挡测试成员数量不同".into());
    }
    let mut solids = Vec::new();
    for (p, b) in report.parts.iter().zip(bodies) {
        if p.id != b.part_id {
            return Err("遮挡测试成员身份不同".into());
        }
        if p.closed_candidate {
            let mesh = as_mesh(&b.triangles_mm);
            solids.push((
                p.id.clone(),
                p.link.clone(),
                solid_geometry::bounds(&mesh)?,
                mesh,
            ));
        }
    }
    // Each offline worker has its own lazy reference trees. Publish in input
    // order regardless of scheduling, with no predictions shared across rows.
    let workers = std::thread::available_parallelism()
        .map_or(1, |n| n.get().min(4))
        .min(solids.iter().filter(|s| s.3.len() >= 500).count().max(1));
    let cursor = std::sync::atomic::AtomicUsize::new(0);
    let run = || evaluate_rows(report, &solids, &cursor);
    let mut entries = std::thread::scope(|pool| -> Result<Vec<_>, String> {
        let jobs: Vec<_> = (1..workers).map(|_| pool.spawn(&run)).collect();
        let mut all = run()?;
        for task in jobs {
            all.extend(task.join().map_err(|_| "遮挡复测线程异常")??);
        }
        Ok(all)
    })?;
    entries.sort_by_key(|e| e.0);
    let rows: Vec<_> = entries.into_iter().map(|e| e.1).collect();
    let retrieved = rows.iter().filter(|r| r.get("donor").is_some()).count();
    let verified = rows.iter().filter(|r| r.get("vs_intact").is_some()).count();
    let reconstructed = verified
        + rows
            .iter()
            .filter(|r| r.get("vs_intact_error").is_some())
            .count();
    Ok(
        json!({"eligible":rows.len(),"retrieved":retrieved,"reconstructed":reconstructed,
        "verified":verified,"limit_mm":repair::DEFAULT_PRECISION_MM,"rows":rows}),
    )
}

fn evaluate_rows(
    report: &Report,
    solids: &[Solid],
    cursor: &std::sync::atomic::AtomicUsize,
) -> Result<Vec<(usize, Value)>, String> {
    let library = Catalog::new(&report.parts, &report.links, &report.joints, solids)?;
    let eligible: Vec<_> = library.donors.iter().filter(|d| d.2.len() >= 500).collect();
    let mut rows = Vec::new();
    let mut stats = Search::default();
    loop {
        let index = cursor.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let Some(&(name, link, mesh, _, _)) = eligible.get(index) else {
            break;
        };
        let (hidden, patch) = mask(mesh).ok_or("找不到相邻三角面")?;
        let mut row = json!({"target":name,"hidden_zero_based":hidden,"input_faces":patch.len()});
        let query = Observation {
            id: name,
            link_id: link,
            patch_no: 1,
            start: 0,
            patch: &patch,
            local: &patch,
            frame: Mat4::identity(),
        };
        if let Some((t, bytes)) = library.find(query, &[], &mut stats)? {
            if t.donor == **name {
                return Err("遮挡测试引用了目标自身".into());
            }
            row["donor"] = json!(t.donor);
            row["method"] = json!(t.method());
            if let Some(d) = &t.decision {
                row["decision"] = json!(d);
            }
            if let Some(data) = bytes {
                let stored = as_mesh(&crate::assembly::parse_stl_triangles(&data).map_err(err)?);
                if !stored.starts_with(&patch) {
                    return Err("遮挡测试原面改变".into());
                }
                match repair::verify_surface_deviation(mesh, &stored, repair::DEFAULT_PRECISION_MM)
                {
                    Ok(d) => {
                        row["vs_intact"] = json!(d);
                    }
                    Err(e) => row["vs_intact_error"] = json!(e),
                }
            } else {
                row["withheld"] = json!(t.reason);
            }
        } else {
            row["withheld"] = json!("没有匹配");
        }
        rows.push((index, row));
        if (index + 1) % 20 == 0 {
            eprintln!("遮挡复测样本 {} / {} 完成", index + 1, eligible.len());
        }
    }
    Ok(rows)
}
