//! Agent-First Direct CAD Modeling, Boolean Features & Interactive FEA Boundary Conditions.
//!
//! Single source of truth shared by:
//! - Studio UI (`fea_card` scenario/fixed-face/axis controls)
//! - Codex native `dynamicTools` (`studio_edit_geometry`, `studio_run_analysis`)
//! - AGY / Octos `studio-action` directives
//!
//! All geometry edits write hashed `.meshbin` files in the ingest cache directory,
//! record atomic undo snapshots in `EngineeringUndoSnapshot::repaired_meshes`,
//! auto-sync to `solid-mcp` via `studio_mesh_overrides`, and never mutate source STL/STEP files.

use super::*;
use crate::cad_loader;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use solid_geometry::cad_ops::{self, BoolOp, CadOp};
use solid_moldflow::mechanics::Face;

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct CadEditReport {
    pub part_id: String,
    pub method: String,
    pub summary: String,
    pub is_watertight: bool,
    pub boundary_edges: usize,
    pub before_dims_mm: [f32; 3],
    pub after_dims_mm: [f32; 3],
    pub before_volume_cm3: f64,
    pub after_volume_cm3: f64,
    pub delta_volume_cm3: f64,
    pub triangle_count: usize,
    pub unit_budget_label: String,
}

fn round2(v: f64) -> f64 {
    (v * 100.0).round() / 100.0
}

fn parse_face_selector(raw: &str) -> Result<Face, String> {
    match raw.trim().to_ascii_lowercase().as_str() {
        "" | "auto" | "auto_root" => Ok(Face::Auto),
        "min_x" | "-x" | "left" => Ok(Face::End { side: "min_x".into() }),
        "max_x" | "+x" | "right" => Ok(Face::End { side: "max_x".into() }),
        "min_y" | "-y" | "back" => Ok(Face::End { side: "min_y".into() }),
        "max_y" | "+y" | "front" => Ok(Face::End { side: "max_y".into() }),
        "min_z" | "-z" | "bottom" => Ok(Face::End { side: "min_z".into() }),
        "max_z" | "+z" | "top" => Ok(Face::End { side: "max_z".into() }),
        other => Err(format!(
            "未知约束面 '{other}'（支持 auto/top/bottom/left/right/front/back 或 min_x..max_z）"
        )),
    }
}

pub(crate) fn face_label_zh(face: &Face) -> String {
    match face {
        Face::Auto => "自动".into(),
        Face::End { side } => match side.as_str() {
            "min_z" => "底面 -Z".into(),
            "max_z" => "顶面 +Z".into(),
            "min_x" => "左侧 -X".into(),
            "max_x" => "右侧 +X".into(),
            "min_y" => "后侧 -Y".into(),
            "max_y" => "前侧 +Y".into(),
            other => other.to_string(),
        },
        Face::Pick { face, .. } => format!("选面 #{face}"),
    }
}

