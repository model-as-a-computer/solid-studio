//! Agent-First Additive Manufacturing Process Prep (Phase 3):
//! - FDM: Auto-Orientation (`MinSupport` / `Fastest` / `MaxStrength`), Organic Tree Supports
//!   (`tree(auto)` / `tree_organic`), 2D MaxRects 256×256 Multi-Plate Auto-Nesting + Real
//!   Multi-Part `.gcode.3mf` Export (`solid_fab::slice_multi_part_plate`).
//! - SLA: Real physical hollowing, drain-hole venting, overhang island & suction-cup audit.
//! - SLS: Real 3D powder-bed bin-packing, density, ≥5mm clearance & Ø3mm powder-escape audit.

use super::*;
use crate::paths;
use serde_json::{json, Value};
use solid_geometry::additive_prep::{
    self, FdmOrientGoal, NestPartInput,
};
use solid_geometry::cad_ops::{self, CadOp};
use solid_moldflow::bvh_undercut::TriMeshMm;
use solid_moldflow::powder::{self as powder_bed, Input as PowderInput, GF, NYLON};
use solid_moldflow::sla_slicer::{slice_sla_tiles_mesh, SlaSliceTilesRequest};

fn round2(v: f64) -> f64 {
    (v * 100.0).round() / 100.0
}

impl StudioState {
    pub fn toggle_fdm_tree_support(&mut self) {
        self.set_fdm_support_mode(true, !self.slice_params.tree_support);
    }

    pub fn set_fdm_support_mode(&mut self, enabled: bool, tree_support: bool) {
        if self.slice_params.support_enabled == enabled
            && self.slice_params.tree_support == tree_support
        {
            return;
        }
        self.push_undo_snapshot();
        self.stop_all_playback();
        self.slice_params.support_enabled = enabled;
        self.slice_params.tree_support = tree_support;
        self.process_settings_changed(ProcessKind::Fdm);
        let lbl = if !enabled {
            "关闭支撑"
        } else if tree_support {
            "有机树状支撑 (tree_organic)"
        } else {
            "常规网格支撑 (normal)"
        };
        self.push_receipt(format!("✓ FDM 支撑切换：{lbl}（后台重切中）"));
        self.enter_adapt_process(AdaptProcess::Fdm, None);
    }

    /// Evaluate and optionally apply optimal FDM build orientation for a part (undoable).
    pub fn auto_orient_fdm_part(
        &mut self,
        part_id: &str,
        goal: FdmOrientGoal,
        apply: bool,
    ) -> Result<Value, String> {
        let tris = self.read_part_triangles(part_id)?;
        let bed = [256.0_f32; 3];
        let rep = additive_prep::optimize_fdm_orientation(&tris, goal, bed)?;

        let mut edit_json = Value::Null;
        if apply {
            let rotated = additive_prep::apply_orientation(&tris, &rep.best.rotation, false);
            let summary = format!(
                "FDM 自动最优摆放（{} · 悬垂 {:.1} cm² · 预计 {} 层）",
                rep.best.label, rep.best.overhang_area_cm2, rep.best.est_layers_020
            );
            let edit = self.commit_edited_part_triangles(
                part_id,
                rotated,
                "fdm_auto_orient".into(),
                summary,
            )?;
            edit_json = serde_json::to_value(&edit).unwrap_or(Value::Null);
            self.enter_adapt_process(AdaptProcess::Fdm, Some(part_id));
        } else {
            self.select_part(part_id);
            self.push_receipt(format!(
                "🧭 {part_id} 推荐朝向：{}（悬垂 {:.1} cm² · {} 层）",
                rep.best.label, rep.best.overhang_area_cm2, rep.best.est_layers_020
            ));
        }

        let orig = &rep.candidates[0];
        Ok(json!({
            "part_id": part_id,
            "applied": apply,
            "goal": rep.goal,
            "original_dims_mm": rep.original_dims_mm,
            "original_overhang_cm2": orig.overhang_area_cm2,
            "original_est_support_cm3": orig.est_support_cm3,
            "best": {
                "label": rep.best.label,
                "dims_mm": rep.best.dims_mm,
                "fits_bed": rep.best.fits_bed,
                "bed_contact_cm2": rep.best.bed_contact_cm2,
                "overhang_area_cm2": rep.best.overhang_area_cm2,
                "est_support_cm3": rep.best.est_support_cm3,
                "est_layers_020": rep.best.est_layers_020,
            },
            "candidate_count": rep.candidates.len(),
            "edit": edit_json,
        }))
    }

