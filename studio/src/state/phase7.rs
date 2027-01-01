//! Phase 7 Agent-First Engineering State:
//! - Pure-Rust Analytic B-Rep AP242 STEP Exporter (`PLANE` + `CYLINDRICAL_SURFACE` + `CIRCLE`)
//! - Replayable Parametric Feature Tree (`PartFeatureTree`) per part
//! - URDF Multi-Joint Forward Kinematics, Workspace Reach Envelope & Dynamic Self-Collision Sweep
//! - Non-Blocking Async Background Job Runner with live elapsed timer & cooperative cancel

use super::*;
use crate::cad_loader::TriMesh;
use crate::paths;
use serde_json::{json, Value};
use solid_geometry::brep_step::{self, PartFeatureTree};
use solid_geometry::kinematics::{
    self, KinematicSweepReport, UrdfJointSpec, UrdfKinematicsModel,
};
use solid_geometry::Triangle;
use std::collections::{BTreeMap, HashMap};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::mpsc::{self, Receiver};
use std::sync::Arc;
use std::time::Instant;

pub enum AsyncJobOutcome {
    Subsystem(u64,String,Result<String,String>),
    KinematicSweep(Result<KinematicSweepReport, String>),
    InterferenceCheck(Result<solid_geometry::measure::InterferenceReport, String>),
    RepairKernelCheck {
        epoch: u64,
        result: Result<String, String>,
    },
    BatchRepair {
        attempted: usize,
        epoch: u64,
        result: Result<super::repair::StagedBatch, String>,
    },
    DirectCad {
        part_id: String,
        ops: Vec<solid_geometry::cad_ops::CadOp>,
        result: Result<solid_geometry::cad_ops::CadOpResult, String>,
    },
    Cancelled(String),
}

pub struct Phase7State {
    pub kinematics_source: String,
    pub kinematics: Option<UrdfKinematicsModel>,
    pub selected_joint_idx: usize,
    pub joint_angles: HashMap<String, f64>,
    pub last_sweep: Option<KinematicSweepReport>,
    pub kinematics_summary: String,
    pub feature_trees: BTreeMap<String, PartFeatureTree>,
    pub last_brep_step_path: Option<PathBuf>,
    pub last_brep_summary: String,
    // Non-blocking background job runner (unified across Phase 7 & Phase 9 heavy kernels)
    pub job_active: bool,
    pub job_label: String,
    pub job_started_at: Option<Instant>,
    pub job_cancel: Arc<AtomicBool>,
    pub job_done: Arc<AtomicUsize>,
    pub job_total: Arc<AtomicUsize>,
    pub(crate) job_last_tick: (usize, u64),
    pub(crate) job_rx: Option<Receiver<AsyncJobOutcome>>,
}

impl Default for Phase7State {
    fn default() -> Self {
        Self {
            kinematics_source: String::new(),
            kinematics: None,
            selected_joint_idx: 0,
            joint_angles: HashMap::new(),
            last_sweep: None,
            kinematics_summary: String::new(),
            feature_trees: BTreeMap::new(),
            last_brep_step_path: None,
            last_brep_summary: String::new(),
            job_active: false,
            job_label: String::new(),
            job_started_at: None,
            job_cancel: Arc::new(AtomicBool::new(false)),
            job_done: Arc::new(AtomicUsize::new(0)),
            job_total: Arc::new(AtomicUsize::new(0)),
            job_last_tick: (0, 0),
            job_rx: None,
        }
    }
}

