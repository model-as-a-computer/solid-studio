//! Phase 4 Agent-First Multi-Process Engineering Kernel Integration:
//! - CNC 3D Automatic Feature Recognition (AFR) & Real Rough/Finish/G83 ISO G-Code CAM
//! - Injection Molding Wall-Thickness Map, Sink-Mark, Weld-Line, Air-Trap & Parting-Line Audit + Ribs
//! - Sheet Metal Bend Recognition, K-Factor Unfolding, PEM Fasteners & Laser-Cut ASCII `.dxf` Export
//! - Vacuum Casting (硅胶复模) Silicone Mold Economics & Multi-Batch Crossover Analysis

use super::*;
use crate::paths;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use solid_geometry::cad_ops::{self, CadOp};
use solid_geometry::cnc_cam::{self, CncCamRequest, CncMaterial, PostProcessor};
use solid_geometry::mold_dfm::{self, MoldDfmRequest};
use solid_geometry::sheet_metal::{self, SheetMaterial, SheetMetalRequest};
use solid_geometry::vacuum_casting::{self, VacuumCastRequest, VacuumResin};
use solid_moldflow::bvh_undercut::TriMeshMm;
use solid_moldflow::packing_cooling::{simulate_packing_and_cooling_mesh, PackingCoolingRequest};
use solid_moldflow::surface_fill;
use std::collections::BTreeMap;
use std::path::PathBuf;

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct SpecialtyProcessAssignment {
    pub part_id: String,
    pub process: String, // "sheet_metal" | "vacuum_cast"
    pub process_label: String,
    pub material_label: String,
    pub unit_cost_cny: f64,
    pub tooling_cost_cny: f64,
    pub lead_time_days: u32,
    pub artifact_path: Option<String>,
}

#[derive(Clone, Debug)]
pub struct Phase4PrepState {
    pub cnc_material: CncMaterial,
    pub cnc_summary: String,
    pub last_gcode_path: Option<PathBuf>,
    pub mold_dfm_summary: String,
    pub last_mold_parting_part_id: String,
    pub last_mold_parting_segments: Vec<[[f32; 3]; 2]>,
    pub last_mold_parting_step_mm: f32,
    pub sheet_material: SheetMaterial,
    pub sheet_thickness_mm: Option<f32>,
    pub sheet_summary: String,
    pub last_dxf_path: Option<PathBuf>,
    pub vacuum_resin: VacuumResin,
    pub vacuum_summary: String,
    pub specialty_assignments: BTreeMap<String, SpecialtyProcessAssignment>,
}

impl Default for Phase4PrepState {
    fn default() -> Self {
        Self {
            cnc_material: CncMaterial::Al6061T6,
            cnc_summary: String::new(),
            last_gcode_path: None,
            mold_dfm_summary: String::new(),
            last_mold_parting_part_id: String::new(),
            last_mold_parting_segments: Vec::new(),
            last_mold_parting_step_mm: 0.0,
            sheet_material: SheetMaterial::Al5052H32,
            sheet_thickness_mm: None,
            sheet_summary: String::new(),
            last_dxf_path: None,
            vacuum_resin: VacuumResin::PuAbs8400,
            vacuum_summary: String::new(),
            specialty_assignments: BTreeMap::new(),
        }
    }
}

fn sanitize_slug(raw: &str) -> String {
    let s: String = raw
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || c == '_' || c == '-' {
                c.to_ascii_lowercase()
            } else {
                '_'
            }
        })
        .collect();
    let t = s.trim_matches('_');
    if t.is_empty() {
        "part".to_string()
    } else {
        t.to_string()
    }
}

fn r2(v: f64) -> f64 {
    (v * 100.0).round() / 100.0
}

