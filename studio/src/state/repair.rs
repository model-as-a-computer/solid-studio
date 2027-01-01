//! Agent-First Native Mesh Diagnostics, Watertight Repair, 3D Measurement & Interference.
//!
//! Single source of truth shared by:
//! - Studio UI (`🔧 一键修复实体` button)
//! - Codex native `dynamicTools` (`studio_repair_geometry`, `studio_measure`)
//! - AGY / Octos `studio-action` directives
//!
//! Every repair pushes an undo snapshot and writes to a hashed cache `.meshbin`
//! so the user's original STL/STEP files are NEVER overwritten on disk.

use super::*;
use crate::cad_loader::{self, TriMesh};
use serde::{Deserialize, Serialize};
use solid_geometry::measure::{self, InterferenceReport, PairMeasurement, PartMeasurement};
use solid_geometry::repair::{
    self, MeshDefectReport, RepairOptions, RepairProcess, RepairStrategy, SurfaceDeviation,
};
use solid_geometry::Triangle;

pub(super) mod kernel;

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct PartRepairEntry {
    pub part_id: String,
    #[serde(default)]
    pub process: Option<RepairProcess>,
    pub method: String,
    pub steps_applied: Vec<String>,
    pub before: MeshDefectReport,
    pub after: MeshDefectReport,
    pub repaired_watertight: bool,
    pub volume_cm3: f64,
    #[serde(default)]
    pub deviation: Option<SurfaceDeviation>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sheet_thickness_mm: Option<f64>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct RepairBatchReport {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub kernel_version: Option<String>,
    pub repaired_count: usize,
    pub attempted_count: usize,
    pub remaining_invalid_solids: usize,
    pub entries: Vec<PartRepairEntry>,
    pub errors: Vec<String>,
}

#[test]
fn repair_mixed_batch_keeps_process_per_part() {
    let mut mesh: Vec<Triangle> = solid_ingest::assembly::make_box_triangles([20.; 3])
        .into_iter().map(|f| f.map(|p| p.map(|x| x as f32))).collect();
    mesh[0].swap(1, 2);
    let dir = std::env::temp_dir().join(format!("solid-mixed-repair-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let file = dir.join("input.meshbin");
    cad_loader::triangles_to_trimesh(&mesh).write_meshbin(&file).unwrap();
    let mut state = StudioState::new();
    state.graph = Some(AssemblyGraph {
        parts: [ProcessKind::Fdm, ProcessKind::Mold, ProcessKind::StandardHardware]
            .into_iter().map(|assigned_process| PartNode {
                part_id: assigned_process.key().into(),
                assigned_process,
                meshbin_path: file.display().to_string(),
                metrics: cad_loader::compute_part_metrics(&mesh, assigned_process.key(), None),
                ..Default::default()
            }).collect(),
        bbox_min_mm: [-10.;3], bbox_max_mm: [10.;3],
        ..Default::default()
    });
    state.repair_development = None;
    let batch = state.repair_with_options(None, RepairOptions::default()).unwrap();
    assert_eq!(batch.attempted_count, 2);
    assert_eq!(batch.repaired_count, 2, "{:?}", batch.errors);
    assert_eq!(batch.entries[0].process, Some(RepairProcess::Fdm));
    assert_eq!(batch.entries[1].process, Some(RepairProcess::Mold));
    assert!(batch.entries.iter().all(|e| e.method == "precision"));
    let purchase = state.repair_parts_geometry(&["StandardHardware".into()], RepairStrategy::Precision).unwrap();
    assert_eq!(purchase.repaired_count, 0);
    assert!(purchase.errors[0].contains("外购"));
}

#[test]
fn repair_routing_respects_specialties_and_discards_stale_results() {
    let mut st = StudioState::new();
    let mut p = PartNode {
        part_id: "probe".into(),
        meshbin_path: "original".into(),
        assigned_process: ProcessKind::Cnc,
        ..Default::default()
    };
    for (base, name, route) in [
        (ProcessKind::Cnc, "sheet_metal", RepairProcess::SheetMetal),
        (ProcessKind::Mold, "vacuum_cast", RepairProcess::VacuumCast),
    ] {
        p.assigned_process = base;
        st.phase4.specialty_assignments.insert(p.part_id.clone(),
            process_prep::SpecialtyProcessAssignment {
                part_id: p.part_id.clone(), process: name.into(), process_label: name.into(),
                material_label: String::new(), unit_cost_cny: 0., tooling_cost_cny: 0.,
                lead_time_days: 0, artifact_path: None,
            });
        assert_eq!(st.repair_process(&p), Some(route));
    }
    p.assigned_process = ProcessKind::StandardHardware;
    assert_eq!(st.repair_process(&p), None);
    p.assigned_process = ProcessKind::Fdm;
    assert_eq!(st.repair_process(&p), Some(RepairProcess::Fdm));
    st.graph = Some(AssemblyGraph { parts: vec![p], ..Default::default() });
    let batch = StagedBatch {
        jobs: vec![("probe".into(), "original".into(), RepairProcess::Mold)],
        version: None, staged: vec![], errors: vec!["probe · 注塑失败".into()],
    };
    let report = st.commit_repairs(1, batch);
    assert!(report.errors[0].contains("工艺或网格已变更"));
    assert!(st.repair_note("probe").is_none());
}

/// Exercise only precision repair, without a worker update or sheet fallback.
#[cfg(test)]
#[test]
fn precision_only_urdf_audit() {
    let Some(source) = std::env::var_os("SOLID_REPAIR_URDF") else { return };
    assert!(std::env::var_os("SOLID_ISOLATED_WORKSPACE").is_some());
    let mut state = StudioState::new();
    state.graph = Some(cad_loader::load_assembly_local(Path::new(&source), 200).unwrap());
    let mut count = 0usize;
    let mut rejected = Vec::new();
    for part in &state.graph.as_ref().unwrap().parts {
        if part.is_purchased() || part.metrics.printable_solid() { continue; }
        let tris = state.read_part_triangles(&part.part_id).unwrap();
        let opts = RepairOptions { strategy: RepairStrategy::Precision, process: state.repair_process(part), ..Default::default() };
        eprintln!("ROUTE {} {:?}", part.part_id, opts.process);
        match repair::repair_mesh(&tris, opts.clone()) {
            Ok(mut result) => {
                repair::recheck_repair(&tris, &opts, &mut result).unwrap();
                assert!(result.after.is_watertight);
                assert!(result.deviation.unwrap().upper_bound_mm <= repair::DEFAULT_PRECISION_MM);
                assert_eq!(result.method, "precision");
                count += 1;
                eprintln!("PASS {}", part.part_id);
            }
            Err(reason) => {
                eprintln!("REJECT {} {reason}", part.part_id);
                rejected.push((part.part_id.clone(), part.meshbin_path.clone(), opts.process.unwrap(), reason));
            }
        }
    }
    for (id, path, process, reason) in rejected {
        let has_witness = repair::deviation_witness(&reason).is_some();
        state.repair_feedback.insert((id.clone(), path, process), reason);
        state.selected_part_id = id;
        if state.toggle_repair_markers().is_ok() {
            let overlay = state.compute_ruler_3d_overlay();
            assert_eq!(overlay.deviation_point.is_some(), has_witness);
            assert!(overlay.repair_points.len() <= 96);
            state.toggle_repair_markers().unwrap();
            assert!(state.selected_repair_markers().is_none());
        } else {
            assert!(!has_witness);
        }
    }
    if let Ok(min) = std::env::var("SOLID_REPAIR_MIN_ACCEPTED") {
        assert!(count >= min.parse::<usize>().unwrap());
    }
    eprintln!("Precision accepted {count}");
}

/// Optional integration fixture. Pass an original URDF to the isolated JIT
/// test runner so the checks cover assembly-space rounding and meshbin I/O.
#[cfg(test)]
#[test]
fn precision_urdf_round_trip() {
    let Some(source) = std::env::var_os("SOLID_REPAIR_URDF") else {
        return;
    };
    assert!(std::env::var_os("SOLID_ISOLATED_WORKSPACE").is_some());
    let graph = cad_loader::load_assembly_local(Path::new(&source), 200).unwrap();
    let mut state = StudioState::new();
    let expected = graph.invalid_solids();
    state.graph = Some(graph);
    let original: Vec<_> = state
        .graph
        .as_ref()
        .unwrap()
        .parts
        .iter()
        .map(|p| (p.part_id.clone(), p.meshbin_path.clone()))
        .collect();
    let mut batches = 0;
    let mut changed = 0;
    let mut reconstructed = 0;
    for thickness in [None, Some(0.02)] {
        if state.graph.as_ref().unwrap().invalid_solids() == 0 {
            break;
        }
        state.start_precision_async(thickness, None).unwrap();
        let start = std::time::Instant::now();
        while state.phase7.job_active {
            state.poll_async_job();
            assert!(start.elapsed().as_secs() < 240, "repair timeout");
            std::thread::sleep(std::time::Duration::from_millis(15));
        }
        let batch = state
            .phase9
            .action_journal
            .iter()
            .rev()
            .find(|e| e.action == "async_repair_all")
            .unwrap();
        let entries: Vec<PartRepairEntry> =
            serde_json::from_value(batch.args["entries"].clone()).unwrap();
        eprintln!("BATCH {:?} {} {}", thickness, entries.len(), batch.summary);
        if thickness.is_some() {
            assert!(
                batch.args["errors"].as_array().unwrap().is_empty(),
                "{:?}",
                batch.args["errors"]
            );
        }
        if !entries.is_empty() {
            batches += 1;
        }
        changed += entries.len();
        for e in entries {
            if e.method == "precision_sheet" {
                reconstructed += 1;
            }
            let d = e.deviation.unwrap();
            assert!(d.upper_bound_mm <= repair::DEFAULT_PRECISION_MM);
            assert_eq!(
                e.after.duplicate_triangles + e.after.degenerate_triangles,
                0
            );
            assert!(
                e.method == "precision"
                    || e.method == "precision_sheet"
                        && thickness.is_some()
                        && e.sheet_thickness_mm == thickness
            );
            eprintln!(
                "OK {} {} shells {} {:.9} mm",
                e.part_id, e.method, e.after.shell_count, d.upper_bound_mm
            );
        }
        for p in &state.graph.as_ref().unwrap().parts {
            if !p.metrics.printable_solid() {
                assert!(state.repair_note(&p.part_id).is_some());
            }
        }
    }
    assert_eq!(changed, expected);
    assert_eq!(state.reconstructed_sheet_count(), reconstructed);
    assert_eq!(state.graph.as_ref().unwrap().invalid_solids(), 0);
    assert_eq!(state.graph.as_ref().unwrap().parts.len(), original.len());
    for part in &state.graph.as_ref().unwrap().parts {
        assert!(part.metrics.printable_solid(), "{}", part.part_id);
        let old = &original
            .iter()
            .find(|(id, _)| id == &part.part_id)
            .unwrap()
            .1;
        if &part.meshbin_path != old {
            let read =
                |path: &str| trimesh_to_triangles(&TriMesh::read_meshbin(Path::new(path)).unwrap());
            let restored = read(&part.meshbin_path);
            assert!(
                !solid_geometry::registration::inspect(&restored)
                    .unwrap()
                    .defects(),
                "{}",
                part.part_id
            );
            repair::verify_surface_deviation(&read(old), &restored, repair::DEFAULT_PRECISION_MM)
                .unwrap();
            assert!(state.repair_note(&part.part_id).is_some());
        }
        let d = state.diagnose_part_mesh(&part.part_id).unwrap();
        assert!(
            d.is_watertight && d.boundary_edges == 0,
            "{} {d:?}",
            part.part_id
        );
    }
    assert_eq!(
        state.repair_all_invalid_solids().unwrap().attempted_count,
        0
    );
    for _ in 0..batches {
        assert!(state.undo_engineering_change());
    }
    assert_eq!(state.graph.as_ref().unwrap().invalid_solids(), expected);
    assert_eq!(state.reconstructed_sheet_count(), 0);
    for (id, path) in original {
        assert_eq!(
            state
                .graph
                .as_ref()
                .unwrap()
                .part_by_id(&id)
                .unwrap()
                .meshbin_path,
            path
        );
    }
    for _ in 0..batches {
        assert!(state.redo_engineering_change());
    }
    assert_eq!(state.reconstructed_sheet_count(), reconstructed);
    assert_eq!(state.graph.as_ref().unwrap().invalid_solids(), 0);
}

pub(crate) struct StagedRepair {
    new_meshbin_path: String,
    new_metrics: crate::model::PartGeometryMetrics,
    entry: PartRepairEntry,
}

pub(crate) struct StagedBatch {
    jobs: Vec<(String, String, RepairProcess)>,
    version: Option<String>,
    staged: Vec<StagedRepair>,
    errors: Vec<String>,
}

/// Both UI and tool batches snapshot the kernel once. Only the UI thread
/// commits the staged cache entries, after checking the current document.
pub(super) fn prepare_batch(
    jobs: &[(String, String, RepairProcess)],
    asm_bbox: ([f32; 3], [f32; 3]),
    opts: &RepairOptions,
    dev: Option<&kernel::Development>,
    cancel: &std::sync::atomic::AtomicBool,
    mut progress: impl FnMut(),
) -> Result<StagedBatch, String> {
    let mut kernel = kernel::Kernel::open(dev.filter(|_| !jobs.is_empty()), cancel)?;
    let mut staged = Vec::with_capacity(jobs.len());
    let mut errors = Vec::new();
    for (pid, path, process) in jobs {
        let mut options = opts.clone();
        options.process = Some(*process);
        let opts = &options;
        if cancel.load(std::sync::atomic::Ordering::Relaxed) {
            return Err("已取消后台修复".into());
        }
        let result = if let Some(mesh) = TriMesh::read_meshbin(Path::new(path)) {
            let tris = trimesh_to_triangles(&mesh);
            kernel
                .run(&tris, opts, cancel)?
                .and_then(|res| stage_repair(pid, path, asm_bbox, opts, res))
        } else {
            Err("无法读取网格缓存".to_owned())
        };
        match result {
            Ok(item) => staged.push(item),
            Err(e) => errors.push(format!("{pid} · {} · {e}", process.label())),
        }
        progress();
    }
    Ok(StagedBatch {
        jobs: jobs.to_vec(),
        version: kernel.version,
        staged,
        errors,
    })
}

fn stage_repair(
    pid: &str,
    source_path: &str,
    asm_bbox: ([f32; 3], [f32; 3]),
    opts: &RepairOptions,
    res: repair::RepairResult,
) -> Result<StagedRepair, String> {
    let path = Path::new(source_path);
    if !res.after.is_watertight {
        return Err(format!(
            "仍有 {} 条异常边，未应用",
            res.after.boundary_edges
        ));
    }
    let new_metrics = cad_loader::compute_part_metrics(&res.triangles, pid, Some(asm_bbox));
    if !new_metrics.printable_solid() {
        return Err("未通过实体检查，未应用".into());
    }
    let digest = solid_geometry::dfm::digest(&res.triangles);
    let sheet_thickness_mm = opts
        .sheet_thickness_mm
        .filter(|_| res.method == "precision_sheet");
    let kind = if sheet_thickness_mm.is_some() {
        "sheet"
    } else {
        "repaired"
    };
    let out_path = path.with_file_name(format!("{pid}_{kind}_{}.meshbin", &digest[..16]));
    if out_path != path {
        cad_loader::triangles_to_trimesh(&res.triangles)
            .write_meshbin(&out_path)
            .map_err(|e| format!("写入修复网格失败：{e}"))?;
    }
    Ok(StagedRepair {
        new_meshbin_path: out_path.display().to_string(),
        entry: PartRepairEntry {
            part_id: pid.to_owned(),
            process: opts.process,
            method: res.method,
            steps_applied: res.steps_applied,
            before: res.before,
            after: res.after,
            repaired_watertight: true,
            volume_cm3: (new_metrics.volume_cm3 * 100.0).round() / 100.0,
            deviation: res.deviation,
            sheet_thickness_mm,
        },
        new_metrics,
    })
}

pub(crate) fn trimesh_to_triangles(mesh: &TriMesh) -> Vec<Triangle> {
    let mut tris = Vec::with_capacity(mesh.indices.len() / 3);
    for tri in mesh.indices.chunks_exact(3) {
        let (Some(&a), Some(&b), Some(&c)) = (
            mesh.positions.get(tri[0] as usize),
            mesh.positions.get(tri[1] as usize),
            mesh.positions.get(tri[2] as usize),
        ) else {
            continue;
        };
        tris.push([a, b, c]);
    }
    tris
}

impl StudioState {
    // The cache name travels with undo and saved workspace snapshots,
    // even when this session's detailed receipts are no longer present.
    fn is_sheet_cache(pid: &str, path: &str) -> bool {
        Path::new(path)
            .file_stem()
            .and_then(|s| s.to_str())
            .and_then(|name| name.strip_prefix(pid))
            .is_some_and(|suffix| suffix.starts_with("_sheet_"))
    }

    pub(crate) fn reconstructed_sheet_count(&self) -> usize {
        self.repaired_meshes
            .iter()
            .filter(|(id, path)| Self::is_sheet_cache(id, path))
            .count()
    }

    pub(crate) fn repair_process(&self, p: &PartNode) -> Option<RepairProcess> {
        let specialty = self.phase4.specialty_assignments.get(&p.part_id).map(|s| s.process.as_str());
        Some(match (p.assigned_process, specialty) {
            (ProcessKind::Cnc, Some("sheet_metal")) => RepairProcess::SheetMetal,
            (ProcessKind::Mold, Some("vacuum_cast")) => RepairProcess::VacuumCast,
            (ProcessKind::Cnc, _) => RepairProcess::Cnc,
            (ProcessKind::Mold, _) => RepairProcess::Mold,
            (ProcessKind::Fdm, _) => RepairProcess::Fdm,
            (ProcessKind::Sla, _) => RepairProcess::Sla,
            (ProcessKind::SlsMjf, _) => RepairProcess::Sls,
            (ProcessKind::StandardHardware, _) => return None,
        })
    }

    pub(crate) fn selected_repair_markers(&self) -> Option<&[[f32; 3]]> {
        let (id, path, points) = self.repair_markers.as_ref()?;
        let part = self.graph.as_ref()?.part_by_id(&self.selected_part_id)?;
        (id == &part.part_id && path == &part.meshbin_path && !part.metrics.printable_solid())
            .then_some(points.as_slice())
    }

    pub(crate) fn toggle_repair_markers(&mut self) -> Result<(), String> {
        if self.selected_repair_markers().is_some() {
            self.repair_markers = None;
            return Ok(());
        }
        let id = &self.selected_part_id;
        let p = self.graph.as_ref().and_then(|g| g.part_by_id(id)).ok_or("请先选中零件")?;
        let points = repair::defect_markers(&self.read_part_triangles(id)?, 96);
        if points.is_empty() && self.repair_note(id).and_then(repair::deviation_witness).is_none() {
            return Err("当前网格未检出异常边".into());
        }
        self.repair_markers = Some((id.clone(), p.meshbin_path.clone(), points));
        Ok(())
    }

    pub(crate) fn repair_note(&self, part_id: &str) -> Option<&str> {
        let part = self.graph.as_ref()?.part_by_id(part_id)?;
        self.repair_feedback
            .get(&(part_id.to_owned(), part.meshbin_path.clone(), self.repair_process(part)?))
            .map(String::as_str)
            .or_else(|| {
                Self::is_sheet_cache(part_id, &part.meshbin_path)
                    .then_some("已做薄片重建，需复核壁厚、体积和壳体连接")
            })
    }

    pub fn read_part_triangles(&self, part_id: &str) -> Result<Vec<Triangle>, String> {
        let g = self.graph.as_ref().ok_or("尚未载入模型")?;
        let part = g
            .part_by_id(part_id)
            .ok_or_else(|| format!("未找到部件：{part_id}"))?;
        let mesh = TriMesh::read_meshbin(Path::new(&part.meshbin_path))
            .ok_or_else(|| format!("无法读取部件网格缓存：{}", part.meshbin_path))?;
        Ok(trimesh_to_triangles(&mesh))
    }

    pub fn diagnose_part_mesh(&self, part_id: &str) -> Result<MeshDefectReport, String> {
        let tris = self.read_part_triangles(part_id)?;
        Ok(repair::diagnose_mesh(&tris))
    }

    pub fn measure_part_geometry(&self, part_id: &str) -> Result<PartMeasurement, String> {
        let tris = self.read_part_triangles(part_id)?;
        Ok(measure::measure_part(part_id, &tris))
    }

    pub fn measure_part_pair_geometry(
        &self,
        part_a: &str,
        part_b: &str,
        tolerance_mm: f32,
    ) -> Result<PairMeasurement, String> {
        let ta = self.read_part_triangles(part_a)?;
        let tb = self.read_part_triangles(part_b)?;
        Ok(measure::measure_pair(
            part_a,
            &ta,
            part_b,
            &tb,
            tolerance_mm,
        ))
    }

    pub fn check_assembly_interference_now(
        &self,
        tolerance_mm: f32,
    ) -> Result<InterferenceReport, String> {
        let g = self.graph.as_ref().ok_or("尚未载入模型")?;
        let mut meshes: Vec<(String, Vec<Triangle>)> = Vec::with_capacity(g.parts.len());
        for p in &g.parts {
            if let Some(m) = TriMesh::read_meshbin(Path::new(&p.meshbin_path)) {
                meshes.push((p.part_id.clone(), trimesh_to_triangles(&m)));
            }
        }
        Ok(measure::check_assembly_interference(&meshes, tolerance_mm))
    }

    /// Measure a part and record a concise UI summary (shared by UI buttons and AI agents).
    pub fn run_part_measure_summary(&mut self, part_id: &str) -> Result<PartMeasurement, String> {
        let m = self.measure_part_geometry(part_id)?;
        let wall_txt = match (m.min_wall_mm, m.median_wall_mm) {
            (Some(mn), Some(md)) => format!(" · 壁厚 {mn:.2}/{md:.2} mm"),
            _ => String::new(),
        };
        let wt = if m.is_watertight {
            "水密"
        } else {
            "非水密"
        };
        let summary = format!(
            "📏 {part_id} · {:.1}×{:.1}×{:.1} mm · {:.1} cm³{wall_txt} · {wt}",
            m.dims_mm[0], m.dims_mm[1], m.dims_mm[2], m.volume_cm3
        );
        self.last_interference_parts.clear();
        self.last_dcad_summary = summary.clone();
        self.push_receipt(summary);
        Ok(m)
    }

    /// Run whole-assembly 3D interference check and highlight colliding parts live in the 3D Metal viewport.
    pub fn run_assembly_interference_highlight(
        &mut self,
        tolerance_mm: f32,
    ) -> Result<InterferenceReport, String> {
        let rep = self.check_assembly_interference_now(tolerance_mm)?;
        self.last_interference_parts.clear();
        for pair in &rep.interfering_pairs {
            self.last_interference_parts.insert(pair.part_a.clone());
            self.last_interference_parts.insert(pair.part_b.clone());
        }
        let hit_n = rep.interfering_pairs.len();
        let summary = if hit_n == 0 {
            format!("✓ 整机碰撞通过 · 已检 {} 对 · 0 处干涉", rep.checked_pairs)
        } else {
            let max_tris: usize = rep
                .interfering_pairs
                .iter()
                .map(|p| p.intersecting_tri_pairs)
                .max()
                .unwrap_or(0);
            if let Some(top) = rep.interfering_pairs.first() {
                self.select_part(&top.part_a);
            }
            format!(
                "💥 发现 {hit_n} 对干涉（{} 件红显 · 峰值 {max_tris} 对相交面）",
                self.last_interference_parts.len()
            )
        };
        self.last_dcad_summary = summary.clone();
        self.push_receipt(summary);
        Ok(rep)
    }

    /// Repair one or more non-watertight parts in place (undoable, non-destructive to source files).
    pub fn repair_parts_geometry(
        &mut self,
        target_ids: &[String],
        strategy: RepairStrategy,
    ) -> Result<RepairBatchReport, String> {
        self.repair_with_options(
            (!target_ids.is_empty()).then_some(target_ids),
            RepairOptions {
                strategy,
                ..Default::default()
            },
        )
    }

    /// None means all invalid manufactured parts. An empty branch means no work.
    pub fn repair_with_options(
        &mut self,
        target_ids: Option<&[String]>,
        mut opts: RepairOptions,
    ) -> Result<RepairBatchReport, String> {
        if opts.strategy == RepairStrategy::Auto && !opts.allow_voxel_fallback {
            opts.strategy = RepairStrategy::Precision;
        }
        let g = self.graph.as_ref().ok_or("尚未载入模型")?;
        let ids: Vec<_> = match target_ids {
            Some(ids) => ids.to_vec(),
            None => g
                .parts
                .iter()
                .filter(|p| !p.is_purchased() && !p.metrics.printable_solid())
                .map(|p| p.part_id.clone())
                .collect(),
        };
        let mut jobs = Vec::new();
        let mut missing = Vec::new();
        for pid in &ids {
            let Some(part) = g.part_by_id(pid) else {
                missing.push(format!("{pid} 未找到部件"));
                continue;
            };
            let Some(process) = self.repair_process(part) else {
                missing.push(format!("{pid} · 外购件跳过制造修复"));
                continue;
            };
            jobs.push((pid.clone(), part.meshbin_path.clone(), process));
        }
        let mut batch = prepare_batch(
            &jobs,
            (g.bbox_min_mm, g.bbox_max_mm),
            &opts,
            self.repair_development.as_ref(),
            &std::sync::atomic::AtomicBool::new(false),
            || {},
        )?;
        batch.errors.extend(missing);
        Ok(self.commit_repairs(ids.len(), batch))
    }

    pub(super) fn commit_repairs(
        &mut self,
        attempted: usize,
        batch: StagedBatch,
    ) -> RepairBatchReport {
        let StagedBatch {
            jobs,
            version,
            mut staged,
            mut errors,
        } = batch;
        // A changed assignment invalidates both the geometry and the diagnostic.
        let mut stale = std::collections::BTreeSet::new();
        for (id, path, process) in &jobs {
            let current = self.graph.as_ref().and_then(|g| g.part_by_id(id));
            if !current.is_some_and(|p| p.meshbin_path == *path && self.repair_process(p) == Some(*process)) {
                stale.insert(id.as_str());
            }
        }
        staged.retain(|item| !stale.contains(item.entry.part_id.as_str()));
        errors.retain(|msg| !msg.split_once(" · ").is_some_and(|(id, _)| stale.contains(id)));
        errors.extend(stale.iter().map(|id| format!("{id} · 工艺或网格已变更，未应用")));

        if !staged.is_empty() {
            self.push_undo_snapshot();
            if let Some(g) = &mut self.graph {
                for item in &staged {
                    let pid = &item.entry.part_id;
                    if let Some(p) = g.parts.iter_mut().find(|p| p.part_id == *pid) {
                        self.original_part_meshes
                            .entry(pid.clone())
                            .or_insert_with(|| {
                                (
                                    p.meshbin_path.clone(),
                                    p.metrics.clone(),
                                    p.recommended_process,
                                    p.options.clone(),
                                )
                            });
                        let mut basis = item.new_metrics.clone();
                        basis.is_tiny_hardware = p.is_purchased();
                        let (recommended, options) =
                            cad_loader::compute_process_options(&basis, pid, self.batch_qty);
                        p.meshbin_path = item.new_meshbin_path.clone();
                        p.metrics = item.new_metrics.clone();
                        p.recommended_process = recommended;
                        p.options = options;
                        p.current_price = None;
                        p.fill_quote = None;
                        p.refresh_colors();
                    }
                    self.repaired_meshes
                        .insert(pid.clone(), item.new_meshbin_path.clone());
                    self.fea_cache.part_errors.remove(pid);
                }
            }
            self.slice_cache.clear();
            self.sla_slice_cache.clear();
            self.active_beads = None;
            self.active_slice_summary = None;
            self.active_fdm_key = None;
            self.fea_cache.complete = false;
            self.refresh_tco();
        }

        let repaired_count = staged.len();
        let remaining = self.graph.as_ref().map_or(0, |g| g.invalid_solids());
        let entries: Vec<_> = staged.into_iter().map(|s| s.entry).collect();
        if let Some(g) = &self.graph {
            for entry in &entries {
                let Some(p) = g.part_by_id(&entry.part_id) else {
                    continue;
                };
                let method = match entry.sheet_thickness_mm {
                    Some(t) => format!("按 {t} mm 重建薄片，需复核壁厚及连接"),
                    None => "已修复".into(),
                };
                let bound = entry
                    .deviation
                    .map(|d| format!(" · 双向偏差上界 {:.6} mm", d.upper_bound_mm))
                    .unwrap_or_default();
                let Some(process) = self.repair_process(p) else { continue };
                self.repair_feedback.insert(
                    (p.part_id.clone(), p.meshbin_path.clone(), process),
                    format!("{method} · {} 个壳体{bound}", entry.after.shell_count),
                );
            }
            for error in &errors {
                let Some((pid, reason)) = error.split_once(" · ") else {
                    continue;
                };
                let Some(p) = g.part_by_id(pid) else { continue };
                if stale.contains(pid) { continue; }
                let Some(process) = self.repair_process(p) else { continue };
                self.repair_feedback
                    .insert((pid.to_owned(), p.meshbin_path.clone(), process), reason.to_owned());
            }
        }
        let sheets = entries
            .iter()
            .filter(|e| e.sheet_thickness_mm.is_some())
            .count();
        let mut summary = if sheets > 0 {
            format!("薄片重建 {sheets} 件 · 其他修复 {} 件 · 剩余 {remaining} 件 · 需复核壁厚、体积和壳体连接",repaired_count-sheets)
        } else {
            format!("已修复 {repaired_count}/{attempted} 件 · 剩余 {remaining} 件")
        };
        if let Some(bound) = entries
            .iter()
            .filter_map(|e| e.deviation.map(|d| d.upper_bound_mm))
            .reduce(f64::max)
        {
            summary.push_str(&format!(" · 已应用件双向偏差上界 {bound:.6} mm"));
        }
        if let Some(id) = &version {
            self.repair_kernel_status = format!("上次使用 · {id}");
            summary.push_str(&format!(" · 修复内核 {id}"));
        }
        if let Some(error) = errors.first() {
            summary.push_str(&format!(" · {} 件未应用 · {error}", errors.len()));
        }
        self.last_dcad_summary = summary.clone();
        self.push_receipt(summary);
        RepairBatchReport {
            kernel_version: version,
            repaired_count,
            attempted_count: attempted,
            remaining_invalid_solids: remaining,
            entries,
            errors,
        }
    }

    pub fn repair_all_invalid_solids(&mut self) -> Result<RepairBatchReport, String> {
        self.repair_parts_geometry(&[], RepairStrategy::Precision)
    }

    /// Reconcile part meshes with an undo/redo/saved-workspace snapshot's `repaired_meshes` map.
    pub(crate) fn sync_repaired_meshes_from_snapshot(
        &mut self,
        target: std::collections::BTreeMap<String, String>,
    ) {
        let batch_qty = self.batch_qty;
        let base_ref = self.workspace.base.as_ref();
        let orig_map = &mut self.original_part_meshes;
        let mut changed_parts: Vec<String> = Vec::new();
        if let Some(g) = &mut self.graph {
            let asm_bbox = (g.bbox_min_mm, g.bbox_max_mm);
            for p in &mut g.parts {
                if let Some(rep_path) = target.get(&p.part_id) {
                    if p.meshbin_path != *rep_path {
                        if let Some(mesh) = TriMesh::read_meshbin(Path::new(rep_path)) {
                            orig_map.entry(p.part_id.clone()).or_insert_with(|| {
                                (
                                    p.meshbin_path.clone(),
                                    p.metrics.clone(),
                                    p.recommended_process,
                                    p.options.clone(),
                                )
                            });
                            let tris = trimesh_to_triangles(&mesh);
                            let new_metrics =
                                cad_loader::compute_part_metrics(&tris, &p.part_id, Some(asm_bbox));
                            let mut basis = new_metrics.clone();
                            basis.is_tiny_hardware = p.is_purchased();
                            let (rec, opts) =
                                cad_loader::compute_process_options(&basis, &p.part_id, batch_qty);
                            p.meshbin_path = rep_path.clone();
                            p.metrics = new_metrics;
                            p.recommended_process = rec;
                            p.options = opts;
                            p.current_price = None;
                            p.fill_quote = None;
                            p.refresh_colors();
                            changed_parts.push(p.part_id.clone());
                        }
                    }
                } else if let Some((orig_path, orig_metrics, orig_rec, orig_opts)) =
                    orig_map.get(&p.part_id)
                {
                    if p.meshbin_path != *orig_path {
                        p.meshbin_path = orig_path.clone();
                        p.metrics = orig_metrics.clone();
                        p.recommended_process = *orig_rec;
                        p.options = orig_opts.clone();
                        p.current_price = None;
                        p.fill_quote = None;
                        p.refresh_colors();
                        changed_parts.push(p.part_id.clone());
                    }
                } else if let Some(base_part) = base_ref.and_then(|b| b.part_by_id(&p.part_id)) {
                    if p.meshbin_path != base_part.meshbin_path {
                        p.meshbin_path = base_part.meshbin_path.clone();
                        p.metrics = base_part.metrics.clone();
                        p.recommended_process = base_part.recommended_process;
                        p.options = base_part.options.clone();
                        p.current_price = None;
                        p.fill_quote = None;
                        p.refresh_colors();
                        changed_parts.push(p.part_id.clone());
                    }
                }
            }
        }
        self.repaired_meshes = target;
        if !changed_parts.is_empty() {
            let remaining = self.graph.as_ref().map_or(0, |g| g.invalid_solids());
            self.last_dcad_summary = format!(
                "已恢复网格 · 剩余 {remaining} 件待修复 · 薄片重建 {} 件",
                self.reconstructed_sheet_count()
            );
            for pid in changed_parts {
                self.fea_cache.part_errors.remove(&pid);
            }
            self.slice_cache.clear();
            self.sla_slice_cache.clear();
            self.active_beads = None;
            self.active_slice_summary = None;
            self.active_fdm_key = None;
            self.fea_cache.complete = false;
        }
    }
}
