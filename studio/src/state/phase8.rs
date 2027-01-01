//! Phase 8 Agent-First Engineering State:
//! - Visual Interactive Parametric Feature Tree (Select / Suppress / ±mm Parametric Tweak / Delete / Replay)
//! - Interactive 3D Viewport Point-to-Point Measurement Ruler & Live 3D BBox Caliper Overlay
//! - Kinematics-Coupled Dynamic FEA (Multi-Body Gravity + Payload Torque Solver at Live URDF Pose)

use super::*;
use crate::cad_loader::TriMesh;
use serde_json::{json, Value};
use solid_geometry::brep_step::FeatureNode;
use solid_geometry::kinematics::{self, KinematicPoseFeaReport, Mat4};
use solid_geometry::Triangle;
use std::path::Path;

#[derive(Clone, Debug)]
pub struct RulerPin {
    pub part_id: String,
    pub point_mm: [f32; 3],
}

#[derive(Clone, Debug, Default)]
pub struct Ruler3dOverlay {
    pub repair_points: Vec<[f32; 3]>,
    pub deviation_point: Option<[f32; 3]>,
    pub mode_active: bool,
    pub pin_a_scene: Option<[f32; 3]>,
    pub pin_b_scene: Option<[f32; 3]>,
    pub distance_mm: Option<f32>,
    pub delta_mm: Option<[f32; 3]>,
    pub label: String,
    pub sub_label: String,
    /// `(origin_scene, x_end_scene, y_end_scene, z_end_scene, dims_mm)`
    pub bbox_caliper: Option<([f32; 3], [f32; 3], [f32; 3], [f32; 3], [f32; 3])>,
}

#[derive(Default)]
pub struct Phase8State {
    pub selected_feature_idx: usize,
    pub ruler_pick_mode: bool,
    pub ruler_pin_a: Option<RulerPin>,
    pub ruler_pin_b: Option<RulerPin>,
    pub ruler_part_caliper_id: Option<String>,
    pub ruler_summary: String,
    pub last_pose_fea: Option<KinematicPoseFeaReport>,
    pub pose_fea_badge: Option<(String, String)>,
}

fn process_density_g_cm3(p: &PartNode, specialty_label: Option<&str>) -> f64 {
    if let Some(lbl) = specialty_label {
        let low = lbl.to_ascii_lowercase();
        if low.contains("钣金") || low.contains("sheet") || low.contains("al") {
            return 2.70;
        }
        if low.contains("硅胶") || low.contains("vacuum") || low.contains("pu") {
            return 1.15;
        }
    }
    match p.assigned_process {
        ProcessKind::Cnc => 2.70,     // AL 6061-T6
        ProcessKind::Mold => 1.15,    // ABS / PA66
        ProcessKind::SlsMjf => 1.01,  // PA12
        ProcessKind::Sla => 1.18,     // Engineering Resin
        ProcessKind::Fdm => 1.24,     // PETG-CF / PLA
        _ => 3.50,
    }
}

impl StudioState {
    // ------------------------------------------------------------------------
    // Pillar 1: Visual Interactive Parametric Feature Tree
    // ------------------------------------------------------------------------

    pub fn active_part_features(&self) -> Vec<FeatureNode> {
        self.phase7
            .feature_trees
            .get(&self.selected_part_id)
            .map(|t| t.nodes.clone())
            .unwrap_or_default()
    }

    pub fn selected_feature_node(&self) -> Option<FeatureNode> {
        let nodes = self.active_part_features();
        if nodes.is_empty() {
            return None;
        }
        let idx = self.phase8.selected_feature_idx.min(nodes.len() - 1);
        Some(nodes[idx].clone())
    }

    pub fn select_feature_row(&mut self, idx: usize) {
        let n = self.active_part_features().len();
        if n > 0 {
            self.phase8.selected_feature_idx = idx.min(n - 1);
        }
    }

    fn read_part_base_triangles(&self, part_id: &str) -> Result<Vec<Triangle>, String> {
        let base_path = self
            .original_part_meshes
            .get(part_id)
            .map(|(p, _, _, _)| p.clone())
            .or_else(|| {
                self.workspace
                    .base
                    .as_ref()
                    .and_then(|b| b.part_by_id(part_id))
                    .map(|p| p.meshbin_path.clone())
            })
            .ok_or_else(|| format!("找不到 {part_id} 的原始基底网格"))?;
        let base_mesh = TriMesh::read_meshbin(Path::new(&base_path))
            .ok_or_else(|| format!("无法读取原始基底网格：{base_path}"))?;
        Ok(super::repair::trimesh_to_triangles(&base_mesh))
    }

