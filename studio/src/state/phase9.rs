//! Phase 9 Complete Agent Twin State:
//! 1. Cross-Process Live GUI Twin Bridge (`LiveTwinBridge` loopback IPC server)
//! 2. Persistent Parametric Feature Trees + Unified Human/Agent Action Journal (`.solidproj` + sidecar)
//! 3. Bi-Directional Live Physical Telemetry Twin (Klipper/OctoPrint polling & control + Robot Joint Encoder stream)
//! 4. Unified Non-Blocking Async Worker Pool for Heavy Geometry Kernels (Batch Repair, 31-Part Interference, Direct CAD CSG)

use super::phase7::{AsyncJobOutcome, StagedAsyncRepair};
use super::*;
use crate::cad_loader::{self, TriMesh};
use crate::twin_bridge::LiveTwinBridge;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use solid_geometry::brep_step::PartFeatureTree;
use solid_geometry::cad_ops::{self, CadOp, CadOpResult};
use solid_geometry::measure::{self, InterferenceReport};
use solid_geometry::printer_link::{self, PrinterLiveTelemetry};
use solid_geometry::repair::{self, RepairOptions, RepairStrategy};
use solid_geometry::Triangle;
use std::collections::{BTreeMap, HashMap};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::mpsc::{self, Receiver};
use std::sync::Arc;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct ActionJournalEntry {
    pub seq: u64,
    pub timestamp_unix: u64,
    /// `"human"` | `"agent"` | `"twin_ipc"` | `"hardware"`
    pub actor: String,
    pub action: String,
    pub summary: String,
    #[serde(default)]
    pub args: Value,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct TwinPersistenceBundle {
    pub version: u32,
    pub source_sha256: String,
    #[serde(default)]
    pub feature_trees: BTreeMap<String, PartFeatureTree>,
    #[serde(default)]
    pub joint_angles: HashMap<String, f64>,
    #[serde(default)]
    pub action_journal: Vec<ActionJournalEntry>,
}

pub struct Phase9State {
    pub live_twin: Option<LiveTwinBridge>,
    pub action_journal: Vec<ActionJournalEntry>,
    pub next_journal_seq: u64,
    // Pillar 3: Bi-directional live printer telemetry loop
    pub printer_telemetry_active: bool,
    pub printer_live: Option<PrinterLiveTelemetry>,
    printer_tel_stop: Arc<AtomicBool>,
    printer_tel_rx: Option<Receiver<PrinterLiveTelemetry>>,
    // Pillar 3: Live robot joint encoder stream
    pub hardware_stream_source: String,
    pub hardware_stream_frames: u64,
    pub hardware_stream_badge: Option<(String, String)>,
}

impl Default for Phase9State {
    fn default() -> Self {
        Self {
            live_twin: LiveTwinBridge::start_default(),
            action_journal: Vec::new(),
            next_journal_seq: 1,
            printer_telemetry_active: false,
            printer_live: None,
            printer_tel_stop: Arc::new(AtomicBool::new(false)),
            printer_tel_rx: None,
            hardware_stream_source: String::new(),
            hardware_stream_frames: 0,
            hardware_stream_badge: None,
        }
    }
}

impl Phase9State {
    /// Reset per-project session fields while keeping the cross-process Live Twin IPC socket alive!
    pub fn reset_for_project_switch(&mut self) {
        self.printer_tel_stop.store(true, Ordering::Relaxed);
        self.printer_telemetry_active = false;
        self.printer_tel_rx = None;
        self.printer_live = None;
        self.action_journal.clear();
        self.next_journal_seq = 1;
        self.hardware_stream_source.clear();
        self.hardware_stream_frames = 0;
        self.hardware_stream_badge = None;
    }
}

fn unix_now_secs() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs()
}