impl StudioState {
    /// Run pure-Rust 3D CNC Automatic Feature Recognition (holes, L/D, pockets, sharp corners, thin walls, undercuts).
    pub fn run_cnc_afr(
        &mut self,
        part_id: &str,
        material: Option<CncMaterial>,
        tool_diameter_mm: f32,
    ) -> Result<Value, String> {
        let mat = material.unwrap_or(self.phase4.cnc_material);
        self.phase4.cnc_material = mat;
        let tris = self.read_part_triangles(part_id)?;
        let rep = cnc_cam::recognize_cnc_features(&tris, tool_diameter_mm, mat)?;

        self.enter_adapt_process(AdaptProcess::Cnc, Some(part_id));
        let summary = format!(
            "🔍 CNC AFR ({}) · {} 孔 / {} 槽腔 / {} 尖角 · 最薄壁 {:.2} mm · 建议 {}",
            mat.label(),
            rep.holes.len(),
            rep.pockets.len(),
            rep.sharp_internal_corner_count,
            rep.min_wall_mm,
            rep.recommended_machine
        );
        self.phase4.cnc_summary = summary.clone();
        self.push_receipt(summary);

        serde_json::to_value(&rep).map_err(|e| e.to_string())
    }

    /// Generate real multi-op CNC CAM toolpath (Face + Z-Level Rough + Contour Finish + G83 Drill)
    /// and export ISO Fanuc / GRBL `.nc` G-Code file, live-rendering the toolpath in 3D Metal!
    pub fn run_cnc_gcode(
        &mut self,
        part_id: &str,
        material: Option<CncMaterial>,
        rough_tool_dia_mm: Option<f32>,
        finish_tool_dia_mm: Option<f32>,
        post: Option<PostProcessor>,
    ) -> Result<Value, String> {
        let mat = material.unwrap_or(self.phase4.cnc_material);
        self.phase4.cnc_material = mat;
        let tris = self.read_part_triangles(part_id)?;
        let req = CncCamRequest {
            part_id: part_id.to_string(),
            material: mat,
            rough_tool_dia_mm: rough_tool_dia_mm.unwrap_or(6.0),
            finish_tool_dia_mm: finish_tool_dia_mm.unwrap_or(3.0),
            post_processor: post.unwrap_or(PostProcessor::Fanuc),
            ..Default::default()
        };
        let cam = cnc_cam::generate_cnc_gcode(&tris, &req)?;

        let out_dir = paths::v2_cache_dir().join("cnc_gcode");
        std::fs::create_dir_all(&out_dir).map_err(|e| format!("无法创建 G-Code 输出目录：{e}"))?;
        let slug = sanitize_slug(part_id);
        let nc_path = out_dir.join(format!("{slug}.nc"));
        std::fs::write(&nc_path, &cam.gcode)
            .map_err(|e| format!("写入 G-Code 失败：{e}"))?;

        self.phase4.last_gcode_path = Some(nc_path.clone());
        self.cnc.cam_part_id = part_id.to_string();
        self.cnc.cam_toolpath = Some(std::sync::Arc::new(cam.segments.clone()));
        self.cnc.show_toolpath = true;
        self.enter_adapt_process(AdaptProcess::Cnc, Some(part_id));

        let summary = format!(
            "⚙ G-Code 已生成 ({} 行 · {} 道工序 · 切削 {:.0} mm · 周期 {:.1} min · ¥{:.2}/件) → {}",
            cam.gcode_line_count,
            cam.operations.len(),
            cam.cutting_length_mm,
            cam.est_cycle_time_min,
            cam.est_unit_cost_cny,
            nc_path.file_name().and_then(|s| s.to_str()).unwrap_or("out.nc")
        );
        self.phase4.cnc_summary = summary.clone();
        self.push_receipt(summary);

        let gcode_preview: String = cam.gcode.lines().take(24).collect::<Vec<_>>().join("\n");
        Ok(json!({
            "part_id": cam.part_id,
            "material": cam.material,
            "material_label": cam.afr.material_label,
            "post_processor": cam.post_processor,
            "gcode_path": nc_path.display().to_string(),
            "gcode_sha256": cam.gcode_sha256,
            "gcode_line_count": cam.gcode_line_count,
            "segment_count": cam.segments.len(),
            "cutting_length_mm": cam.cutting_length_mm,
            "rapid_length_mm": cam.rapid_length_mm,
            "est_cycle_time_min": cam.est_cycle_time_min,
            "est_unit_cost_cny": cam.est_unit_cost_cny,
            "operations": cam.operations,
            "afr": cam.afr,
            "gcode_preview": gcode_preview,
        }))
    }

