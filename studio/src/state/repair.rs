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
use solid_geometry::measure::{
    self, InterferenceReport, PairMeasurement, PartMeasurement,
};
use solid_geometry::repair::{
    self, MeshDefectReport, RepairOptions, RepairStrategy,
};
use solid_geometry::Triangle;

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct PartRepairEntry {
    pub part_id: String,
    pub method: String,
    pub steps_applied: Vec<String>,
    pub before: MeshDefectReport,
    pub after: MeshDefectReport,
    pub repaired_watertight: bool,
    pub volume_cm3: f64,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct RepairBatchReport {
    pub repaired_count: usize,
    pub attempted_count: usize,
    pub remaining_invalid_solids: usize,
    pub entries: Vec<PartRepairEntry>,
    pub errors: Vec<String>,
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
        Ok(measure::measure_pair(part_a, &ta, part_b, &tb, tolerance_mm))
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
        let wt = if m.is_watertight { "水密" } else { "非水密" };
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
        let Some(g) = self.graph.as_ref() else {
            return Err("尚未载入模型".into());
        };
        let ids: Vec<String> = if target_ids.is_empty() {
            g.parts
                .iter()
                .filter(|p| !p.is_purchased() && !p.metrics.printable_solid())
                .map(|p| p.part_id.clone())
                .collect()
        } else {
            target_ids.to_vec()
        };
        if ids.is_empty() {
            return Ok(RepairBatchReport {
                repaired_count: 0,
                attempted_count: 0,
                remaining_invalid_solids: g.invalid_solids(),
                entries: Vec::new(),
                errors: Vec::new(),
            });
        }

        let asm_bbox = (g.bbox_min_mm, g.bbox_max_mm);
        let batch_qty = self.batch_qty;
        let opts = RepairOptions {
            strategy,
            ..Default::default()
        };

        // Run all geometry repairs first before mutating graph (so undo snapshot is atomic & clean).
        struct StagedRepair {
            part_id: String,
            new_meshbin_path: String,
            new_metrics: crate::model::PartGeometryMetrics,
            recommended: ProcessKind,
            options: Vec<crate::model::ProcessOptionQuote>,
            entry: PartRepairEntry,
        }

        let mut staged: Vec<StagedRepair> = Vec::new();
        let mut errors: Vec<String> = Vec::new();

        for pid in &ids {
            let Some(part) = g.part_by_id(pid) else {
                errors.push(format!("{pid}: 未找到部件"));
                continue;
            };
            let orig_path = PathBuf::from(&part.meshbin_path);
            let Some(mesh) = TriMesh::read_meshbin(&orig_path) else {
                errors.push(format!("{pid}: 无法读取网格缓存"));
                continue;
            };
            let tris = trimesh_to_triangles(&mesh);
            match repair::repair_mesh(&tris, opts.clone()) {
                Ok(res) => {
                    let new_metrics = cad_loader::compute_part_metrics(
                        &res.triangles,
                        &part.part_id,
                        Some(asm_bbox),
                    );
                    let mut basis = new_metrics.clone();
                    basis.is_tiny_hardware = part.is_purchased();
                    let (recommended, options) =
                        cad_loader::compute_process_options(&basis, &part.part_id, batch_qty);

                    let tri_mesh = cad_loader::triangles_to_trimesh(&res.triangles);
                    let digest = solid_geometry::dfm::digest(&res.triangles);
                    let tag: String = digest.chars().take(10).collect();
                    let out_dir = orig_path
                        .parent()
                        .map(Path::to_path_buf)
                        .unwrap_or_else(|| std::env::temp_dir().join("solid-studio-repaired"));
                    let out_path =
                        out_dir.join(format!("{}_repaired_{tag}.meshbin", part.part_id));
                    if let Err(e) = tri_mesh.write_meshbin(&out_path) {
                        errors.push(format!("{pid}: 写入修复网格失败：{e}"));
                        continue;
                    }

                    let repaired_watertight = new_metrics.printable_solid();
                    let vol_cm3 = (new_metrics.volume_cm3 * 100.0).round() / 100.0;
                    staged.push(StagedRepair {
                        part_id: pid.clone(),
                        new_meshbin_path: out_path.display().to_string(),
                        new_metrics,
                        recommended,
                        options,
                        entry: PartRepairEntry {
                            part_id: pid.clone(),
                            method: res.method,
                            steps_applied: res.steps_applied,
                            before: res.before,
                            after: res.after,
                            repaired_watertight,
                            volume_cm3: vol_cm3,
                        },
                    });
                }
                Err(e) => errors.push(format!("{pid}: {e}")),
            }
        }

        if !staged.is_empty() {
            self.push_undo_snapshot();
            if let Some(g) = &mut self.graph {
                for item in &staged {
                    if let Some(p) = g.parts.iter_mut().find(|p| p.part_id == item.part_id) {
                        self.original_part_meshes
                            .entry(p.part_id.clone())
                            .or_insert_with(|| {
                                (
                                    p.meshbin_path.clone(),
                                    p.metrics.clone(),
                                    p.recommended_process,
                                    p.options.clone(),
                                )
                            });
                        p.meshbin_path = item.new_meshbin_path.clone();
                        p.metrics = item.new_metrics.clone();
                        p.recommended_process = item.recommended;
                        p.options = item.options.clone();
                        p.current_price = None;
                        p.fill_quote = None;
                        p.refresh_colors();
                    }
                    self.repaired_meshes
                        .insert(item.part_id.clone(), item.new_meshbin_path.clone());
                    self.fea_cache.part_errors.remove(&item.part_id);
                }
            }
            // Clear stale slice & FEA caches so repaired solids immediately slice and analyze!
            self.slice_cache.clear();
            self.sla_slice_cache.clear();
            self.active_beads = None;
            self.active_slice_summary = None;
            self.active_fdm_key = None;
            self.fea_cache.complete = false;
            self.refresh_tco();
        }

        let repaired_count = staged
            .iter()
            .filter(|s| s.entry.repaired_watertight)
            .count();
        let remaining_invalid = self.graph.as_ref().map_or(0, |g| g.invalid_solids());
        let entries: Vec<PartRepairEntry> = staged.into_iter().map(|s| s.entry).collect();

        if repaired_count > 0 {
            self.push_receipt(format!(
                "✓ 已修复 {repaired_count}/{} 个实体（剩余待修复 {remaining_invalid} 件）· 单台 {}",
                ids.len(),
                self.unit_budget_label()
            ));
        } else if !errors.is_empty() {
            self.push_receipt(format!("修复受阻：{}", errors[0]));
        }

        Ok(RepairBatchReport {
            repaired_count,
            attempted_count: ids.len(),
            remaining_invalid_solids: remaining_invalid,
            entries,
            errors,
        })
    }

    pub fn repair_all_invalid_solids(&mut self) -> Result<RepairBatchReport, String> {
        self.repair_parts_geometry(&[], RepairStrategy::Auto)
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
                            let new_metrics = cad_loader::compute_part_metrics(
                                &tris,
                                &p.part_id,
                                Some(asm_bbox),
                            );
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
                } else if let Some(base_part) =
                    base_ref.and_then(|b| b.part_by_id(&p.part_id))
                {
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