fn feature_op_label(op: &CadOp) -> (&'static str, String) {
    match op {
        CadOp::AddPlate { face, thickness_mm, .. } => {
            ("add_plate", format!("加厚板 {face} +{thickness_mm:.1}mm"))
        }
        CadOp::DrillHole { diameter_mm, .. } => ("drill_hole", format!("钻孔 Ø{diameter_mm:.1}mm")),
        CadOp::AddBox { .. } => ("add_box", "加装长方体特征".into()),
        CadOp::CutBox { .. } => ("cut_box", "方槽切除".into()),
        CadOp::AddCylinder { diameter_mm, .. } => {
            ("add_cylinder", format!("加圆柱 Ø{diameter_mm:.1}mm"))
        }
        CadOp::AddRib { thickness_mm, .. } => ("add_rib", format!("加强筋 {thickness_mm:.1}mm")),
        CadOp::TrimPlane { side, .. } => {
            ("trim_plane", format!("平面裁切 {}", side.as_deref().unwrap_or("plane")))
        }
        CadOp::HollowShell { wall_mm, .. } => ("hollow_shell", format!("抽壳壁厚 {wall_mm:.1}mm")),
        CadOp::SplitHalf { axis, .. } => ("split_half", format!("沿 {axis} 轴拆分")),
        CadOp::Translate { .. } => ("translate", "平移变换".into()),
        CadOp::Rotate { .. } => ("rotate", "旋转变换".into()),
        CadOp::Scale { .. } => ("scale", "缩放变换".into()),
    }
}

impl StudioState {
    // ------------------------------------------------------------------------
    // Pillar 2: Unified Human + Agent Action Journal & .solidproj Persistence
    // ------------------------------------------------------------------------

    pub fn record_journal(
        &mut self,
        actor: &str,
        action: &str,
        summary: impl Into<String>,
        args: Value,
    ) {
        let seq = self.phase9.next_journal_seq.max(1);
        self.phase9.next_journal_seq = seq + 1;
        self.phase9.action_journal.push(ActionJournalEntry {
            seq,
            timestamp_unix: unix_now_secs(),
            actor: actor.to_string(),
            action: action.to_string(),
            summary: summary.into(),
            args,
        });
        if self.phase9.action_journal.len() > 256 {
            let drain = self.phase9.action_journal.len() - 256;
            self.phase9.action_journal.drain(0..drain);
        }
    }

    pub fn export_action_journal(&self) -> Value {
        json!({
            "count": self.phase9.action_journal.len(),
            "entries": self.phase9.action_journal,
            "feature_tree_parts": self.phase7.feature_trees.keys().collect::<Vec<_>>(),
            "active_joint_count": self.phase7.joint_angles.len(),
        })
    }

    fn twin_sidecar_path(&self) -> Option<PathBuf> {
        let sha = if !self.workspace.source_sha256.is_empty() {
            self.workspace.source_sha256.as_str()
        } else {
            self.graph
                .as_ref()
                .map(|g| g.loaded_source_sha256.as_str())
                .filter(|s| !s.is_empty())?
        };
        let short: String = sha.chars().take(16).collect();
        Some(paths::v2_cache_dir().join("twin_sidecar").join(format!("{short}.json")))
    }

    fn build_twin_bundle(&self) -> TwinPersistenceBundle {
        let sha = if !self.workspace.source_sha256.is_empty() {
            self.workspace.source_sha256.clone()
        } else {
            self.graph
                .as_ref()
                .map(|g| g.loaded_source_sha256.clone())
                .unwrap_or_default()
        };
        TwinPersistenceBundle {
            version: 1,
            source_sha256: sha,
            feature_trees: self.phase7.feature_trees.clone(),
            joint_angles: self.phase7.joint_angles.clone(),
            action_journal: self.phase9.action_journal.clone(),
        }
    }

    /// Atomically persist Parametric Feature Trees, joint poses, and Human+Agent Action Journal
    /// into `<project>.solidproj/01_brief/twin_state.json` AND workspace sidecar cache!
    pub fn save_twin_persistence(&self) {
        if self.phase7.feature_trees.is_empty()
            && self.phase7.joint_angles.is_empty()
            && self.phase9.action_journal.is_empty()
        {
            return;
        }
        let bundle = self.build_twin_bundle();
        let Ok(bytes) = serde_json::to_vec_pretty(&bundle) else {
            return;
        };
        if let Some(proj_dir) = &self.active_project_dir {
            let p = proj_dir.join("01_brief").join("twin_state.json");
            let _ = solid_domain::storage::atomic_write(&p, &bytes);
        }
        if let Some(sidecar) = self.twin_sidecar_path() {
            let _ = solid_domain::storage::atomic_write(&sidecar, &bytes);
        }
    }