    /// Run deep Injection Molding DFM Audit:
    /// 1) Full raycast wall-thickness distribution + sink-mark hotspots + optimal pull axis + 3D parting line,
    /// 2) Live `surface_fill` weld-line (`meetings`) & air-trap (`late`) screening,
    /// 3) Live `packing_cooling` physical sink depth & conformal vs straight cooling comparison.
    pub fn run_mold_dfm_audit(
        &mut self,
        part_id: &str,
        pull_axis: Option<&str>,
        min_draft_deg: f32,
    ) -> Result<Value, String> {
        let tris = self.read_part_triangles(part_id)?;
        let resin = self.mold.active_resin();
        let req = MoldDfmRequest {
            part_id: part_id.to_string(),
            pull_axis: pull_axis.map(str::to_string),
            min_draft_deg: min_draft_deg.clamp(0.2, 8.0),
            shrink_pct: resin.shrink_flow_pct,
            ..Default::default()
        };
        let dfm_rep = mold_dfm::analyze_mold_dfm(&tris, &req)?;

        // Live weld-line & air-trap moldflow screen on the exact current mesh!
        let mut flow_json = Value::Null;
        if let Ok(surface) = surface_fill::Surface::new(tris.clone()) {
            if let Ok(layout) = surface.layout() {
                if let Ok(sol) = surface.solve(
                    &self.mold.material_id,
                    self.mold.cavities.max(1),
                    layout.selected,
                    &layout.gates[layout.selected],
                ) {
                    flow_json = json!({
                        "fill_time_s": r2(sol.metrics.arrival_max_s),
                        "pressure_mpa": r2(sol.metrics.pressure_mpa),
                        "clamp_ton": r2(sol.metrics.clamp_t),
                        "lowest_front_temp_c": r2(sol.metrics.lowest_front_c),
                        "weld_line_length_mm": r2(sol.metrics.weld_length_mm),
                        "weld_meeting_count": sol.fronts.meetings.len(),
                        "air_trap_vent_zone_count": sol.fronts.vent_review.len(),
                        "cycle_s": r2(sol.metrics.cycle_s),
                        "piece_cny": r2(sol.metrics.piece_cny),
                        "warning": sol.metrics.warning,
                    });
                }
            }
        }

        // Live packing & sink-mark physical cooling screen on the exact current mesh!
        let mut packing_json = Value::Null;
        let tris_f64: Vec<[[f64; 3]; 3]> = tris
            .iter()
            .map(|t| t.map(|p| p.map(f64::from)))
            .collect();
        if let Ok(mesh_mm) = TriMeshMm::from_tris(tris_f64) {
            let p_req = PackingCoolingRequest {
                mesh_path: Path::new(part_id),
                mold_inputs: solid_domain::mold_inputs::MoldInputs::default(),
                part_id,
                material_id: Some(&self.mold.material_id),
                packing_pressure_mpa: None,
                coolant_inlet_c: None,
                coolant_flow_lpm: None,
                batch_qty: self.batch_qty.max(1),
                write_openfoam_case: false,
                run_openfoam: false,
                out_dir: None,
            };
            if let Ok(pack) = simulate_packing_and_cooling_mesh(&mesh_mm, part_id, &p_req, 0) {
                packing_json = json!({
                    "max_sink_mark_mm": pack.max_sink_mark_mm,
                    "sink_mark_pass": pack.sink_mark_pass,
                    "volumetric_shrinkage_pct": pack.volumetric_shrinkage_pct,
                    "gate_freeze_time_s": pack.gate_freeze_time_s,
                    "conformal_cycle_s": pack.conformal.total_cycle_s,
                    "straight_cycle_s": pack.straight.total_cycle_s,
                    "cycle_reduction_pct": pack.cycle_reduction_pct,
                });
            }
        }

        self.mold.show_parting_line = true;
        self.mold.show_draft_heatmap = true;
        self.phase4.last_mold_parting_part_id = part_id.to_string();
        self.phase4.last_mold_parting_segments = dfm_rep.parting_segments_preview.clone();
        self.phase4.last_mold_parting_step_mm = dfm_rep.parting_step_height_mm;
        self.enter_adapt_process(AdaptProcess::Mold, Some(part_id));

        let weld_cnt = flow_json["weld_meeting_count"].as_u64().unwrap_or(0);
        let air_cnt = flow_json["air_trap_vent_zone_count"].as_u64().unwrap_or(0);
        let summary = format!(
            "📊 注塑深度诊断 · 壁厚 {:.2}/{:.2}/{:.2} mm (不均 {:.1}×) · 最优开模 {} 轴 · {} · 熔接线 {} 处 · 困气 {} 处 · 缩痕 {:.3} mm",
            dfm_rep.wall_min_mm,
            dfm_rep.wall_median_mm,
            dfm_rep.wall_max_mm,
            dfm_rep.wall_uniformity_ratio,
            dfm_rep.best_pull_axis,
            dfm_rep.parting_type,
            weld_cnt,
            air_cnt,
            packing_json["max_sink_mark_mm"]
                .as_f64()
                .unwrap_or(dfm_rep.max_est_sink_mm as f64)
        );
        self.phase4.mold_dfm_summary = summary.clone();
        self.push_receipt(summary);

        Ok(json!({
            "part_id": part_id,
            "resin_id": self.mold.material_id,
            "resin_label": resin.display_name_zh,
            "wall_and_parting": dfm_rep,
            "weld_and_air_trap": flow_json,
            "packing_and_sink": packing_json,
        }))
    }