fn slug(raw: &str) -> String {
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

impl StudioState {
    /// Lazily load and cache the URDF kinematic tree for the active assembly.
    pub fn ensure_urdf_kinematics(&mut self) -> Result<&UrdfKinematicsModel, String> {
        let src = self
            .graph
            .as_ref()
            .map(|g| g.source_path.clone())
            .ok_or("尚未载入模型")?;
        if self.phase7.kinematics_source != src || self.phase7.kinematics.is_none() {
            let p = Path::new(&src);
            let ext = p
                .extension()
                .and_then(|e| e.to_str())
                .unwrap_or("")
                .to_ascii_lowercase();
            if ext != "urdf" && ext != "xml" {
                return Err("当前模型不是 URDF 装配体，无法提取关节运动链".into());
            }
            let xml =
                std::fs::read_to_string(p).map_err(|e| format!("读取 URDF 失败：{e}"))?;
            let model = kinematics::parse_urdf_kinematics(&xml)?;
            self.phase7.kinematics_source = src;
            self.phase7.kinematics = Some(model);
            self.phase7.selected_joint_idx = 0;
            self.phase7.joint_angles.clear();
            self.phase7.last_sweep = None;
        }
        self.phase7
            .kinematics
            .as_ref()
            .ok_or_else(|| "URDF 运动学模型未初始化".into())
    }

    pub fn active_kinematics_joint(&self) -> Option<UrdfJointSpec> {
        let model = self.phase7.kinematics.as_ref()?;
        let movable = model.movable_joints();
        if movable.is_empty() {
            return None;
        }
        let idx = self.phase7.selected_joint_idx.min(movable.len() - 1);
        Some(movable[idx].clone())
    }

    pub fn step_selected_joint(&mut self, delta: i32) {
        if self.ensure_urdf_kinematics().is_err() {
            return;
        }
        let n = self
            .phase7
            .kinematics
            .as_ref()
            .map_or(0, |m| m.movable_joints().len());
        if n == 0 {
            return;
        }
        let cur = self.phase7.selected_joint_idx.min(n - 1) as i32;
        self.phase7.selected_joint_idx = (cur + delta).rem_euclid(n as i32) as usize;
    }

    /// Snap out of exploded/peeled view into true assembled `PeelViewMode::Full` so URDF pivots match 1:1.
    fn ensure_assembled_for_kinematics(&mut self) {
        let needs_close = self
            .graph
            .as_ref()
            .is_some_and(|g| g.view_mode != PeelViewMode::Full || g.peel_factor > 0.01);
        if needs_close {
            self.set_view_mode(PeelViewMode::Full);
            self.snap_peel_once = true;
        }
    }

    /// Move the currently selected URDF joint to a normalized ratio in `[-1.0, 1.0]` of its `[lower, upper]` limit.
    pub fn set_selected_joint_ratio(&mut self, ratio: f64) {
        if self.ensure_urdf_kinematics().is_err() {
            return;
        }
        let Some(j) = self.active_kinematics_joint() else {
            return;
        };
        self.ensure_assembled_for_kinematics();
        let q = if ratio.abs() < 1e-6 {
            0.0
        } else if ratio < 0.0 {
            j.lower * (-ratio).clamp(0.0, 1.0)
        } else {
            j.upper * ratio.clamp(0.0, 1.0)
        };
        if q.abs() < 1e-6 {
            self.phase7.joint_angles.remove(&j.name);
        } else {
            self.phase7.joint_angles.insert(j.name.clone(), q);
        }
        self.top_stage = TopStage::Import;
        let msg = format!(
            "🤖 关节姿态：{} = {} (限位 {}..{})",
            j.name,
            j.display_value(q),
            j.display_value(j.lower),
            j.display_value(j.upper)
        );
        self.phase7.kinematics_summary = msg.clone();
        self.push_receipt(msg);
    }

    /// Set one or multiple URDF joints simultaneously (degrees for revolute/continuous, mm for prismatic).
    pub fn set_multi_joint_pose(
        &mut self,
        poses_user_unit: &HashMap<String, f64>,
    ) -> Result<Value, String> {
        let model = self.ensure_urdf_kinematics()?.clone();
        let movable = model.movable_joints();
        let mut applied = Vec::new();
        for (jname, &val_user) in poses_user_unit {
            let Some((idx, j)) = movable
                .iter()
                .enumerate()
                .find(|(_, j)| j.name == *jname)
            else {
                return Err(format!("未找到活动关节：{jname}"));
            };
            let q_internal = if j.kind == "prismatic" {
                val_user.clamp(j.lower, j.upper)
            } else {
                val_user.to_radians().clamp(j.lower, j.upper)
            };
            self.phase7.selected_joint_idx = idx;
            if q_internal.abs() < 1e-6 {
                self.phase7.joint_angles.remove(&j.name);
            } else {
                self.phase7.joint_angles.insert(j.name.clone(), q_internal);
            }
            applied.push(json!({
                "joint": j.name,
                "value": j.to_user_unit(q_internal),
                "unit": if j.kind == "prismatic" { "mm" } else { "deg" },
            }));
        }
        self.ensure_assembled_for_kinematics();
        self.top_stage = TopStage::Import;
        let summary = format!(
            "🤖 已驱动 {} 个关节实时联动（当前激活 {} 关节）",
            applied.len(),
            self.phase7.joint_angles.len()
        );
        self.phase7.kinematics_summary = summary.clone();
        self.push_receipt(summary);
        Ok(json!({
            "applied": applied,
            "active_joint_count": self.phase7.joint_angles.len(),
        }))
    }

    pub fn reset_kinematics_pose(&mut self) {
        self.phase7.joint_angles.clear();
        self.last_interference_parts.clear();
        self.phase8.pose_fea_badge = None;
        self.phase9.hardware_stream_badge = None;
        self.phase7.kinematics_summary = "↺ 所有关节已归零（初始装配姿态）".into();
        self.push_receipt(self.phase7.kinematics_summary.clone());
    }

    pub fn jump_to_worst_collision_pose(&mut self) -> bool {
        let Some(sw) = self.phase7.last_sweep.clone() else {
            return false;
        };
        if sw.worst_colliding_parts.is_empty() {
            self.phase7.kinematics_summary = "✓ 全行程动态扫描 0 处新增碰撞，无需跳转".into();
            self.push_receipt(self.phase7.kinematics_summary.clone());
            return false;
        }
        self.ensure_assembled_for_kinematics();
        self.phase7.joint_angles = sw.worst_collision_pose_rad_or_mm.clone();
        self.last_interference_parts.clear();
        for p in &sw.worst_colliding_parts {
            self.last_interference_parts.insert(p.clone());
        }
        if let Some(first) = sw.worst_colliding_parts.first() {
            self.select_part(first);
        }
        self.top_stage = TopStage::Import;
        let pose_desc = self
            .phase7
            .kinematics
            .as_ref()
            .and_then(|m| {
                self.phase7.joint_angles.iter().next().and_then(|(jn, &qv)| {
                    m.joints
                        .iter()
                        .find(|j| j.name == *jn)
                        .map(|j| format!("{} = {}", j.name, j.display_value(qv)))
                })
            })
            .unwrap_or_else(|| "碰撞姿态".into());
        self.phase7.kinematics_summary = format!(
            "🎯 已跳转至最严重动态碰撞姿态：{pose_desc}（红显：{}）",
            sw.worst_colliding_parts.join(" ↔ ")
        );
        self.push_receipt(self.phase7.kinematics_summary.clone());
        true
    }

    /// Synchronous dynamic collision sweep (used by Agent tools & tests; UI uses async wrapper!).
    pub fn run_kinematic_collision_sweep(
        &mut self,
        target_joint: Option<&str>,
        steps_per_joint: usize,
        jump_to_worst: bool,
    ) -> Result<Value, String> {
        let model = self.ensure_urdf_kinematics()?.clone();
        let g = self.graph.as_ref().ok_or("尚未载入模型")?;
        let mut meshes: Vec<(String, Vec<Triangle>)> = Vec::with_capacity(g.parts.len());
        for p in &g.parts {
            if let Some(m) = TriMesh::read_meshbin(Path::new(&p.meshbin_path)) {
                meshes.push((p.part_id.clone(), super::repair::trimesh_to_triangles(&m)));
            }
        }
        let rep = kinematics::sweep_urdf_collisions(
            &model,
            &meshes,
            target_joint,
            steps_per_joint,
            &self.phase7.joint_angles,
        )?;
        self.apply_kinematic_sweep_report(rep.clone(), jump_to_worst);
        serde_json::to_value(&rep).map_err(|e| e.to_string())
    }

    fn apply_kinematic_sweep_report(&mut self, rep: KinematicSweepReport, jump_to_worst: bool) {
        let summary = if rep.all_joints_collision_free {
            format!(
                "✓ 动态运动学扫描通过 · {} 关节 / {} 姿态 · 0 新增碰撞（静态基线重叠 {} 对）",
                rep.joints_swept, rep.total_poses_evaluated, rep.static_zero_pose_overlap_pairs
            )
        } else {
            format!(
                "💥 运动学扫描发现 {}/{} 关节动态碰撞（{} 姿态 · 最严重：{}）",
                rep.dynamic_colliding_joint_count,
                rep.joints_swept,
                rep.total_poses_evaluated,
                rep.worst_colliding_parts.join(" ↔ ")
            )
        };
        self.phase7.last_sweep = Some(rep.clone());
        self.phase7.kinematics_summary = summary.clone();
        self.push_receipt(summary);
        if jump_to_worst && !rep.all_joints_collision_free {
            self.jump_to_worst_collision_pose();
        }
    }

    /// Launch full-range URDF dynamic collision sweep on a background worker thread (non-blocking UI!).
    pub fn start_kinematic_sweep_async(&mut self) -> Result<(), String> {
        if self.phase7.job_active {
            return Err("已有后台任务正在执行，可点击停止取消".into());
        }
        let model = self.ensure_urdf_kinematics()?.clone();
        let g = self.graph.as_ref().ok_or("尚未载入模型")?;
        let part_paths: Vec<(String, String)> = g
            .parts
            .iter()
            .map(|p| (p.part_id.clone(), p.meshbin_path.clone()))
            .collect();
        let base_pose = self.phase7.joint_angles.clone();
        let cancel = Arc::new(AtomicBool::new(false));
        let cancel_worker = Arc::clone(&cancel);
        let (tx, rx) = mpsc::channel();

        self.phase7.job_active = true;
        self.phase7.job_label = "运动学全行程碰撞扫描中…".into();
        self.phase7.job_started_at = Some(Instant::now());
        self.phase7.job_cancel = cancel;
        self.phase7.job_done = Arc::new(AtomicUsize::new(0));
        self.phase7.job_total = Arc::new(AtomicUsize::new(0));
        self.phase7.job_rx = Some(rx);
        self.phase7.kinematics_summary = "⏳ 后台正在扫描全部活动关节运动包络与碰撞…".into();

        std::thread::spawn(move || {
            let mut meshes = Vec::with_capacity(part_paths.len());
            for (pid, path) in part_paths {
                if cancel_worker.load(Ordering::Relaxed) {
                    let _ = tx.send(AsyncJobOutcome::Cancelled("已取消运动学碰撞扫描".into()));
                    SignalToUI::set_ui_signal();
                    return;
                }
                if let Some(m) = TriMesh::read_meshbin(Path::new(&path)) {
                    meshes.push((pid, super::repair::trimesh_to_triangles(&m)));
                }
            }
            if cancel_worker.load(Ordering::Relaxed) {
                let _ = tx.send(AsyncJobOutcome::Cancelled("已取消运动学碰撞扫描".into()));
                SignalToUI::set_ui_signal();
                return;
            }
            let res = kinematics::sweep_urdf_collisions(&model, &meshes, None, 10, &base_pose);
            if cancel_worker.load(Ordering::Relaxed) {
                let _ = tx.send(AsyncJobOutcome::Cancelled("已取消运动学碰撞扫描".into()));
            } else {
                let _ = tx.send(AsyncJobOutcome::KinematicSweep(res));
            }
            SignalToUI::set_ui_signal();
        });
        Ok(())
    }

    pub fn cancel_async_job(&mut self) {
        if self.phase7.job_active {
            let was_kin = self.phase7.job_label.contains("运动学");
            self.phase7.job_cancel.store(true, Ordering::Relaxed);
            self.phase7.job_active = false;
            self.phase7.job_rx = None;
            self.phase7.job_started_at = None;
            self.phase7.job_label.clear();
            if was_kin {
                self.phase7.kinematics_summary = "■ 已取消运动学扫描".into();
            } else {
                self.last_dcad_summary = "■ 已取消后台几何任务".into();
            }
            self.push_receipt("■ 已取消后台计算任务");
        }
    }

    pub fn async_job_progress_label(&self) -> Option<String> {
        if !self.phase7.job_active {
            return None;
        }
        let sec = self
            .phase7
            .job_started_at
            .map_or(0, |t| t.elapsed().as_secs());
        let tot = self.phase7.job_total.load(Ordering::Relaxed);
        let done = self.phase7.job_done.load(Ordering::Relaxed);
        if tot > 0 {
            Some(format!("{} ({done}/{tot} · {sec}s)", self.phase7.job_label))
        } else {
            Some(format!("{} ({sec}s)", self.phase7.job_label))
        }
    }

    pub fn poll_async_job(&mut self) -> bool {
        let Some(rx) = self.phase7.job_rx.as_ref() else {
            return false;
        };
        match rx.try_recv() {
            Ok(outcome) => {
                self.phase7.job_active = false;
                self.phase7.job_rx = None;
                self.phase7.job_started_at = None;
                self.phase7.job_label.clear();
                match outcome {
                    AsyncJobOutcome::KinematicSweep(Ok(rep)) => {
                        self.apply_kinematic_sweep_report(rep, true);
                    }
                    AsyncJobOutcome::KinematicSweep(Err(e)) => {
                        self.phase7.kinematics_summary = format!("运动学扫描失败：{e}");
                        self.push_receipt(self.phase7.kinematics_summary.clone());
                    }
                    AsyncJobOutcome::InterferenceCheck(Ok(rep)) => {
                        self.apply_interference_report(rep);
                    }
                    AsyncJobOutcome::InterferenceCheck(Err(e)) => {
                        self.last_dcad_summary = format!("碰撞检测失败：{e}");
                        self.push_receipt(self.last_dcad_summary.clone());
                    }
                    AsyncJobOutcome::RepairKernelCheck {epoch, result} => {
                        if epoch == self.octos_bridge.project_epoch {
                            let message = match result {
                                Ok(id) => {
                                    self.repair_kernel_status = format!("已验证 · {id}");
                                    format!("修复内核 {id} 自检通过 · 下次修复时自动检查更新")
                                }
                                Err(e) => {
                                    self.repair_kernel_status = "内核检查失败，未改动模型".into();
                                    e
                                }
                            };
                            self.last_dcad_summary = message.clone();
                            self.push_receipt(message);
                        }
                    }
                    AsyncJobOutcome::Subsystem(epoch,revision,result)=>{
                        if epoch==self.octos_bridge.project_epoch{
                            let mut msg=result.unwrap_or_else(|e|format!("选区导出失败 · {e}"));
                            if revision!=self.engineering_fingerprint(){msg=format!("工程已变化，结果仅适用于原版本 · {msg}");}
                            self.sub_editor.message=msg.clone();
                            self.last_dcad_summary=msg.clone();
                            self.push_receipt(msg);
                        }
                    }
                    AsyncJobOutcome::BatchRepair {
                        attempted,
                        epoch,
                        result,
                    } => {
                        self.apply_staged_async_repairs(attempted, epoch, result);
                    }
                    AsyncJobOutcome::DirectCad {
                        part_id,
                        ops,
                        result,
                    } => {
                        self.apply_async_direct_cad(&part_id, &ops, result);
                    }
                    AsyncJobOutcome::Cancelled(msg) => {
                        self.phase7.kinematics_summary = msg.clone();
                        self.last_dcad_summary = msg.clone();
                        self.push_receipt(msg);
                    }
                }
                true
            }
            Err(mpsc::TryRecvError::Empty) => {
                let done = self.phase7.job_done.load(Ordering::Relaxed);
                let sec = self
                    .phase7
                    .job_started_at
                    .map_or(0, |t| t.elapsed().as_secs());
                if (done, sec) != self.phase7.job_last_tick {
                    self.phase7.job_last_tick = (done, sec);
                    true
                } else {
                    false
                }
            }
            Err(mpsc::TryRecvError::Disconnected) => {
                self.phase7.job_active = false;
                self.phase7.job_rx = None;
                self.phase7.job_started_at = None;
                self.phase7.job_label.clear();
                true
            }
        }
    }

    pub fn async_job_elapsed_secs(&self) -> Option<u64> {
        self.phase7
            .job_active
            .then(|| {
                self.phase7
                    .job_started_at
                    .map_or(0, |t| t.elapsed().as_secs())
            })
    }

    /// Compute live column-major Makepad scene delta transforms for all articulated parts!
    pub fn compute_live_part_transforms(&self) -> (HashMap<String, [f32; 16]>, Option<(String, String)>) {
        if self.phase7.joint_angles.is_empty() {
            return (HashMap::new(), None);
        }
        let (Some(model), Some(g)) = (&self.phase7.kinematics, &self.graph) else {
            return (HashMap::new(), None);
        };
        let ab_center = [
            0.5 * (g.bbox_min_mm[0] + g.bbox_max_mm[0]),
            0.5 * (g.bbox_min_mm[1] + g.bbox_max_mm[1]),
            0.5 * (g.bbox_min_mm[2] + g.bbox_max_mm[2]),
        ];
        let ab_span = (g.bbox_max_mm[0] - g.bbox_min_mm[0])
            .max(g.bbox_max_mm[1] - g.bbox_min_mm[1])
            .max(g.bbox_max_mm[2] - g.bbox_min_mm[2])
            .max(10.0);
        let scale = 2.85 / ab_span;

        let link_deltas = model.delta_transforms(&self.phase7.joint_angles);
        let mut out = HashMap::new();
        for p in &g.parts {
            if let Some(link) = kinematics::resolve_part_link(model, &p.part_id) {
                if let Some(tf) = link_deltas.get(link) {
                    out.insert(
                        p.part_id.clone(),
                        tf.to_makepad_world_delta(ab_center, scale),
                    );
                }
            }
        }
        let mut active_desc: Vec<String> = self
            .phase7
            .joint_angles
            .iter()
            .take(2)
            .map(|(jn, &qv)| {
                let val_str = model
                    .joints
                    .iter()
                    .find(|j| j.name == *jn)
                    .map(|j| j.display_value(qv))
                    .unwrap_or_else(|| format!("{qv:.2}"));
                format!("{jn}={val_str}")
            })
            .collect();
        if self.phase7.joint_angles.len() > 2 {
            active_desc.push(format!("+{} 关节", self.phase7.joint_angles.len() - 2));
        }
        let badge = (
            format!("🤖 实时运动学姿态 · {} 关节联动", self.phase7.joint_angles.len()),
            active_desc.join(" · "),
        );
        (out, Some(badge))
    }

    /// Export true Analytic B-Rep AP242 STEP (`PLANE` + `CYLINDRICAL_SURFACE` + `CIRCLE` + `MANIFOLD_SOLID_BREP`).
    pub fn export_analytic_brep_step_part(&mut self, part_id: &str) -> Result<Value, String> {
        let tris = self.read_part_triangles(part_id)?;
        let rep = brep_step::export_analytic_brep_step(&tris, part_id)?;
        let out_dir = paths::v2_cache_dir().join("brep_step");
        std::fs::create_dir_all(&out_dir).map_err(|e| format!("无法创建解析 STEP 目录：{e}"))?;
        let out_path = out_dir.join(format!("{}_brep.step", slug(part_id)));
        std::fs::write(&out_path, &rep.step_content).map_err(|e| format!("写入 STEP 失败：{e}"))?;

        let msg = format!(
            "💎 解析 B-Rep STEP [{part_id}] · {} 平面 + {} 圆柱面 ({:.1}× 压缩 · {:.1} KB) → {}",
            rep.planar_face_count,
            rep.cylindrical_face_count,
            rep.compression_ratio,
            rep.step_size_bytes as f64 / 1024.0,
            out_path.file_name().and_then(|s| s.to_str()).unwrap_or("")
        );
        self.phase7.last_brep_step_path = Some(out_path.clone());
        self.phase7.last_brep_summary = msg.clone();
        self.last_dcad_summary = msg.clone();
        self.phase5.last_interop_summary = msg.clone();
        self.push_receipt(msg);

        Ok(json!({
            "part_id": part_id,
            "path": out_path.display().to_string(),
            "input_triangle_count": rep.input_triangle_count,
            "planar_face_count": rep.planar_face_count,
            "cylindrical_face_count": rep.cylindrical_face_count,
            "freeform_face_count": rep.freeform_face_count,
            "total_advanced_faces": rep.total_advanced_faces,
            "compression_ratio": rep.compression_ratio,
            "recognized_cylinders": rep.recognized_cylinders,
            "step_size_bytes": rep.step_size_bytes,
            "step_sha256": rep.step_sha256,
        }))
    }

    pub fn inspect_part_features(&self, part_id: &str) -> Value {
        if let Some(tree) = self.phase7.feature_trees.get(part_id) {
            serde_json::to_value(tree).unwrap_or_else(|_| json!({ "part_id": part_id, "nodes": [] }))
        } else {
            json!({ "part_id": part_id, "next_id": 1, "nodes": [] })
        }
    }

    /// Suppress or unsuppress a parametric feature node and replay the part's entire feature tree from its base solid!
    pub fn toggle_feature_suppressed(
        &mut self,
        part_id: &str,
        feature_id: u32,
        suppressed: bool,
    ) -> Result<Value, String> {
        let mut tree = self
            .phase7
            .feature_trees
            .get(part_id)
            .cloned()
            .ok_or_else(|| format!("部件 {part_id} 尚无参数化特征历史"))?;
        if !tree.set_suppressed(feature_id, suppressed) {
            return Err(format!("未找到特征 #{feature_id}"));
        }
        // Read original base solid (pre-direct-CAD)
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
        let base_tris = super::repair::trimesh_to_triangles(&base_mesh);
        let replayed = tree.replay(&base_tris)?;

        let action_zh = if suppressed { "抑制" } else { "恢复" };
        let edit_rep = self.commit_edited_part_triangles(
            part_id,
            replayed,
            "feature_tree_replay".into(),
            format!("{action_zh}特征 #{feature_id} 并重放特征树"),
        )?;
        self.phase7.feature_trees.insert(part_id.to_string(), tree.clone());
        Ok(json!({
            "part_id": part_id,
            "feature_id": feature_id,
            "suppressed": suppressed,
            "feature_tree": tree,
            "edit_report": edit_rep,
        }))
    }
}