    /// Restore Parametric Feature Trees, joint poses & Action Journal when reopening a saved `.solidproj`!
    pub fn restore_twin_persistence(&mut self) {
        let Some(proj_dir) = &self.active_project_dir else {
            return;
        };
        let path = proj_dir.join("01_brief").join("twin_state.json");
        let Ok(bytes) = std::fs::read(&path) else {
            return;
        };
        let Ok(bundle) = serde_json::from_slice::<TwinPersistenceBundle>(&bytes) else {
            return;
        };
        self.phase7.feature_trees = bundle.feature_trees.clone();
        // Replay every restored parametric feature tree cleanly on top of the freshly reloaded base geometry!
        let mut replayed_parts = 0usize;
        for (pid, tree) in &bundle.feature_trees {
            if !tree.nodes.iter().any(|n| !n.suppressed && !n.ops.is_empty()) {
                continue;
            }
            let Ok(base_tris) = self.read_part_triangles(pid) else {
                continue;
            };
            let Ok(replayed_tris) = tree.replay(&base_tris) else {
                continue;
            };
            let Some(g) = &mut self.graph else {
                break;
            };
            let asm_bbox = (g.bbox_min_mm, g.bbox_max_mm);
            let batch_qty = self.batch_qty;
            if let Some(p) = g.parts.iter_mut().find(|p| p.part_id == *pid) {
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
                let orig_path = PathBuf::from(&p.meshbin_path);
                let out_dir = orig_path
                    .parent()
                    .map(Path::to_path_buf)
                    .unwrap_or_else(|| paths::v2_cache_dir().join("replayed"));
                let _ = std::fs::create_dir_all(&out_dir);
                let digest = solid_geometry::dfm::digest(&replayed_tris);
                let tag: String = digest.chars().take(10).collect();
                let out_path = out_dir.join(format!("{pid}_twin_replay_{tag}.meshbin"));
                if cad_loader::triangles_to_trimesh(&replayed_tris)
                    .write_meshbin(&out_path)
                    .is_ok()
                {
                    let new_metrics = cad_loader::compute_part_metrics(&replayed_tris, pid, Some(asm_bbox));
                    let mut basis = new_metrics.clone();
                    basis.is_tiny_hardware = p.is_purchased();
                    let (recommended, options) =
                        cad_loader::compute_process_options(&basis, pid, batch_qty);
                    let new_path_str = out_path.display().to_string();
                    p.meshbin_path = new_path_str.clone();
                    p.metrics = new_metrics;
                    p.recommended_process = recommended;
                    p.options = options;
                    p.current_price = None;
                    p.fill_quote = None;
                    p.refresh_colors();
                    self.repaired_meshes.insert(pid.clone(), new_path_str);
                    replayed_parts += 1;
                }
            }
        }
        if replayed_parts > 0 {
            self.refresh_tco();
        }
        if !bundle.joint_angles.is_empty() {
            let _ = self.ensure_urdf_kinematics();
            self.phase7.joint_angles = bundle.joint_angles;
        }
        self.phase9.action_journal = bundle.action_journal;
        self.phase9.next_journal_seq = self
            .phase9
            .action_journal
            .iter()
            .map(|e| e.seq)
            .max()
            .unwrap_or(0)
            + 1;
        if !self.phase7.feature_trees.is_empty() {
            let total_nodes: usize = self
                .phase7
                .feature_trees
                .values()
                .map(|t| t.nodes.len())
                .sum();
            self.push_receipt(format!(
                "♻ 已恢复并重放参数化特征树（{} 件 / {} 特征）与 {} 条人机日志",
                self.phase7.feature_trees.len(),
                total_nodes,
                self.phase9.action_journal.len()
            ));
        }
    }

    pub fn live_twin_status_json(&self) -> Value {
        let (active, port, endpoint, handled) = if let Some(b) = &self.phase9.live_twin {
            (
                true,
                Some(b.port),
                Some(b.endpoint_path.display().to_string()),
                b.handled_count(),
            )
        } else {
            (false, None, None, 0)
        };
        json!({
            "live_twin_active": active,
            "port": port,
            "descriptor_path": endpoint,
            "handled_ipc_requests": handled,
            "journal_count": self.phase9.action_journal.len(),
            "persisted_feature_tree_parts": self.phase7.feature_trees.len(),
            "printer_telemetry_active": self.phase9.printer_telemetry_active,
            "printer_live": self.phase9.printer_live,
            "hardware_stream_source": self.phase9.hardware_stream_source,
            "hardware_stream_frames": self.phase9.hardware_stream_frames,
            "async_job_active": self.phase7.job_active,
            "async_job_label": self.async_job_progress_label(),
        })
    }