    /// Parametrically adjust a feature's primary dimension (`±mm`) and replay the entire feature tree live!
    pub fn tweak_feature_param(
        &mut self,
        part_id: &str,
        feature_id: u32,
        delta_mm: f32,
    ) -> Result<Value, String> {
        let mut tree = self
            .phase7
            .feature_trees
            .get(part_id)
            .cloned()
            .ok_or_else(|| format!("部件 {part_id} 尚无参数化特征历史"))?;
        let updated_label = tree.tweak_primary_param(feature_id, delta_mm)?;
        let base_tris = self.read_part_base_triangles(part_id)?;
        let replayed = tree.replay(&base_tris)?;
        let edit_rep = self.commit_edited_part_triangles(
            part_id,
            replayed,
            "feature_param_tweak".into(),
            format!("微调特征 #{feature_id} → {updated_label}"),
        )?;
        self.phase7.feature_trees.insert(part_id.to_string(), tree.clone());
        self.save_twin_persistence();
        self.record_journal(
            "human",
            "feature_tweak",
            format!("微调特征 #{feature_id} → {updated_label}"),
            json!({"part_id": part_id, "feature_id": feature_id, "delta_mm": delta_mm}),
        );
        Ok(json!({
            "part_id": part_id,
            "feature_id": feature_id,
            "delta_mm": delta_mm,
            "updated_label": updated_label,
            "feature_tree": tree,
            "edit_report": edit_rep,
        }))
    }

    /// Delete a feature node from the parametric tree and replay the remaining features live!
    pub fn delete_feature_node(&mut self, part_id: &str, feature_id: u32) -> Result<Value, String> {
        let mut tree = self
            .phase7
            .feature_trees
            .get(part_id)
            .cloned()
            .ok_or_else(|| format!("部件 {part_id} 尚无参数化特征历史"))?;
        if !tree.remove(feature_id) {
            return Err(format!("未找到特征 #{feature_id}"));
        }
        let base_tris = self.read_part_base_triangles(part_id)?;
        let replayed = tree.replay(&base_tris)?;
        let edit_rep = self.commit_edited_part_triangles(
            part_id,
            replayed,
            "feature_delete_replay".into(),
            format!("删除特征 #{feature_id} 并重放特征树"),
        )?;
        if tree.nodes.is_empty() {
            self.phase7.feature_trees.remove(part_id);
            self.phase8.selected_feature_idx = 0;
        } else {
            self.phase8.selected_feature_idx = self
                .phase8
                .selected_feature_idx
                .min(tree.nodes.len() - 1);
            self.phase7.feature_trees.insert(part_id.to_string(), tree.clone());
        }
        self.save_twin_persistence();
        self.record_journal(
            "human",
            "feature_delete",
            format!("删除特征 #{feature_id}"),
            json!({"part_id": part_id, "feature_id": feature_id}),
        );
        Ok(json!({
            "part_id": part_id,
            "deleted_feature_id": feature_id,
            "remaining_count": tree.nodes.len(),
            "feature_tree": tree,
            "edit_report": edit_rep,
        }))
    }

    // ------------------------------------------------------------------------
    // Pillar 2: Interactive 3D Measurement Ruler & Live BBox Caliper Overlay
    // ------------------------------------------------------------------------

    pub fn toggle_ruler_pick_mode(&mut self) {
        self.phase8.ruler_pick_mode = !self.phase8.ruler_pick_mode;
        if self.phase8.ruler_pick_mode {
            self.top_stage = TopStage::Import;
            self.phase8.ruler_pin_a = None;
            self.phase8.ruler_pin_b = None;
            self.phase8.ruler_part_caliper_id = None;
            let msg = "📐 已开启 3D 标尺测距：请在 3D 视口依次点选 2 个表面点".to_string();
            self.phase8.ruler_summary = msg.clone();
            self.last_dcad_summary = msg.clone();
            self.push_receipt(msg);
        } else {
            self.clear_ruler_overlay();
        }
    }

    pub fn clear_ruler_overlay(&mut self) {
        self.phase8.ruler_pick_mode = false;
        self.phase8.ruler_pin_a = None;
        self.phase8.ruler_pin_b = None;
        self.phase8.ruler_part_caliper_id = None;
        self.phase8.ruler_summary.clear();
    }