    /// Add parametric mold strengthening ribs (0.55× nominal wall thickness to prevent sink marks), undoable!
    pub fn add_mold_ribs(
        &mut self,
        part_id: &str,
        count: usize,
        thickness_override: Option<f32>,
        height_override: Option<f32>,
    ) -> Result<Value, String> {
        let tris = self.read_part_triangles(part_id)?;
        let (lo, hi) = solid_geometry::bounds(&tris)?;
        let dfm_rep = mold_dfm::analyze_mold_dfm(&tris, &MoldDfmRequest::default())?;
        let rib_t = thickness_override
            .unwrap_or(dfm_rep.recommended_rib_thickness_mm)
            .clamp(0.8, 3.0);
        let rib_h = height_override
            .unwrap_or(dfm_rep.recommended_max_rib_height_mm)
            .clamp(1.5, 15.0);
        let n = count.clamp(1, 4);

        let dx = (hi[0] - lo[0]).max(4.0);
        let dy = (hi[1] - lo[1]).max(4.0);
        let along_x = dx >= dy;
        let len = (if along_x { dx } else { dy } * 0.65).max(4.0);
        let span_across = if along_x { dy } else { dx };
        let z_base = hi[2] - 0.3;

        let mut cur = tris;
        let mut applied = 0usize;
        for i in 1..=n {
            let frac = i as f32 / (n + 1) as f32;
            let (p0, p1) = if along_x {
                let y = lo[1] + span_across * frac;
                let cx = 0.5 * (lo[0] + hi[0]);
                ([cx - 0.5 * len, y, z_base], [cx + 0.5 * len, y, z_base])
            } else {
                let x = lo[0] + span_across * frac;
                let cy = 0.5 * (lo[1] + hi[1]);
                ([x, cy - 0.5 * len, z_base], [x, cy + 0.5 * len, z_base])
            };
            let op = CadOp::AddRib {
                face: "top".into(),
                start_mm: p0,
                end_mm: p1,
                thickness_mm: rib_t,
                height_mm: rib_h,
            };
            let res = cad_ops::apply_cad_op(&cur, &op)?;
            cur = res.triangles;
            applied += 1;
        }

        let summary = format!(
            "注塑均厚加强筋：{applied} 条（筋厚 {rib_t:.2} mm = 55% 壁厚 · 筋高 {rib_h:.1} mm）"
        );
        let edit = self.commit_edited_part_triangles(
            part_id,
            cur,
            "mold_add_ribs".into(),
            summary.clone(),
        )?;
        self.phase4.mold_dfm_summary = format!("✓ {summary}");
        self.enter_adapt_process(AdaptProcess::Mold, Some(part_id));

        Ok(json!({
            "part_id": part_id,
            "rib_count": applied,
            "rib_thickness_mm": rib_t,
            "rib_height_mm": rib_h,
            "nominal_wall_mm": dfm_rep.recommended_nominal_wall_mm,
            "edit": edit,
        }))
    }