    /// Auto-nest FDM parts onto 256×256×256 mm build plates and optionally slice a plate into
    /// a real Bambu-compatible multi-part `.gcode.3mf` (with optional organic tree supports).
    pub fn nest_fdm_assembly_plates(
        &mut self,
        part_ids: &[String],
        bed_mm: [f32; 3],
        margin_mm: f32,
        export_plate_index: Option<usize>,
        tree_support_override: Option<bool>,
    ) -> Result<Value, String> {
        let g = self.graph.as_ref().ok_or("尚未载入模型")?;
        let selected_parts: Vec<(String, [f32; 3], f64)> = if !part_ids.is_empty() {
            part_ids
                .iter()
                .filter_map(|id| g.part_by_id(id))
                .filter(|p| p.metrics.printable_solid())
                .map(|p| (p.part_id.clone(), p.metrics.bbox_size_mm, p.metrics.volume_cm3))
                .collect()
        } else {
            let fdm_only: Vec<_> = g
                .parts
                .iter()
                .filter(|p| {
                    !p.is_purchased()
                        && p.metrics.printable_solid()
                        && p.assigned_process == ProcessKind::Fdm
                })
                .map(|p| (p.part_id.clone(), p.metrics.bbox_size_mm, p.metrics.volume_cm3))
                .collect();
            if !fdm_only.is_empty() {
                fdm_only
            } else {
                g.parts
                    .iter()
                    .filter(|p| !p.is_purchased() && p.metrics.printable_solid())
                    .map(|p| (p.part_id.clone(), p.metrics.bbox_size_mm, p.metrics.volume_cm3))
                    .collect()
            }
        };

        if selected_parts.is_empty() {
            return Err("没有可排盘的水密 FDM 零件（请先执行一键修复非水密实体）".into());
        }

        let inputs: Vec<NestPartInput> = selected_parts
            .into_iter()
            .map(|(part_id, dims_mm, volume_cm3)| NestPartInput {
                part_id,
                dims_mm,
                volume_cm3,
            })
            .collect();

        let nest = additive_prep::nest_fdm_plates(&inputs, bed_mm, margin_mm);
        let use_tree = tree_support_override.unwrap_or(self.slice_params.tree_support);

        let mut exported_plate = Value::Null;
        if let Some(pidx) = export_plate_index {
            let plate = nest
                .plates
                .iter()
                .find(|pl| pl.plate_index == pidx)
                .ok_or_else(|| format!("未找到第 {pidx} 盘（共 {} 盘）", nest.plate_count))?;

            let mut fab_parts = Vec::with_capacity(plate.placements.len());
            for pl in &plate.placements {
                let tris = self.read_part_triangles(&pl.part_id)?;
                let mut m = solid_fab::Mesh::default();
                for t in tris {
                    let base = m.verts.len() as u32;
                    for p in t {
                        m.verts.push([f64::from(p[0]), f64::from(p[1]), f64::from(p[2])]);
                    }
                    m.tris.push([base, base + 1, base + 2]);
                }
                fab_parts.push(solid_fab::MultiPlatePart {
                    part_id: pl.part_id.clone(),
                    mesh: m,
                    x_mm: f64::from(pl.x_mm),
                    y_mm: f64::from(pl.y_mm),
                    rot_z_deg: pl.rot_z_deg,
                });
            }

            let out_dir = paths::v2_cache_dir().join("fdm_plates");
            let plate_name = format!("fdm_plate_{pidx}");
            let mat = self.material_for(ProcessKind::Fdm);
            let slice_rep = solid_fab::slice_multi_part_plate(
                &plate_name,
                &fab_parts,
                &out_dir,
                self.slice_params.layer_height_mm,
                self.slice_params.nozzle_mm,
                self.slice_params.infill_pct,
                &self.slice_params.infill_pattern,
                self.slice_params.wall_loops as usize,
                self.slice_params.support_enabled,
                use_tree,
                &mat,
            )?;

            exported_plate = json!({
                "plate_index": pidx,
                "part_count": plate.part_count,
                "part_ids": plate.placements.iter().map(|p| &p.part_id).collect::<Vec<_>>(),
                "slicer_engine": slice_rep.slicer_engine,
                "tree_support": use_tree,
                "gcode_3mf_path": slice_rep.gcode_3mf_path,
                "gcode_3mf_sha256": slice_rep.gcode_3mf_sha256,
                "gcode_path": slice_rep.gcode_path,
                "layer_count": slice_rep.layer_count,
                "total_moves": slice_rep.total_moves,
                "support_moves": slice_rep.role_counts.support,
                "filament_g": slice_rep.filament_g,
                "print_time_min": slice_rep.print_time_min,
                "material_cost_cny": slice_rep.material_cost_cny,
            });
        }

        let summary_line = format!(
            "📦 排盘：{} 盘装下 {}/{} 件 · 平均利用率 {:.1}% · 预估 {:.0}g / {:.0}min{}",
            nest.plate_count,
            nest.packed_part_count,
            nest.total_input_parts,
            nest.avg_utilization_pct,
            nest.total_est_filament_g,
            nest.total_est_print_time_min,
            if nest.oversized_parts.is_empty() {
                String::new()
            } else {
                format!(" · {} 件超尺寸需拆分", nest.oversized_parts.len())
            }
        );
        self.last_fdm_nest_summary = summary_line.clone();
        self.push_receipt(summary_line);

        Ok(json!({
            "nesting": nest,
            "exported_plate": exported_plate,
        }))
    }