    // ------------------------------------------------------------------------
    // Pillar 3: Bi-Directional Live Physical Telemetry & Control Twin
    // ------------------------------------------------------------------------

    pub fn toggle_printer_telemetry_twin(&mut self) -> Result<Value, String> {
        if self.phase9.printer_telemetry_active {
            self.stop_printer_telemetry_twin();
            return Ok(json!({ "active": false, "status": "已停止局域网打印机实时遥测" }));
        }
        self.start_printer_telemetry_twin()
    }

    pub fn start_printer_telemetry_twin(&mut self) -> Result<Value, String> {
        let ep = self.phase5.printer_endpoint.clone();
        if ep.host.trim().is_empty() {
            return Err("请先填写局域网打印机 IP:端口 再开启实时遥测孪生".into());
        }
        self.stop_printer_telemetry_twin();
        let stop = Arc::new(AtomicBool::new(false));
        let stop_bg = Arc::clone(&stop);
        let (tx, rx) = mpsc::channel();
        self.phase9.printer_tel_stop = stop;
        self.phase9.printer_tel_rx = Some(rx);
        self.phase9.printer_telemetry_active = true;
        self.phase5.printer_lan_status = format!("📡 正在建立 {} 双向遥测孪生…", ep.host);

        std::thread::Builder::new()
            .name("solid-printer-telemetry".into())
            .spawn(move || {
                while !stop_bg.load(Ordering::Relaxed) {
                    let tel = printer_link::poll_printer_telemetry(&ep);
                    if tx.send(tel).is_err() {
                        break;
                    }
                    SignalToUI::set_ui_signal();
                    for _ in 0..20 {
                        if stop_bg.load(Ordering::Relaxed) {
                            return;
                        }
                        std::thread::sleep(Duration::from_millis(100));
                    }
                }
            })
            .map_err(|e| format!("无法启动打印机遥测线程：{e}"))?;

        self.record_journal(
            "human",
            "printer_telemetry_start",
            format!("开启 {} 实时遥测孪生", self.phase5.printer_endpoint.host),
            json!({"host": self.phase5.printer_endpoint.host, "port": self.phase5.printer_endpoint.effective_port()}),
        );
        Ok(json!({
            "active": true,
            "endpoint": format!("{}:{}", self.phase5.printer_endpoint.host, self.phase5.printer_endpoint.effective_port()),
        }))
    }

    pub fn stop_printer_telemetry_twin(&mut self) {
        self.phase9.printer_tel_stop.store(true, Ordering::Relaxed);
        self.phase9.printer_telemetry_active = false;
        self.phase9.printer_tel_rx = None;
    }

    pub fn poll_printer_telemetry(&mut self) -> bool {
        let Some(rx) = self.phase9.printer_tel_rx.as_ref() else {
            return false;
        };
        let mut latest = None;
        while let Ok(t) = rx.try_recv() {
            latest = Some(t);
        }
        if let Some(tel) = latest {
            self.phase5.printer_lan_status = tel.detail.clone();
            self.phase9.printer_live = Some(tel);
            true
        } else {
            false
        }
    }

    pub fn control_lan_printer(&mut self, action: &str) -> Result<Value, String> {
        let res = printer_link::control_printer(&self.phase5.printer_endpoint, action)?;
        let msg = format!(
            "🎛 打印机指令 [{action}] → HTTP {}",
            res["http_status"].as_u64().unwrap_or(0)
        );
        self.phase5.printer_lan_status = msg.clone();
        self.push_receipt(msg.clone());
        self.record_journal("human", "printer_control", msg, json!({"action": action}));
        Ok(res)
    }