    /// Analyze a part as Sheet Metal, compute K-factor flat pattern & PEM callouts, optionally export `.dxf`
    /// and assign the part as a Sheet Metal bent component!
    #[allow(clippy::too_many_arguments)]
    pub fn run_sheet_metal_unfold(
        &mut self,
        part_id: &str,
        material: Option<SheetMaterial>,
        thickness_override_mm: Option<f32>,
        k_factor_override: Option<f32>,
        export_dxf: bool,
        assign_part: bool,
    ) -> Result<Value, String> {
        let mat = material.unwrap_or(self.phase4.sheet_material);
        self.phase4.sheet_material = mat;
        if let Some(t) = thickness_override_mm {
            self.phase4.sheet_thickness_mm = Some(t);
        }
        let tris = self.read_part_triangles(part_id)?;
        let req = SheetMetalRequest {
            part_id: part_id.to_string(),
            material: mat,
            thickness_override_mm: thickness_override_mm.or(self.phase4.sheet_thickness_mm),
            k_factor_override,
            inner_radius_override_mm: None,
            batch_qty: self.batch_qty.max(1),
        };
        let rep = sheet_metal::analyze_and_unfold(&tris, &req)?;

        let mut dxf_path_str: Option<String> = None;
        if export_dxf {
            let out_dir = paths::v2_cache_dir().join("sheet_metal_dxf");
            std::fs::create_dir_all(&out_dir)
                .map_err(|e| format!("无法创建 DXF 输出目录：{e}"))?;
            let slug = sanitize_slug(part_id);
            let dxf_path = out_dir.join(format!("{slug}_flat_pattern.dxf"));
            std::fs::write(&dxf_path, &rep.dxf_content)
                .map_err(|e| format!("写入激光切割 DXF 失败：{e}"))?;
            self.phase4.last_dxf_path = Some(dxf_path.clone());
            dxf_path_str = Some(dxf_path.display().to_string());
        }

        if assign_part {
            self.assign_part_specialty(SpecialtyProcessAssignment {
                part_id: part_id.to_string(),
                process: "sheet_metal".into(),
                process_label: "钣金折弯".into(),
                material_label: rep.material_label.clone(),
                unit_cost_cny: rep.cost.unit_cost_cny,
                tooling_cost_cny: rep.cost.tooling_cost_cny,
                lead_time_days: rep.cost.lead_time_days,
                artifact_path: dxf_path_str.clone(),
            });
        }

        self.enter_adapt_process(AdaptProcess::SheetMetal, Some(part_id));
        let summary = format!(
            "📐 钣金展开 [{part_id}] ({} · t={:.1}mm · K={:.2}) · 料片 {:.1}×{:.1} mm · {} 处折弯 · {} 处孔/PEM · ¥{:.2}/件{}",
            rep.material_label,
            rep.thickness_mm,
            rep.k_factor,
            rep.flat_blank_size_mm[0],
            rep.flat_blank_size_mm[1],
            rep.bend_count,
            rep.pem_callouts.len(),
            rep.cost.unit_cost_cny,
            dxf_path_str
                .as_ref()
                .map(|p| format!(" · 已导出 {}", Path::new(p).file_name().and_then(|s| s.to_str()).unwrap_or("DXF")))
                .unwrap_or_default()
        );
        self.phase4.sheet_summary = summary.clone();
        self.push_receipt(summary);

        Ok(json!({
            "part_id": rep.part_id,
            "assigned": assign_part,
            "material": rep.material,
            "material_label": rep.material_label,
            "is_native_sheet_metal": rep.is_native_sheet_metal,
            "detected_thickness_mm": rep.detected_thickness_mm,
            "thickness_mm": rep.thickness_mm,
            "k_factor": rep.k_factor,
            "inner_bend_radius_mm": rep.inner_bend_radius_mm,
            "planar_panel_count": rep.planar_panel_count,
            "bend_count": rep.bend_count,
            "bends": rep.bends,
            "hole_count": rep.hole_count,
            "pem_callouts": rep.pem_callouts,
            "flat_blank_size_mm": rep.flat_blank_size_mm,
            "flat_area_cm2": rep.flat_area_cm2,
            "laser_cut_perimeter_mm": rep.laser_cut_perimeter_mm,
            "dfm_warnings": rep.dfm_warnings,
            "cost": rep.cost,
            "dxf_path": dxf_path_str,
            "dxf_sha256": rep.dxf_sha256,
            "dxf_entity_count": rep.dxf_entity_count,
        }))
    }