    /// Run real physical SLA process prep (hollow + drain holes + honeycomb + suction-cup & island audit),
    /// optionally applying permanent hollow-shell geometry edit to the part.
    #[allow(clippy::too_many_arguments)]
    pub fn prep_sla_part(
        &mut self,
        part_id: &str,
        tilt_deg: Option<f32>,
        wall_mm: f64,
        hollow: bool,
        drain_holes: bool,
        lattice: bool,
        apply_geometry: bool,
    ) -> Result<Value, String> {
        let mut tris = self.read_part_triangles(part_id)?;
        let wall = wall_mm.clamp(0.8, 8.0);

        let mut geo_edit = Value::Null;
        if apply_geometry && hollow {
            let drain = drain_holes.then_some(3.5_f32);
            let res = cad_ops::apply_cad_op(
                &tris,
                &CadOp::HollowShell {
                    wall_mm: wall as f32,
                    drain_hole_mm: drain,
                },
            )?;
            tris = res.triangles.clone();
            let edit = self.commit_edited_part_triangles(
                part_id,
                res.triangles,
                res.method,
                res.summary,
            )?;
            geo_edit = serde_json::to_value(&edit).unwrap_or(Value::Null);
        }

        // Sync live SLA UI state so viewport visualizes the exact requested SLA prep!
        let chosen_variant = match tilt_deg {
            Some(t) if t < 15.0 => SlaVariant::Flat0Solid,
            Some(t) if t >= 40.0 => SlaVariant::Tilt45Cosmetic,
            _ => SlaVariant::Tilt35Hollow,
        };
        let eff_tilt = f64::from(tilt_deg.unwrap_or(chosen_variant.tilt_deg()));
        self.sla.variant = chosen_variant;
        self.sla.show_hollow_cavity = hollow;
        self.sla.show_drain_holes = drain_holes;
        self.sla.show_honeycomb = lattice;
        self.enter_adapt_process(AdaptProcess::Sla, Some(part_id));

        // Run real physical SLA slice & suction-cup / island detector synchronously for immediate structured report
        let tris_f64: Vec<[[f64; 3]; 3]> = tris
            .iter()
            .map(|t| t.map(|p| p.map(f64::from)))
            .collect();
        let mesh_mm = TriMeshMm::from_tris(tris_f64)?;
        let rep = slice_sla_tiles_mesh(
            &mesh_mm,
            part_id,
            &SlaSliceTilesRequest {
                tilt_deg: eff_tilt,
                layer_height_mm: if self.sla.printer_arch == SlaPrinterArch::BottomUpMsla {
                    0.05
                } else {
                    0.10
                },
                hollow_enabled: hollow,
                wall_thickness_mm: wall,
                lattice_infill: lattice && hollow,
                drain_holes_enabled: drain_holes && hollow,
                ..Default::default()
            },
        )?;

        let suction_alert = rep.suction_cups_after_drain > 0;
        let island_alert = rep.island_count > 0;
        self.push_receipt(format!(
            "🧪 SLA {part_id} · {:.0}° · {} 层 · 孤岛 {} · 吸盘 {}→{} · 省料 {:.1}%",
            eff_tilt,
            rep.physical_layer_count,
            rep.island_count,
            rep.suction_cups_before_drain,
            rep.suction_cups_after_drain,
            rep.resin_savings_pct
        ));

        Ok(json!({
            "part_id": part_id,
            "tilt_deg": eff_tilt,
            "hollow_enabled": hollow,
            "wall_mm": wall,
            "drain_holes_enabled": drain_holes,
            "lattice_infill": lattice && hollow,
            "physical_layers": rep.physical_layer_count,
            "oriented_height_mm": round2(rep.oriented_height_mm),
            "peak_area_cm2": round2(rep.peak_area_cm2),
            "cured_resin_cm3": round2(rep.cured_resin_cm3()),
            "resin_savings_pct": round2(rep.resin_savings_pct),
            "island_count": rep.island_count,
            "support_tip_count": rep.support_tips_mm.len(),
            "suction_cups_before_drain": rep.suction_cups_before_drain,
            "suction_cups_after_drain": rep.suction_cups_after_drain,
            "drain_holes_mm": rep.drain_holes_mm,
            "alerts": {
                "suction_cup_risk": suction_alert,
                "overhang_island_risk": island_alert,
            },
            "geometry_edit": geo_edit,
        }))
    }