    fn part_fallback_center_mm(&self, part_id: &str) -> [f32; 3] {
        self.graph
            .as_ref()
            .and_then(|g| g.parts.iter().find(|p| p.part_id == part_id))
            .map(|p| {
                [
                    0.5 * (p.metrics.bbox_min_mm[0] + p.metrics.bbox_max_mm[0]),
                    0.5 * (p.metrics.bbox_min_mm[1] + p.metrics.bbox_max_mm[1]),
                    0.5 * (p.metrics.bbox_min_mm[2] + p.metrics.bbox_max_mm[2]),
                ]
            })
            .unwrap_or([0.0, 0.0, 0.0])
    }

    /// Record an interactive 3D surface click while 3D Ruler mode is active.
    pub fn record_ruler_pick(&mut self, part_id: &str, surface_mm: Option<[f32; 3]>) -> Value {
        let pt = surface_mm.unwrap_or_else(|| self.part_fallback_center_mm(part_id));
        if self.phase8.ruler_pin_a.is_none() || self.phase8.ruler_pin_b.is_some() {
            self.phase8.ruler_pin_a = Some(RulerPin {
                part_id: part_id.to_string(),
                point_mm: pt,
            });
            self.phase8.ruler_pin_b = None;
            let msg = format!(
                "📐 标尺起点 P1 [{part_id}] ({:.1}, {:.1}, {:.1}) mm · 请点选第 2 点",
                pt[0], pt[1], pt[2]
            );
            self.phase8.ruler_summary = msg.clone();
            self.last_dcad_summary = msg.clone();
            self.push_receipt(msg);
            json!({
                "stage": "pin_a_set",
                "part_a": part_id,
                "point_a_mm": pt,
            })
        } else {
            let a = self.phase8.ruler_pin_a.clone().unwrap();
            self.set_ruler_points_mm(&a.part_id, a.point_mm, part_id, pt)
        }
    }

    /// Programmatically place a 3D point-to-point measurement ruler (UI & Agent parity!).
    pub fn set_ruler_points_mm(
        &mut self,
        part_a: &str,
        pt_a: [f32; 3],
        part_b: &str,
        pt_b: [f32; 3],
    ) -> Value {
        self.phase8.ruler_part_caliper_id = None;
        self.phase8.ruler_pin_a = Some(RulerPin {
            part_id: part_a.to_string(),
            point_mm: pt_a,
        });
        self.phase8.ruler_pin_b = Some(RulerPin {
            part_id: part_b.to_string(),
            point_mm: pt_b,
        });
        let dx = pt_b[0] - pt_a[0];
        let dy = pt_b[1] - pt_a[1];
        let dz = pt_b[2] - pt_a[2];
        let dist = (dx * dx + dy * dy + dz * dz).sqrt();
        let horiz = (dx * dx + dy * dy).sqrt();
        let elev_deg = dz.atan2(horiz.max(1e-6)).to_degrees();
        let msg = format!(
            "📐 3D 标尺：{:.2} mm (ΔX {:.1} · ΔY {:.1} · ΔZ {:.1} mm · 倾角 {:.1}°) [{part_a} → {part_b}]",
            dist, dx.abs(), dy.abs(), dz.abs(), elev_deg
        );
        self.phase8.ruler_summary = msg.clone();
        self.last_dcad_summary = msg.clone();
        self.push_receipt(msg);
        json!({
            "part_a": part_a,
            "part_b": part_b,
            "point_a_mm": pt_a.map(|v| (v * 100.0).round() / 100.0),
            "point_b_mm": pt_b.map(|v| (v * 100.0).round() / 100.0),
            "distance_mm": (dist * 100.0).round() / 100.0,
            "delta_mm": [
                (dx * 100.0).round() / 100.0,
                (dy * 100.0).round() / 100.0,
                (dz * 100.0).round() / 100.0,
            ],
            "elevation_deg": (elev_deg * 10.0).round() / 10.0,
        })
    }

    /// Measure a part AND illuminate its live 3D X×Y×Z bounding-box caliper dimensions on the Metal viewport!
    pub fn measure_part_with_3d_caliper(&mut self, part_id: &str) -> Result<Value, String> {
        let rep = self.measure_part_geometry(part_id)?;
        self.phase8.ruler_pick_mode = false;
        self.phase8.ruler_pin_a = None;
        self.phase8.ruler_pin_b = None;
        self.phase8.ruler_part_caliper_id = Some(part_id.to_string());
        let wall_str = match (rep.median_wall_mm, rep.min_wall_mm) {
            (Some(med), Some(mn)) => format!(" · 壁厚中位 {med:.2} mm (最小 {mn:.2})"),
            (Some(med), None) => format!(" · 壁厚中位 {med:.2} mm"),
            _ => String::new(),
        };
        let line = format!(
            "📏 {} · {:.1}×{:.1}×{:.1} mm · {:.2} cm³{wall_str}",
            part_id,
            rep.dims_mm[0],
            rep.dims_mm[1],
            rep.dims_mm[2],
            rep.volume_cm3,
        );
        self.last_dcad_summary = line.clone();
        self.push_receipt(line);
        serde_json::to_value(rep).map_err(|e| e.to_string())
    }