    /// Ingest real-time physical robot joint encoder readings (deg/mm) streamed via Live Twin IPC!
    pub fn ingest_hardware_joint_telemetry(
        &mut self,
        source: &str,
        poses_user_unit: &HashMap<String, f64>,
    ) -> Result<Value, String> {
        let applied = self.set_multi_joint_pose(poses_user_unit)?;
        self.phase9.hardware_stream_source = source.to_string();
        self.phase9.hardware_stream_frames += 1;
        let frames = self.phase9.hardware_stream_frames;
        let title = format!("📡 硬件孪生同步 · {source} (#{frames} 帧)");
        let sub = format!(
            "实时回传 {} 个编码器关节 · 3D 视口零延迟映射",
            self.phase7.joint_angles.len()
        );
        self.phase9.hardware_stream_badge = Some((title.clone(), sub));
        self.record_journal(
            "hardware",
            "joint_telemetry_stream",
            title,
            json!({"source": source, "frame": frames, "joints": poses_user_unit}),
        );
        Ok(json!({
            "ok": true,
            "source": source,
            "frame": frames,
            "applied": applied,
        }))
    }

    // ------------------------------------------------------------------------
    // Pillar 4: Unified Non-Blocking Async Heavy Geometry Worker Pool
    // ------------------------------------------------------------------------

    /// Run whole-assembly watertight repair (including voxel SDF closure) off the UI thread with live k/N progress!
    pub fn start_repair_all_async(&mut self) -> Result<(), String> {
        if self.phase7.job_active {
            return Err("已有后台任务正在执行，可点击停止取消".into());
        }
        let g = self.graph.as_ref().ok_or("尚未载入模型")?;
        let jobs: Vec<(String, PathBuf, bool)> = g
            .parts
            .iter()
            .filter(|p| !p.is_purchased() && !p.metrics.printable_solid())
            .map(|p| (p.part_id.clone(), PathBuf::from(&p.meshbin_path), p.is_purchased()))
            .collect();
        if jobs.is_empty() {
            self.push_receipt("✓ 当前全部制造实体均已水密，无需修复");
            return Ok(());
        }
        let total = jobs.len();
        let asm_bbox = (g.bbox_min_mm, g.bbox_max_mm);
        let batch_qty = self.batch_qty;
        let cancel = Arc::new(AtomicBool::new(false));
        let cancel_bg = Arc::clone(&cancel);
        let done_cnt = Arc::new(AtomicUsize::new(0));
        let done_bg = Arc::clone(&done_cnt);
        let total_cnt = Arc::new(AtomicUsize::new(total));
        let (tx, rx) = mpsc::channel();

        self.phase7.job_active = true;
        self.phase7.job_label = "异步水密修复".into();
        self.phase7.job_started_at = Some(Instant::now());
        self.phase7.job_cancel = cancel;
        self.phase7.job_done = done_cnt;
        self.phase7.job_total = total_cnt;
        self.phase7.job_rx = Some(rx);
        self.last_dcad_summary = format!("⏳ 后台正在修复 {total} 个非水密实体（UI 可正常交互）…");

        std::thread::Builder::new()
            .name("solid-async-repair".into())
            .spawn(move || {
                let opts = RepairOptions {
                    strategy: RepairStrategy::Auto,
                    ..Default::default()
                };
                let mut staged = Vec::with_capacity(total);
                let mut errors = Vec::new();
                for (pid, orig_path, is_purch) in jobs {
                    if cancel_bg.load(Ordering::Relaxed) {
                        let _ = tx.send(AsyncJobOutcome::Cancelled("■ 已取消后台水密修复".into()));
                        SignalToUI::set_ui_signal();
                        return;
                    }
                    let Some(mesh) = TriMesh::read_meshbin(&orig_path) else {
                        errors.push(format!("{pid}: 无法读取网格缓存"));
                        done_bg.fetch_add(1, Ordering::Relaxed);
                        continue;
                    };
                    let tris = super::repair::trimesh_to_triangles(&mesh);
                    match repair::repair_mesh(&tris, opts.clone()) {
                        Ok(res) => {
                            let new_metrics = cad_loader::compute_part_metrics(
                                &res.triangles,
                                &pid,
                                Some(asm_bbox),
                            );
                            let mut basis = new_metrics.clone();
                            basis.is_tiny_hardware = is_purch;
                            let (recommended, options) =
                                cad_loader::compute_process_options(&basis, &pid, batch_qty);
                            let tri_mesh = cad_loader::triangles_to_trimesh(&res.triangles);
                            let digest = solid_geometry::dfm::digest(&res.triangles);
                            let tag: String = digest.chars().take(10).collect();
                            let out_dir = orig_path
                                .parent()
                                .map(Path::to_path_buf)
                                .unwrap_or_else(|| std::env::temp_dir().join("solid-studio-repaired"));
                            let out_path = out_dir.join(format!("{pid}_repaired_{tag}.meshbin"));
                            if let Err(e) = tri_mesh.write_meshbin(&out_path) {
                                errors.push(format!("{pid}: 写入修复网格失败：{e}"));
                            } else {
                                let wt = new_metrics.printable_solid();
                                staged.push(StagedAsyncRepair {
                                    part_id: pid,
                                    new_meshbin_path: out_path.display().to_string(),
                                    new_metrics,
                                    recommended,
                                    options,
                                    repaired_watertight: wt,
                                });
                            }
                        }
                        Err(e) => errors.push(format!("{pid}: {e}")),
                    }
                    done_bg.fetch_add(1, Ordering::Relaxed);
                    SignalToUI::set_ui_signal();
                }
                let _ = tx.send(AsyncJobOutcome::BatchRepair {
                    attempted: total,
                    staged,
                    errors,
                });
                SignalToUI::set_ui_signal();
            })
            .map_err(|e| format!("无法启动后台修复线程：{e}"))?;
        Ok(())
    }