    /// Run real 3D SLS/MJF powder-bed nesting & Ø3mm trapped-powder escape audit across target parts.
    pub fn prep_sls_3d_pack(
        &mut self,
        part_ids: &[String],
        grade_override: Option<&str>,
    ) -> Result<Value, String> {
        if let Some(gr) = grade_override {
            let is_gf = gr.to_ascii_uppercase().contains("GF");
            self.sls.default_gf = is_gf;
            self.sls.material_pa12_gf = is_gf;
            self.sls.material_label = if is_gf {
                "PA12-GF 玻纤尼龙".into()
            } else {
                "PA12 通用尼龙".into()
            };
        }
        let grade_str = if self.sls.default_gf { GF } else { NYLON };

        let target_ids: Vec<String> = {
            let g = self.graph.as_ref().ok_or("尚未载入模型")?;
            if !part_ids.is_empty() {
                part_ids.to_vec()
            } else {
                let sls_only: Vec<String> = g
                    .parts
                    .iter()
                    .filter(|p| {
                        !p.is_purchased()
                            && p.metrics.printable_solid()
                            && p.assigned_process == ProcessKind::SlsMjf
                    })
                    .map(|p| p.part_id.clone())
                    .collect();
                if !sls_only.is_empty() {
                    sls_only
                } else {
                    // Pack all printable parts that physically fit inside the 340×340×580 mm SLS chamber
                    g.parts
                        .iter()
                        .filter(|p| {
                            !p.is_purchased()
                                && p.metrics.printable_solid()
                                && p.metrics.bbox_size_mm[0] <= 330.0
                                && p.metrics.bbox_size_mm[1] <= 330.0
                                && p.metrics.bbox_size_mm[2] <= 570.0
                        })
                        .map(|p| p.part_id.clone())
                        .collect()
                }
            }
        };

        if target_ids.is_empty() {
            return Err("没有可装入 SLS 粉箱的水密零件".into());
        }

        let mut inputs = Vec::with_capacity(target_ids.len());
        let mut skipped = Vec::new();
        for pid in &target_ids {
            let Ok(tris) = self.read_part_triangles(pid) else {
                skipped.push(format!("{pid}: 网格不可读"));
                continue;
            };
            let mesh_f64: Vec<[[f64; 3]; 3]> = tris
                .iter()
                .map(|t| t.map(|p| p.map(f64::from)))
                .collect();
            inputs.push(PowderInput {
                id: pid.clone(),
                material: grade_str.to_string(),
                mesh: mesh_f64,
            });
        }

        let trays = powder_bed::plan(&inputs)?;
        let mut trapped_parts = Vec::new();
        let mut tray_rows = Vec::with_capacity(trays.len());
        let mut total_packed = 0usize;

        for t in &trays {
            total_packed += t.placements.len();
            let mut placements_json = Vec::with_capacity(t.placements.len());
            for pl in &t.placements {
                let clear = pl.powder_escape.clear();
                if !clear {
                    trapped_parts.push(json!({
                        "part_id": pl.part_id,
                        "trapped_mm3": round2(pl.powder_escape.trapped_mm3),
                        "label": pl.powder_escape.label(),
                        "recommendation": "建议调用 studio_edit_geometry(drill_hole, diameter_mm>=4.0) 增设清粉孔",
                    }));
                }
                placements_json.push(json!({
                    "part_id": pl.part_id,
                    "bounds_min_mm": pl.bounds_min_mm.map(round2),
                    "bounds_max_mm": pl.bounds_max_mm.map(round2),
                    "powder_clear": clear,
                    "trapped_mm3": round2(pl.powder_escape.trapped_mm3),
                }));
            }
            tray_rows.push(json!({
                "tray_index": t.tray,
                "bed_mm": t.bed_mm,
                "part_count": t.placements.len(),
                "packing_density_pct": round2(t.density()),
                "placements": placements_json,
            }));
        }

        self.sls.show_nesting = true;
        if let Some(first) = target_ids.first() {
            self.enter_adapt_process(AdaptProcess::Sls, Some(first));
        }

        self.push_receipt(format!(
            "🧊 SLS 3D 排包：{} 箱装下 {} 件 · 最高装填率 {:.2}% · 清粉告警 {} 件",
            trays.len(),
            total_packed,
            trays.iter().map(|t| t.density()).fold(0.0_f64, f64::max),
            trapped_parts.len()
        ));

        Ok(json!({
            "material": grade_str,
            "tray_count": trays.len(),
            "packed_part_count": total_packed,
            "trapped_powder_alert_count": trapped_parts.len(),
            "trapped_powder_alerts": trapped_parts,
            "trays": tray_rows,
            "skipped": skipped,
        }))
    }
}