    /// Project Phase 8 3D ruler pins & bbox caliper into Makepad Y-up scene coordinates (kinematics-aware!).
    pub fn compute_ruler_3d_overlay(&self) -> Ruler3dOverlay {
        let mut out = Ruler3dOverlay {
            mode_active: self.phase8.ruler_pick_mode,
            ..Default::default()
        };
        let Some(g) = &self.graph else {
            return out;
        };
        let cx = 0.5 * (g.bbox_min_mm[0] + g.bbox_max_mm[0]);
        let cy = 0.5 * (g.bbox_min_mm[1] + g.bbox_max_mm[1]);
        let cz = 0.5 * (g.bbox_min_mm[2] + g.bbox_max_mm[2]);
        let span = (g.bbox_max_mm[0] - g.bbox_min_mm[0])
            .max(g.bbox_max_mm[1] - g.bbox_min_mm[1])
            .max(g.bbox_max_mm[2] - g.bbox_min_mm[2])
            .max(10.0);
        let scale = 2.85 / span;

        let link_deltas = if !self.phase7.joint_angles.is_empty() {
            self.phase7
                .kinematics
                .as_ref()
                .map(|m| m.delta_transforms(&self.phase7.joint_angles))
        } else {
            None
        };

        let mm_to_scene = |part_id: &str, p_mm: [f32; 3]| -> [f32; 3] {
            let p_kin = if let (Some(model), Some(deltas)) = (&self.phase7.kinematics, &link_deltas) {
                kinematics::resolve_part_link(model, part_id)
                    .and_then(|l| deltas.get(l))
                    .map(|tf| tf.transform_point(p_mm))
                    .unwrap_or(p_mm)
            } else {
                p_mm
            };
            let peel_off = g
                .parts
                .iter()
                .find(|p| p.part_id == part_id)
                .map(|node| {
                    let mult = match g.view_mode {
                        PeelViewMode::Peel => {
                            let base = g.peel_factor.clamp(0.0, 1.0);
                            if node.peeled {
                                (base * 1.15).max(0.55)
                            } else {
                                base
                            }
                        }
                        _ => 0.0,
                    };
                    [
                        node.peel_vector_mm[0] * scale * mult,
                        node.peel_vector_mm[2] * scale * mult,
                        -node.peel_vector_mm[1] * scale * mult,
                    ]
                })
                .unwrap_or([0.0, 0.0, 0.0]);
            [
                (p_kin[0] - cx) * scale + peel_off[0],
                (p_kin[2] - cz) * scale + peel_off[1],
                -(p_kin[1] - cy) * scale + peel_off[2],
            ]
        };

        if let Some(points) = self.selected_repair_markers() {
            out.repair_points = points.iter().map(|&p| mm_to_scene(&self.selected_part_id, p)).collect();
            out.deviation_point = self.repair_note(&self.selected_part_id)
                .and_then(solid_geometry::repair::deviation_witness)
                .map(|p| mm_to_scene(&self.selected_part_id, p));
        }
        if let Some(a) = &self.phase8.ruler_pin_a {
            out.pin_a_scene = Some(mm_to_scene(&a.part_id, a.point_mm));
            if let Some(b) = &self.phase8.ruler_pin_b {
                out.pin_b_scene = Some(mm_to_scene(&b.part_id, b.point_mm));
                let dx = b.point_mm[0] - a.point_mm[0];
                let dy = b.point_mm[1] - a.point_mm[1];
                let dz = b.point_mm[2] - a.point_mm[2];
                let d = (dx * dx + dy * dy + dz * dz).sqrt();
                out.distance_mm = Some(d);
                out.delta_mm = Some([dx, dy, dz]);
                out.label = format!("📐 {:.2} mm", d);
                out.sub_label = format!(
                    "ΔX {:.1} · ΔY {:.1} · ΔZ {:.1} mm",
                    dx.abs(),
                    dy.abs(),
                    dz.abs()
                );
            } else {
                out.label = format!("📐 P1 已锚定 ({})", a.part_id);
                out.sub_label = "请点击 3D 模型第 2 点完成测距".into();
            }
        } else if let Some(pid) = &self.phase8.ruler_part_caliper_id {
            if let Some(part) = g.parts.iter().find(|p| p.part_id == *pid) {
                let lo = part.metrics.bbox_min_mm;
                let hi = part.metrics.bbox_max_mm;
                let dims = part.metrics.bbox_size_mm;
                let o = mm_to_scene(pid, [lo[0], lo[1], lo[2]]);
                let ex = mm_to_scene(pid, [hi[0], lo[1], lo[2]]);
                let ey = mm_to_scene(pid, [lo[0], hi[1], lo[2]]);
                let ez = mm_to_scene(pid, [lo[0], lo[1], hi[2]]);
                out.bbox_caliper = Some((o, ex, ey, ez, dims));
                out.label = format!(
                    "📏 {} · {:.1}×{:.1}×{:.1} mm",
                    part.display_name, dims[0], dims[1], dims[2]
                );
                out.sub_label = format!("体积 {:.2} cm³", part.metrics.volume_cm3);
            }
        }
        out
    }