    pub(crate) fn apply_staged_async_repairs(
        &mut self,
        attempted: usize,
        staged: Vec<StagedAsyncRepair>,
        errors: Vec<String>,
    ) {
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
            self.slice_cache.clear();
            self.sla_slice_cache.clear();
            self.active_beads = None;
            self.active_slice_summary = None;
            self.active_fdm_key = None;
            self.fea_cache.complete = false;
            self.refresh_tco();
        }
        let repaired_cnt = staged.iter().filter(|s| s.repaired_watertight).count();
        let rem = self.graph.as_ref().map_or(0, |g| g.invalid_solids());
        let msg = if errors.is_empty() {
            format!(
                "✓ 异步修复完成：{repaired_cnt}/{attempted} 实体已水密（剩余 {rem} 件）· 单台 {}",
                self.unit_budget_label()
            )
        } else {
            format!(
                "✓ 异步修复 {repaired_cnt}/{attempted} 实体（{} 项失败，剩余 {rem} 件）",
                errors.len()
            )
        };
        self.last_dcad_summary = msg.clone();
        self.push_receipt(msg.clone());
        self.record_journal(
            "human",
            "async_repair_all",
            msg,
            json!({"attempted": attempted, "repaired": repaired_cnt}),
        );
    }

    /// Run whole-assembly BVH triangle-triangle interference check on a background thread (zero UI freeze!).
    pub fn start_interference_check_async(&mut self, tolerance_mm: f32) -> Result<(), String> {
        if self.phase7.job_active {
            return Err("已有后台任务正在执行，可点击停止取消".into());
        }
        let g = self.graph.as_ref().ok_or("尚未载入模型")?;
        let part_paths: Vec<(String, String)> = g
            .parts
            .iter()
            .map(|p| (p.part_id.clone(), p.meshbin_path.clone()))
            .collect();
        let cancel = Arc::new(AtomicBool::new(false));
        let cancel_bg = Arc::clone(&cancel);
        let (tx, rx) = mpsc::channel();

        self.phase7.job_active = true;
        self.phase7.job_label = "整机干涉碰撞扫描".into();
        self.phase7.job_started_at = Some(Instant::now());
        self.phase7.job_cancel = cancel;
        self.phase7.job_done = Arc::new(AtomicUsize::new(0));
        self.phase7.job_total = Arc::new(AtomicUsize::new(0));
        self.phase7.job_rx = Some(rx);
        self.last_dcad_summary = "⏳ 后台正在执行整机三角片级碰撞检测…".into();

        std::thread::Builder::new()
            .name("solid-async-interference".into())
            .spawn(move || {
                let mut meshes: Vec<(String, Vec<Triangle>)> = Vec::with_capacity(part_paths.len());
                for (pid, path) in part_paths {
                    if cancel_bg.load(Ordering::Relaxed) {
                        let _ = tx.send(AsyncJobOutcome::Cancelled("■ 已取消整机碰撞扫描".into()));
                        SignalToUI::set_ui_signal();
                        return;
                    }
                    if let Some(m) = TriMesh::read_meshbin(Path::new(&path)) {
                        meshes.push((pid, super::repair::trimesh_to_triangles(&m)));
                    }
                }
                if cancel_bg.load(Ordering::Relaxed) {
                    let _ = tx.send(AsyncJobOutcome::Cancelled("■ 已取消整机碰撞扫描".into()));
                } else {
                    let rep = measure::check_assembly_interference(&meshes, tolerance_mm);
                    let _ = tx.send(AsyncJobOutcome::InterferenceCheck(Ok(rep)));
                }
                SignalToUI::set_ui_signal();
            })
            .map_err(|e| format!("无法启动碰撞检测线程：{e}"))?;
        Ok(())
    }

    pub(crate) fn apply_interference_report(&mut self, rep: InterferenceReport) {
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
                "💥 发现 {hit_n} 对实体干涉（{} 件已 X 光红显 · 最高 {max_tris} 重叠面）",
                self.last_interference_parts.len()
            )
        };
        self.last_dcad_summary = summary.clone();
        self.push_receipt(summary.clone());
        self.record_journal(
            "human",
            "async_interference_check",
            summary,
            json!({"checked_pairs": rep.checked_pairs, "hits": hit_n}),
        );
    }

    /// Run heavy direct CAD ops (hollow_shell / split_half / high-poly CSG) asynchronously off the UI thread!
    pub fn start_direct_cad_async(&mut self, part_id: &str, ops: Vec<CadOp>) -> Result<(), String> {
        if self.phase7.job_active {
            return Err("已有后台任务正在执行，可点击停止取消".into());
        }
        let tris = self.read_part_triangles(part_id)?;
        let pid = part_id.to_string();
        let ops_bg = ops.clone();
        let cancel = Arc::new(AtomicBool::new(false));
        let cancel_bg = Arc::clone(&cancel);
        let (tx, rx) = mpsc::channel();

        self.phase7.job_active = true;
        self.phase7.job_label = "异步直接建模".into();
        self.phase7.job_started_at = Some(Instant::now());
        self.phase7.job_cancel = cancel;
        self.phase7.job_done = Arc::new(AtomicUsize::new(0));
        self.phase7.job_total = Arc::new(AtomicUsize::new(0));
        self.phase7.job_rx = Some(rx);
        self.last_dcad_summary = format!("⏳ 后台正在对 {pid} 执行纯 Rust 布尔/直接建模…");

        std::thread::Builder::new()
            .name("solid-async-dcad".into())
            .spawn(move || {
                if cancel_bg.load(Ordering::Relaxed) {
                    let _ = tx.send(AsyncJobOutcome::Cancelled("■ 已取消直接建模".into()));
                    SignalToUI::set_ui_signal();
                    return;
                }
                let result = cad_ops::apply_cad_ops(&tris, &ops_bg);
                if cancel_bg.load(Ordering::Relaxed) {
                    let _ = tx.send(AsyncJobOutcome::Cancelled("■ 已取消直接建模".into()));
                } else {
                    let _ = tx.send(AsyncJobOutcome::DirectCad {
                        part_id: pid,
                        ops: ops_bg,
                        result,
                    });
                }
                SignalToUI::set_ui_signal();
            })
            .map_err(|e| format!("无法启动直接建模线程：{e}"))?;
        Ok(())
    }

    pub(crate) fn apply_async_direct_cad(
        &mut self,
        part_id: &str,
        ops: &[CadOp],
        result: Result<CadOpResult, String>,
    ) {
        match result {
            Ok(res) => {
                match self.commit_edited_part_triangles(
                    part_id,
                    res.triangles,
                    res.method.clone(),
                    res.summary.clone(),
                ) {
                    Ok(_) => {
                        let tree = self
                            .phase7
                            .feature_trees
                            .entry(part_id.to_string())
                            .or_insert_with(|| PartFeatureTree::new(part_id));
                        for op in ops {
                            let (tag, label) = feature_op_label(op);
                            tree.push(tag, label, vec![op.clone()]);
                        }
                        self.record_journal(
                            "human",
                            "async_direct_cad",
                            format!("直接建模 {part_id}: {}", res.summary),
                            json!({"part_id": part_id, "op_count": ops.len()}),
                        );
                        self.save_twin_persistence();
                    }
                    Err(e) => {
                        self.last_dcad_summary = format!("提交建模结果失败：{e}");
                        self.push_receipt(self.last_dcad_summary.clone());
                    }
                }
            }
            Err(e) => {
                self.last_dcad_summary = format!("异步建模失败：{e}");
                self.push_receipt(self.last_dcad_summary.clone());
            }
        }
    }
}