    /// Convert a plate/deck part directly into a true 3D bent sheet-metal bracket (base plate + 2 bent 90° flanges
    /// + optional 4× PEM CLS-M3 mounting holes), unfold with K-factor, export `.dxf`, and assign as Sheet Metal!
    #[allow(clippy::too_many_arguments)]
    pub fn convert_part_to_bent_sheet_metal(
        &mut self,
        part_id: &str,
        material: Option<SheetMaterial>,
        thickness_mm: f32,
        flange_height_mm: f32,
        add_pem_m3_holes: bool,
        export_dxf: bool,
    ) -> Result<Value, String> {
        let orig = self.read_part_triangles(part_id)?;
        let (lo, hi) = solid_geometry::bounds(&orig)?;
        let w = (hi[0] - lo[0]).clamp(30.0, 1200.0);
        let l = (hi[1] - lo[1]).clamp(30.0, 1200.0);
        let cx = 0.5 * (lo[0] + hi[0]);
        let cy = 0.5 * (lo[1] + hi[1]);
        let z0 = hi[2] - thickness_mm.clamp(0.8, 6.0);

        let holes: Vec<([f32; 2], f32)> = if add_pem_m3_holes && w > 40.0 && l > 40.0 {
            let hx = (0.35 * w).min(0.5 * w - 12.0);
            let hy = (0.35 * l).min(0.5 * l - 12.0);
            vec![
                ([-hx, -hy], 4.2),
                ([hx, -hy], 4.2),
                ([-hx, hy], 4.2),
                ([hx, hy], 4.2),
            ]
        } else {
            Vec::new()
        };

        let mut bracket = sheet_metal::build_bent_sheet_bracket(
            w,
            l,
            thickness_mm,
            flange_height_mm,
            &holes,
        )?;
        // Align bracket back to the original part's XY center & top deck Z
        for tri in &mut bracket {
            for p in tri {
                p[0] += cx;
                p[1] += cy;
                p[2] += z0;
            }
        }
        let edit = self.commit_edited_part_triangles(
            part_id,
            bracket,
            "sheet_metal_convert".into(),
            format!(
                "转为 {thickness_mm:.1} mm 折弯钣金件（{w:.0}×{l:.0} mm · 折边 {flange_height_mm:.0} mm · {} 处 PEM M3 孔）",
                holes.len()
            ),
        )?;

        let mut unfold = self.run_sheet_metal_unfold(
            part_id,
            material,
            Some(thickness_mm),
            None,
            export_dxf,
            true,
        )?;
        if let Some(obj) = unfold.as_object_mut() {
            obj.insert("geometry_edit".into(), serde_json::to_value(&edit).unwrap_or(Value::Null));
        }
        Ok(unfold)
    }