    // ------------------------------------------------------------------------
    // Pillar 3: Kinematics-Coupled Dynamic FEA (Gravity + Payload Torque Solver)
    // ------------------------------------------------------------------------

    pub fn run_kinematic_pose_fea(&mut self, payload_kg: f32) -> Result<Value, String> {
        let model = self.ensure_urdf_kinematics()?.clone();
        // Close explode so articulated pose and FEA heatmap align 1:1
        if self
            .graph
            .as_ref()
            .is_some_and(|g| g.view_mode != PeelViewMode::Full || g.peel_factor > 0.01)
        {
            self.set_view_mode(PeelViewMode::Full);
            self.snap_peel_once = true;
        }
        let g = self.graph.as_ref().ok_or("尚未载入模型")?;
        let mut meshes_with_density: Vec<(String, Vec<Triangle>, f64)> =
            Vec::with_capacity(g.parts.len());
        for p in &g.parts {
            if let Some(m) = TriMesh::read_meshbin(Path::new(&p.meshbin_path)) {
                let spec_lbl = self
                    .phase4
                    .specialty_assignments
                    .get(&p.part_id)
                    .map(|s| s.process_label.as_str());
                let dens = process_density_g_cm3(p, spec_lbl);
                meshes_with_density.push((
                    p.part_id.clone(),
                    super::repair::trimesh_to_triangles(&m),
                    dens,
                ));
            }
        }
        let rep = kinematics::analyze_pose_gravity_loads(
            &model,
            &meshes_with_density,
            &self.phase7.joint_angles,
            payload_kg as f64,
        )?;

        // Couple pose gravity/payload load directly into Studio's live 3D Stress Heatmap!
        let coupled_load_kg = (rep.governing_equivalent_load_kg as f32).clamp(0.1, 20.0);
        self.top_stage = TopStage::Import;
        self.last_interference_parts.clear();
        self.set_fea_load_kg(coupled_load_kg);
        self.set_color_mode(ColorCodeMode::StressHeatmap);
        self.refresh_v3_analyses();
        if !rep.governing_part_id.is_empty() {
            self.select_part(&rep.governing_part_id);
        }

        let badge_title = format!(
            "⚡ 姿态受力 · {} {:.2} N·m (轴 {:.2})",
            rep.peak_joint_name, rep.peak_bending_moment_nm, rep.peak_axis_torque_nm
        );
        let badge_sub = format!(
            "等效 {:.2} kg (末端 {:.1} kg) · 最恶劣 {}@{:.0}°",
            rep.governing_equivalent_load_kg,
            rep.payload_kg,
            rep.worst_gravity_joint,
            rep.worst_gravity_pose_deg,
        );
        let summary = format!(
            "⚡ 姿态耦合受力：峰值关节 {} 弯矩 {:.2} N·m (轴扭矩 {:.2} N·m) → 驱动 FEA 等效载荷 {:.2} kg · 最恶劣姿态 {}@{:.0}°",
            rep.peak_joint_name,
            rep.peak_bending_moment_nm,
            rep.peak_axis_torque_nm,
            rep.governing_equivalent_load_kg,
            rep.worst_gravity_joint,
            rep.worst_gravity_pose_deg
        );
        self.phase8.last_pose_fea = Some(rep.clone());
        self.phase8.pose_fea_badge = Some((badge_title, badge_sub));
        self.phase7.kinematics_summary = summary.clone();
        self.push_receipt(summary);

        let _ = Mat4::IDENTITY; // keep import clean if extended
        serde_json::to_value(&rep).map_err(|e| e.to_string())
    }
}