impl StudioState {
    pub(crate) fn commit_edited_part_triangles(
        &mut self,
        part_id: &str,
        new_tris: Vec<solid_geometry::Triangle>,
        method: String,
        summary: String,
    ) -> Result<CadEditReport, String> {
        let (orig_path, asm_bbox, is_purchased, before_dims, before_vol) = {
            let g = self.graph.as_ref().ok_or("尚未载入模型")?;
            let part = g
                .part_by_id(part_id)
                .ok_or_else(|| format!("未找到部件：{part_id}"))?;
            (
                PathBuf::from(&part.meshbin_path),
                (g.bbox_min_mm, g.bbox_max_mm),
                part.is_purchased(),
                part.metrics.bbox_size_mm,
                part.metrics.volume_cm3,
            )
        };

        let new_metrics = cad_loader::compute_part_metrics(&new_tris, part_id, Some(asm_bbox));
        let mut basis = new_metrics.clone();
        basis.is_tiny_hardware = is_purchased;
        let (recommended, options) =
            cad_loader::compute_process_options(&basis, part_id, self.batch_qty);

        let tri_mesh = cad_loader::triangles_to_trimesh(&new_tris);
        let digest = solid_geometry::dfm::digest(&new_tris);
        let tag: String = digest.chars().take(10).collect();
        let out_dir = orig_path
            .parent()
            .map(Path::to_path_buf)
            .unwrap_or_else(|| std::env::temp_dir().join("solid-studio-repaired"));
        let out_path = out_dir.join(format!("{part_id}_edited_{tag}.meshbin"));
        tri_mesh
            .write_meshbin(&out_path)
            .map_err(|e| format!("写入编辑网格失败：{e}"))?;
        let new_path_str = out_path.display().to_string();

        let after_dims = new_metrics.bbox_size_mm;
        let after_vol = new_metrics.volume_cm3;
        let is_watertight = new_metrics.printable_solid();
        let boundary_edges = new_metrics.boundary_edges.unwrap_or(0);
        let tri_count = new_tris.len();

        self.push_undo_snapshot();
        if let Some(g) = &mut self.graph {
            if let Some(p) = g.parts.iter_mut().find(|p| p.part_id == part_id) {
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
                p.meshbin_path = new_path_str.clone();
                p.metrics = new_metrics;
                p.recommended_process = recommended;
                p.options = options;
                p.current_price = None;
                p.fill_quote = None;
                p.refresh_colors();
            }
        }
        self.repaired_meshes
            .insert(part_id.to_string(), new_path_str);
        self.datum_lock.pins.retain(|pin| pin.part_id != part_id);
        self.fea_cache.part_errors.remove(part_id);
        self.slice_cache.clear();
        self.sla_slice_cache.clear();
        self.active_beads = None;
        self.active_slice_summary = None;
        self.active_fdm_key = None;
        self.fea_cache.complete = false;
        self.select_part(part_id);
        self.refresh_tco();

        let budget_lbl = self.unit_budget_label();
        let summary_line = format!(
            "✓ 直接建模 {part_id}：{summary} · {:.2} → {:.2} cm³",
            before_vol, after_vol
        );
        self.last_interference_parts.clear();
        self.last_dcad_summary = summary_line.clone();
        self.push_receipt(summary_line);

        Ok(CadEditReport {
            part_id: part_id.to_string(),
            method,
            summary,
            is_watertight,
            boundary_edges,
            before_dims_mm: before_dims.map(|v| (v * 100.0).round() / 100.0),
            after_dims_mm: after_dims.map(|v| (v * 100.0).round() / 100.0),
            before_volume_cm3: round2(before_vol),
            after_volume_cm3: round2(after_vol),
            delta_volume_cm3: round2(after_vol - before_vol),
            triangle_count: tri_count,
            unit_budget_label: budget_lbl,
        })
    }

    /// Apply one or more direct CAD modeling operations to a part (atomic undoable edit + parametric feature tree).
    pub fn edit_part_geometry(
        &mut self,
        part_id: &str,
        ops: &[CadOp],
    ) -> Result<CadEditReport, String> {
        let tris = self.read_part_triangles(part_id)?;
        let res = cad_ops::apply_cad_ops(&tris, ops)?;
        let report =
            self.commit_edited_part_triangles(part_id, res.triangles, res.method.clone(), res.summary.clone())?;
        let tree = self
            .phase7
            .feature_trees
            .entry(part_id.to_string())
            .or_insert_with(|| solid_geometry::brep_step::PartFeatureTree::new(part_id));
        for op in ops {
            let (tag, label) = match op {
                CadOp::AddPlate { face, thickness_mm, .. } => {
                    ("add_plate", format!("加厚板 {face} +{thickness_mm:.1}mm"))
                }
                CadOp::DrillHole { diameter_mm, .. } => {
                    ("drill_hole", format!("钻孔 Ø{diameter_mm:.1}mm"))
                }
                CadOp::AddBox { .. } => ("add_box", "加装长方体特征".into()),
                CadOp::CutBox { .. } => ("cut_box", "方槽切除".into()),
                CadOp::AddCylinder { diameter_mm, .. } => {
                    ("add_cylinder", format!("加圆柱 Ø{diameter_mm:.1}mm"))
                }
                CadOp::AddRib { thickness_mm, .. } => {
                    ("add_rib", format!("加强筋 {thickness_mm:.1}mm"))
                }
                CadOp::TrimPlane { side, .. } => {
                    ("trim_plane", format!("平面裁切 {}", side.as_deref().unwrap_or("plane")))
                }
                CadOp::HollowShell { wall_mm, .. } => {
                    ("hollow_shell", format!("抽壳壁厚 {wall_mm:.1}mm"))
                }
                CadOp::SplitHalf { axis, .. } => ("split_half", format!("沿 {axis} 轴拆分")),
                CadOp::Translate { .. } => ("translate", "平移变换".into()),
                CadOp::Rotate { .. } => ("rotate", "旋转变换".into()),
                CadOp::Scale { .. } => ("scale", "缩放变换".into()),
            };
            tree.push(tag, label, vec![op.clone()]);
        }
        self.save_twin_persistence();
        self.record_journal(
            "human",
            "direct_cad_edit",
            format!("直接建模 {part_id}: {}", res.summary),
            serde_json::json!({"part_id": part_id, "op_count": ops.len()}),
        );
        Ok(report)
    }