    /// Analyze a part for Vacuum Casting (硅胶复模) tooling, mold life, and batch crossover economics.
    pub fn run_vacuum_casting_analysis(
        &mut self,
        part_id: &str,
        resin: Option<VacuumResin>,
        batch_qty_override: Option<u32>,
        assign_part: bool,
    ) -> Result<Value, String> {
        let res = resin.unwrap_or(self.phase4.vacuum_resin);
        self.phase4.vacuum_resin = res;
        let qty = batch_qty_override.unwrap_or(self.batch_qty.max(1));
        let tris = self.read_part_triangles(part_id)?;
        let rep = vacuum_casting::analyze_vacuum_casting(
            &tris,
            &VacuumCastRequest {
                part_id: part_id.to_string(),
                resin: res,
                batch_qty: qty,
            },
        )?;

        if assign_part {
            self.assign_part_specialty(SpecialtyProcessAssignment {
                part_id: part_id.to_string(),
                process: "vacuum_cast".into(),
                process_label: "硅胶复模".into(),
                material_label: rep.resin_label.clone(),
                unit_cost_cny: rep.unit_tco_cny,
                tooling_cost_cny: rep.total_tooling_cny,
                lead_time_days: rep.lead_time_days,
                artifact_path: None,
            });
        }

        self.enter_adapt_process(AdaptProcess::VacuumCast, Some(part_id));
        let summary = format!(
            "🧪 硅胶复模 [{part_id}] ({} · {} 套) · 需 {} 套硅胶模 ({} 模/套) · 工装 ¥{:.0} · 单件 TCO ¥{:.2} · 交期 {} 天",
            rep.resin_label,
            rep.batch_qty,
            rep.molds_required,
            rep.shots_per_mold,
            rep.total_tooling_cny,
            rep.unit_tco_cny,
            rep.lead_time_days
        );
        self.phase4.vacuum_summary = summary.clone();
        self.push_receipt(summary);

        let mut val = serde_json::to_value(&rep).map_err(|e| e.to_string())?;
        if let Some(obj) = val.as_object_mut() {
            obj.insert("assigned".into(), json!(assign_part));
        }
        Ok(val)
    }

    /// Assign a part to a specialty Phase 4 process (Sheet Metal or Vacuum Casting), updating its live quote
    /// and committing the decision cleanly with Undo support.
    pub fn assign_part_specialty(&mut self, assign: SpecialtyProcessAssignment) {
        self.push_undo_snapshot();
        let pid = assign.part_id.clone();
        let fallback_proc = if assign.process == "sheet_metal" {
            ProcessKind::Cnc
        } else {
            ProcessKind::Mold
        };
        if let Some(g) = &mut self.graph {
            if let Some(part) = g.parts.iter_mut().find(|p| p.part_id == pid) {
                part.assigned_process = fallback_proc;
                part.decision_state = DecisionState::Committed;
                if let Some(opt) = part.options.iter_mut().find(|o| o.process == fallback_proc) {
                    opt.unit_cost_cny = assign.unit_cost_cny;
                    opt.tooling_cost_cny = assign.tooling_cost_cny;
                }
            }
            g.recompute_rollup();
        }
        self.phase4
            .specialty_assignments
            .insert(pid.clone(), assign.clone());
        self.refresh_tco();
        self.recompute_dirty_and_stale();
        self.push_receipt(format!(
            "✓ {pid} 已定型为【{} · {}】（单件 ¥{:.2} · 工装 ¥{:.0}）",
            assign.process_label,
            assign.material_label,
            assign.unit_cost_cny,
            assign.tooling_cost_cny
        ));
    }
}