    /// 1-click UI direct CAD operations on the currently selected part (atomic undoable, watertight).
    pub fn run_quick_direct_cad(&mut self, action: &str) -> Result<CadEditReport, String> {
        let pid = (!self.selected_part_id.is_empty())
            .then(|| self.selected_part_id.clone())
            .or_else(|| self.graph.as_ref().and_then(|g| g.parts.first()).map(|p| p.part_id.clone()))
            .ok_or("尚未载入模型")?;
        let m = self.measure_part_geometry(&pid)?;
        let op = match action {
            "add_plate_2mm" => CadOp::AddPlate {
                face: "top".into(),
                thickness_mm: 2.0,
                inset_mm: 0.0,
                span_u_mm: None,
                span_v_mm: None,
            },
            "drill_hole_m3" => CadOp::DrillHole {
                center_mm: Some(m.centroid_mm),
                centers_mm: Vec::new(),
                axis: "z".into(),
                diameter_mm: 3.2,
                depth_mm: None,
                counterbore_diameter_mm: None,
                counterbore_depth_mm: None,
                entry_side: "max".into(),
                segments: 24,
            },
            "hollow_2mm" => CadOp::HollowShell {
                wall_mm: 2.0,
                drain_hole_mm: Some(4.0),
            },
            "split_half_z" => CadOp::SplitHalf {
                axis: "z".into(),
                coord_mm: None,
                keep: "min".into(),
                dowel_diameter_mm: Some(3.0),
                dowel_length_mm: Some(5.0),
            },
            other => return Err(format!("未知直接建模动作：{other}")),
        };
        self.edit_part_geometry(&pid, &[op])
    }

    /// Perform CSG Boolean (`union` / `subtract` / `intersect`) of `target_id` with `other_id`.
    pub fn boolean_part_with_part(
        &mut self,
        target_id: &str,
        other_id: &str,
        op: BoolOp,
    ) -> Result<CadEditReport, String> {
        if target_id == other_id {
            return Err("布尔运算的两个部件不能相同".into());
        }
        let ta = self.read_part_triangles(target_id)?;
        let tb = self.read_part_triangles(other_id)?;
        let res = cad_ops::boolean_meshes(&ta, &tb, op)?;
        let op_zh = match op {
            BoolOp::Union => "合并",
            BoolOp::Subtract => "减去",
            BoolOp::Intersect => "求交",
        };
        self.commit_edited_part_triangles(
            target_id,
            res.triangles,
            res.method,
            format!("与 {other_id} 布尔{op_zh}"),
        )
    }

    /// Configure interactive FEA load case & boundary conditions for a part (or active part),
    /// pushing an undo snapshot and triggering real engine FEA recalculation.
    #[allow(clippy::too_many_arguments)]
    pub fn configure_fea_boundary(
        &mut self,
        part_id: Option<&str>,
        scenario: Option<&str>,
        force_axis: Option<&str>,
        fixed_face: Option<&str>,
        loaded_face: Option<&str>,
        load_kg: Option<f32>,
        target_fos: Option<f32>,
        max_deflection_mm: Option<f64>,
        fdm_orientation_deg: Option<u16>,
    ) -> Result<Value, String> {
        let target_pid = part_id
            .filter(|s| !s.trim().is_empty())
            .map(str::to_string)
            .or_else(|| {
                (!self.selected_part_id.is_empty()).then(|| self.selected_part_id.clone())
            })
            .or_else(|| {
                self.graph
                    .as_ref()
                    .and_then(|g| g.parts.iter().find(|p| !p.is_purchased()))
                    .map(|p| p.part_id.clone())
            })
            .ok_or("尚未载入可受力分析的自制件")?;

        if let Some(p) = self.graph.as_ref().and_then(|g| g.part_by_id(&target_pid)) {
            if p.is_purchased() {
                return Err(format!("{target_pid} 是外购标准件，不能设置自制件受力边界"));
            }
        } else {
            return Err(format!("未找到部件：{target_pid}"));
        }

        let mut case = self.load_case(&target_pid);
        let old_case = case.clone();

        if let Some(sc_raw) = scenario {
            let sc = match sc_raw.trim().to_ascii_lowercase().as_str() {
                "cantilever" | "cantilever_load" | "悬臂" => "cantilever_load",
                "torque" | "rotary_torque" | "扭矩" => "torque",
                "clamp" | "fastener_clamp" | "压紧" | "螺栓压紧" => "fastener_clamp",
                "drop" | "drop_enclosure" | "跌落" => "drop_enclosure",
                "pressure" | "internal_pressure" | "内压" | "均压" => "internal_pressure",
                "custom" | "自定义" => "custom",
                other => return Err(format!("未知受力工况 '{other}'")),
            };
            case.scenario = sc.into();
            // Align default axis cleanly when user switches scenario without overriding axis
            if force_axis.is_none() {
                match sc {
                    "torque" => {
                        if !matches!(case.force_axis.as_str(), "+x" | "-x" | "+y" | "-y" | "+z" | "-z") {
                            case.force_axis = "+z".into();
                        }
                    }
                    "drop_enclosure" | "fastener_clamp" => {
                        case.force_axis = "-z".into();
                    }
                    "internal_pressure" => {
                        case.force_axis = "+z".into();
                    }
                    _ => {}
                }
            }
        }
        if let Some(ax_raw) = force_axis {
            let ax = match ax_raw.trim().to_ascii_lowercase().as_str() {
                "+x" | "x" => "+x",
                "-x" => "-x",
                "+y" | "y" => "+y",
                "-y" => "-y",
                "+z" | "z" => "+z",
                "-z" => "-z",
                other => return Err(format!("未知施力方向 '{other}'（支持 ±x / ±y / ±z）")),
            };
            case.force_axis = ax.into();
        }
        if let Some(ff) = fixed_face {
            case.fixed = parse_face_selector(ff)?;
        }
        if let Some(lf) = loaded_face {
            case.loaded = parse_face_selector(lf)?;
        }
        if let Some(disp) = max_deflection_mm {
            if !(0.05..=25.0).contains(&disp) {
                return Err("变形上限需在 0.05–25 mm 之间".into());
            }
            case.max_deflection_mm = disp;
        }
        if let Some(deg) = fdm_orientation_deg {
            case.fdm_orientation_deg = if deg >= 45 { 90 } else { 0 };
        }
        case.validate()?;

        let next_load = load_kg
            .map(|k| k.clamp(0.01, 20.0))
            .unwrap_or(self.fea_load_kg);
        let next_fos = target_fos
            .map(|f| f.clamp(1.0, 10.0))
            .unwrap_or(self.advisor_goal.target_safety);

        let changed = case != old_case
            || (next_load - self.fea_load_kg).abs() > 1e-4
            || (next_fos - self.advisor_goal.target_safety).abs() > 1e-4;
        if changed {
            self.push_undo_snapshot();
            self.engineering
                .boundaries
                .insert(target_pid.clone(), case.clone());
            self.fea_load_kg = next_load;
            self.advisor_goal.load_kg = next_load;
            self.advisor_goal.target_safety = next_fos;
            if let Some(g) = &mut self.graph {
                g.color_mode = ColorCodeMode::StressHeatmap;
            }
            self.refresh_tco();
            self.request_stress();
        } else if let Some(g) = &mut self.graph {
            g.color_mode = ColorCodeMode::StressHeatmap;
            self.ensure_stress();
        }

        self.push_receipt(format!(
            "受力边界 {target_pid} · {} · {} · 固定 {} · {:.2} kg",
            case.scenario,
            case.force_axis,
            face_label_zh(&case.fixed),
            next_load
        ));

        Ok(json!({
            "part_id": target_pid,
            "scenario": case.scenario,
            "force_axis": case.force_axis,
            "fixed_face": case.fixed.label(),
            "loaded_face": case.loaded.label(),
            "load_kg": round2(f64::from(next_load)),
            "target_fos": round2(f64::from(next_fos)),
            "max_deflection_mm": case.max_deflection_mm,
            "fdm_orientation_deg": case.fdm_orientation_deg,
        }))
    }

    pub fn cycle_active_fea_fixed_face(&mut self) {
        let pid = self.selected_part_id.clone();
        let cur = self.load_case(&pid).fixed;
        let next = match cur {
            Face::Auto => "min_z",
            Face::End { ref side } if side == "min_z" => "min_x",
            Face::End { ref side } if side == "min_x" => "max_x",
            Face::End { ref side } if side == "max_x" => "min_y",
            Face::End { ref side } if side == "min_y" => "max_y",
            _ => "auto",
        };
        if let Err(e) =
            self.configure_fea_boundary(None, None, None, Some(next), Some("auto"), None, None, None, None)
        {
            self.push_receipt(e);
        }
    }

    pub fn cycle_active_fea_force_axis(&mut self) {
        let pid = self.selected_part_id.clone();
        let cur = self.load_case(&pid).force_axis;
        let next = match cur.as_str() {
            "-z" => "+z",
            "+z" => "-x",
            "-x" => "+x",
            "+x" => "-y",
            "-y" => "+y",
            _ => "-z",
        };
        if let Err(e) =
            self.configure_fea_boundary(None, None, Some(next), None, None, None, None, None, None)
        {
            self.push_receipt(e);
        }
    }
}
