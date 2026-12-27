//! The queue receipt and the simulation are distinct. The only link this
//! module can create is Fab's in-memory printer, after an explicit start.
use super::*;
use solid_fab::printer_link as fab;
use std::fs;
use std::sync::Arc;

#[derive(Default)]
pub(super) struct Bay {
    receipt: Option<Receipt>,
    checking: Option<Receiver<Result<Ready, String>>>,
    link: Option<fab::PrinterLink>,
    pending: Option<&'static str>,
    pub(super) detail: String,
    layers: Option<BeadsFile>,
    layer: u32,
    visible: bool,
}

#[derive(Clone)]
pub(super) struct Receipt {
    row: Value,
    position: usize,
    revision: String,
}

pub(super) fn queue_rows() -> Result<Vec<Value>, String> {
    match fs::read(paths::print_bay_dir().join("jobs.json")) {
        Ok(json) => serde_json::from_slice(&json).map_err(|e| format!("虚拟队列记录无效 · {e}")),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(Vec::new()),
        Err(e) => Err(e.to_string()),
    }
}

impl Receipt {
    pub(super) fn check(s: &Sending, response: &Value) -> Result<Self, String> {
        let rows = queue_rows()?;
        let depth = response["queue_depth"].as_u64().ok_or("未提供排队位置")? as usize;
        if depth <= s.previous_count
            || depth > rows.len()
            || response["jobs_db_path"] != json!(paths::print_bay_dir().join("jobs.json"))
            || response["requested_mode"] != "virtual_queue"
            || response["endpoint_reachable"] != false
            || response["file_sha256"] != s.digest
            || response["layer_count"].as_u64().unwrap_or(0) == 0
            || response["progress_pct"].as_f64() != Some(0.)
        {
            return Err("队列回执与提交的文件或机型不符".into());
        }
        let row = &rows[depth - 1];
        if rows.iter().filter(|r| r["job_id"] == response["job_id"]).count() != 1
            || [
                "job_id",
                "file_sha256",
                "file_path",
                "file_size_bytes",
                "printer_profile",
                "layer_count",
                "estimated_duration_min",
                "estimated_material_g",
                "progress_pct",
                "effective_mode",
                "status",
            ]
            .iter()
            .any(|&k| row[k].is_null() || row[k] != response[k])
        {
            return Err("未找到匹配的虚拟队列回执".into());
        }
        Ok(Self {
            row: row.clone(),
            position: depth - 1,
            revision: s.revision.clone(),
        })
    }
}

type Ready = (fab::VirtualSetup, fab::PrintJob, BeadsFile);

struct Review {
    receipt: Receipt,
    path: PathBuf,
    source: PathBuf,
    source_hash: String,
    manifest: PathBuf,
    manifest_hash: String,
    archive: (PathBuf, String),
}

impl Review {
    fn check(self) -> Result<Ready, String> {
        let r = self.receipt;
        let rows = queue_rows()?;
        if rows.get(r.position) != Some(&r.row)
            || rows.iter().filter(|e| e["job_id"] == r.row["job_id"]).count() != 1
        {
            return Err("虚拟队列记录已变更".into());
        }
        if crate::cad_loader::source_digest(&self.source)? != self.source_hash
            || file_digest(&self.archive.0)? != self.archive.1
        {
            return Err("源设计或交付 ZIP 已更改".into());
        }
        let manifest = fs::read(&self.manifest).map_err(|e| e.to_string())?;
        if crate::cad_loader::digest_bytes(&manifest) != self.manifest_hash {
            return Err("交付清单已更改".into());
        }
        let m: Value = serde_json::from_slice(&manifest).map_err(|e| e.to_string())?;
        if m["all_validated"] != true
            || m["revision"] != r.revision
            || m["status"] != "validated"
            || m["pending_parts"] != 0
            || m["release_gates"].as_array().is_none_or(|gates| {
                gates.len() != 8
                    || gates
                        .iter()
                        .enumerate()
                        .any(|(i, g)| g["id"] != format!("G{}", i + 1) || g["passed"] != true)
            })
        {
            return Err("交付签核与队列任务不匹配".into());
        }
        let root = self.manifest.parent().ok_or("缺少交付目录")?;
        let plate = self.path.with_extension("gcode.3mf");
        if m["inputs"]["settings"]["printer"] != "BambuX1C" || r.row["printer_profile"] != "bambu_x1c" {
            return Err("打印包机型与已确认的队列任务不符".into());
        }
        let beads_path = self.path.with_extension("sbd");
        let mut layers = None;
        let mut validated_code = false;
        let mut data = None;
        let mut expected = HashSet::new();
        for entry in m["files"].as_array().ok_or("缺少交付文件")? {
            let filename = entry["relative_path"].as_str().ok_or("缺少文件名")?;
            let path = root.join(filename);
            if entry["validated"] != true
                || !expected.insert(filename)
                || !Path::new(filename)
                    .components()
                    .all(|p| matches!(p, Component::Normal(_)))
                || !fs::symlink_metadata(&path)
                    .is_ok_and(|meta| meta.is_file() && entry["size_bytes"] == meta.len())
            {
                return Err(format!("交付文件无效 · {filename}"));
            }
            let hash = if path == plate && entry["format"] == "GCODE_3MF" && entry["category"] == "fdm" {
                let bytes = fs::read(&path).map_err(|e| e.to_string())?;
                let hash = crate::cad_loader::digest_bytes(&bytes);
                data = Some(bytes);
                hash
            } else if path == beads_path && entry["format"] == "SBD1" && entry["category"] == "fdm" {
                let bytes = fs::read(&path).map_err(|e| e.to_string())?;
                let hash = crate::cad_loader::digest_bytes(&bytes);
                if entry["sha256"] != hash {
                    return Err(format!("切片预览已更改 · {filename}"));
                }
                let beads = BeadsFile::from_bytes(&bytes).ok_or("切片轨迹无法解析")?;
                if r.row["layer_count"] != beads.layer_count || beads.layer_move_counts.contains(&0) {
                    return Err("打印任务与切片层数不匹配".into());
                }
                layers = Some(beads);
                hash
            } else {
                file_digest(&path)?
            };
            if entry["sha256"] != hash {
                return Err(format!("交付文件已更改 · {filename}"));
            }
            if path == self.path
                && entry["format"] == "GCODE"
                && entry["category"] == "fdm"
                && r.row["file_sha256"] == hash
                && r.row["file_path"] == json!(path)
            {
                validated_code = true;
            }
        }
        if !validated_code {
            return Err("队列与交付文件不符".into());
        }
        let bytes = data.ok_or("缺少对应的 3MF 打印包")?;
        let profile = &m["inputs"]["fdm"];
        let (setup, job) = solid_fab::check_virtual_package(
            bytes,
            self.path
                .file_stem()
                .and_then(|s| s.to_str())
                .ok_or("无效的打印文件名")?,
            profile["filament"].as_str().ok_or("缺少耗材")?,
            profile["nozzle_mm"].as_f64().ok_or("缺少喷嘴")? as f32,
            profile["layer_height_mm"].as_f64().ok_or("缺少层高")? as f32,
        )?;
        let code = fab::package_gcode(&setup.model, job.job.bytes())?;
        if r.row["file_sha256"] != crate::cad_loader::digest_bytes(&code) {
            return Err("归档轨迹与已排队的文件不一致".into());
        }
        let beads = layers.ok_or("缺少已签核的逐层轨迹")?;
        if profile["layer_height_mm"].as_f64().map(|n| n as f32) != Some(beads.layer_height_mm)
            || profile["nozzle_mm"].as_f64().map(|n| n as f32) != Some(beads.nozzle_mm)
        {
            return Err("喷嘴或层高与逐层轨迹不符".into());
        }
        Ok((setup, job, beads))
    }
}

impl Bay {
    pub(super) fn acknowledged(&mut self, receipt: Receipt) {
        *self = Self {
            receipt: Some(receipt),
            ..Default::default()
        };
    }

    fn update(&mut self, job: &mut PrinterJobState, snap: Arc<fab::Snapshot>) -> Result<(), String> {
        use fab::JobStage::*;
        if !snap.virtual_printer
            || snap.model != "Bambu Lab X1 Carbon"
            || !matches!(
                snap.status,
                fab::ConnectionStatus::Connecting | fab::ConnectionStatus::Connected
            )
        {
            return Err("虚拟打印连接不可用".into());
        }
        let Some(report) = &snap.job else {
            return Ok(());
        };
        if snap.job_sends != 1
            || Some(report.name.as_str()) != job.file_path.file_stem().and_then(|s| s.to_str())
        {
            return Err("打印机回报的任务不符".into());
        }
        if let Some((command, answer)) = &snap.command {
            if self.pending == Some(*command) && !matches!(answer, fab::CommandState::Pending) {
                self.pending = None;
                if let fab::CommandState::Failed(why) = answer {
                    return Err(format!("控制未执行 · {why}"));
                }
            }
        }
        let (status, label) = match &report.stage {
            Failed(reason) => return Err(reason.clone()),
            Starting => ("preparing", "准备中"),
            Accepted => ("warming", "预热"),
            Printing => ("running", "打印中"),
            Paused => ("paused", "已暂停"),
            Finished => ("finished", "已完成"),
            Cancelled => ("cancelled", "已停止"),
            _ => return Err("虚拟打印机状态不明".into()),
        };
        let state = &snap.state;
        let pct = state.progress.unwrap_or(0.);
        if !pct.is_finite()
            || !(0. ..=100.).contains(&pct)
            || state.total_layers.is_some_and(|n| n != 0 && n != job.layer_count)
            || state.layer.is_some_and(|n| n > job.layer_count)
            || status == "finished" && (pct != 100. || state.layer != Some(job.layer_count))
        {
            return Err("Fab 进度或层数与队列文件不一致".into());
        }
        // The virtual link reports a layer, not an exact nozzle position.
        // Paint the path for that layer without extrapolating from elapsed time.
        self.layer = state.layer.unwrap_or(0);
        if status == "cancelled" {
            self.visible = false;
        }
        let previous = job.status.clone();
        job.status = status.into();
        job.active = report.stage.active();
        job.progress_pct = pct as f32;
        let tray = state
            .trays()
            .find_map(|(_, t)| t.material.as_deref())
            .unwrap_or("—");
        let nozzle = state
            .extruders
            .first()
            .and_then(|e| e.temperature.target)
            .unwrap_or(0.);
        let bed = state.bed.target.unwrap_or(0.);
        self.detail=format!("虚拟打印 · {label} · {pct:.1}% · {}/{} 层\nAMS 1 · {tray} · 喷嘴 {nozzle:.0} °C · 热床 {bed:.0} °C",
                            state.layer.unwrap_or(0),job.layer_count);
        if !job.active {
            self.pending = None;
            self.link = None;
        }
        if previous != status && std::env::var_os("SOLID_CAPTURE_ROOT").is_some() {
            eprintln!("[studio-ready] virtual-{status}");
        }
        Ok(())
    }
}

impl StudioState {
    pub fn virtual_layer_available(&self) -> bool {
        let bay = &self.delivery.bay;
        bay.layer > 0
            && bay.layers.is_some()
            && !self.delivery_stale
            && matches!(
                self.printer_job.status.as_str(),
                "running" | "paused" | "finished"
            )
    }

    pub fn virtual_layer(&self) -> Option<(&BeadsFile, u32)> {
        let bay = &self.delivery.bay;
        if !bay.visible || !self.virtual_layer_available() {
            return None;
        }
        Some((bay.layers.as_ref()?, bay.layer))
    }

    pub fn view_virtual_layer(&mut self, visible: bool) {
        self.delivery.bay.visible = visible && self.virtual_layer_available();
    }

    pub fn virtual_detail(&self) -> &str {
        &self.delivery.bay.detail
    }

    pub fn virtual_pending(&self) -> bool {
        self.delivery.bay.pending.is_some()
    }

    fn virtual_check(&self) -> Result<Review, String> {
        let (allowed, why) = self.can_release_production_pack();
        if !allowed {
            return Err(why);
        }
        let job = &self.printer_job;
        let receipt = self.delivery.bay.receipt.as_ref().ok_or("请先加入虚拟队列")?;
        if job.active
            || job.profile != PrinterProfile::BambuX1C
            || job.profile != self.printer_profile
            || receipt.revision != self.exported_fingerprint
            || receipt.row["job_id"] != job.job_id
            || !matches!(job.status.as_str(), "queued" | "finished" | "cancelled")
        {
            return Err("仅可演练当前交付包的 FDM 队列任务".into());
        }
        let d = self.last_delivery.as_ref().ok_or("交付包不可用")?;
        Ok(Review {
            receipt: receipt.clone(),
            path: job.file_path.clone(),
            source: PathBuf::from(&self.graph.as_ref().ok_or("缺少模型")?.source_path),
            source_hash: self.workspace.source_sha256.clone(),
            manifest: d.manifest_path.clone(),
            manifest_hash: self.delivery.manifest_sha.clone(),
            archive: d.archive.clone().ok_or("缺少交付 ZIP")?,
        })
    }

    pub fn start_virtual(&mut self) -> Result<(), String> {
        let review = self.virtual_check()?;
        let (tx, rx) = mpsc::channel();
        std::thread::Builder::new()
            .name("plate review".into())
            .spawn(move || {
                let _ = tx.send(review.check());
                SignalToUI::set_ui_signal();
            })
            .map_err(|e| e.to_string())?;
        let bay = &mut self.delivery.bay;
        bay.layers = None;
        bay.visible = true;
        bay.layer = 0;
        bay.checking = Some(rx);
        bay.detail = "正在核对清单、3MF 轨迹与 Fab 虚拟机型".into();
        self.printer_job.status = "checking".into();
        self.printer_job.progress_pct = 0.;
        self.printer_job.active = true;
        Ok(())
    }

    pub fn control_virtual(&mut self, operation: &str) -> Result<(), String> {
        let bay = &mut self.delivery.bay;
        let link = bay.link.as_ref().ok_or("请先启动虚拟打印")?;
        if bay.pending.is_some() {
            return Err("请等待虚拟打印机确认".into());
        }
        match (self.printer_job.status.as_str(), operation) {
            ("running" | "warming", "pause") => {
                bay.pending = Some("pause");
                link.send(fab::Command::Pause);
            }
            ("paused", "resume") => {
                bay.pending = Some("resume");
                link.send(fab::Command::Resume);
            }
            ("running" | "warming" | "paused", "stop") => {
                bay.pending = Some("stop");
                link.send(fab::Command::Stop);
            }
            ("running" | "warming", "finish") => {
                bay.pending = Some("finish");
                link.set_virtual_speed(fab::Speed::ToEnd);
            }
            _ => return Err("当前虚拟打印状态不支持此操作".into()),
        }
        Ok(())
    }

    fn tick_bay(&mut self) -> Result<bool, String> {
        if !self.printer_job.active {
            return Ok(false);
        }
        if self.delivery_stale
            || self.printer_profile != self.printer_job.profile
            || self
                .delivery
                .bay
                .receipt
                .as_ref()
                .is_none_or(|r| r.revision != self.exported_fingerprint)
        {
            return Err("设计或机型已变化，虚拟演练已停止".into());
        }
        if let Some(rx) = &self.delivery.bay.checking {
            let result = match rx.try_recv() {
                Ok(result) => result,
                Err(mpsc::TryRecvError::Empty) => return Ok(false),
                Err(_) => Err("虚拟打印校验进程已退出".into()),
            };
            self.delivery.bay.checking = None;
            let (setup, print, layers) = result?;
            if self.engineering_fingerprint() != self.exported_fingerprint {
                return Err("版本已更改，演练未启动".into());
            }
            let link = fab::PrinterLink::virtual_printer(setup);
            link.set_virtual_speed(fab::Speed::Times(20.));
            link.send(fab::Command::Print(print));
            self.delivery.bay.layers = Some(layers);
            self.delivery.bay.link = Some(link);
            self.delivery.bay.detail = "Fab 虚拟打印 · 正在载入已校验的 3MF".into();
            return Ok(true);
        }
        let bay = &mut self.delivery.bay;
        let Some(link) = bay.link.as_mut() else {
            return Err("虚拟演练已失效".into());
        };
        let Some(snap) = link.poll() else {
            return Ok(false);
        };
        bay.update(&mut self.printer_job, snap)?;
        Ok(true)
    }

    pub(in crate::state) fn poll_bay(&mut self) -> bool {
        match self.tick_bay() {
            Ok(changed) => changed,
            Err(reason) => {
                if std::env::var_os("SOLID_CAPTURE_ROOT").is_some() {
                    eprintln!("[studio-failed] virtual-running {reason}");
                }
                self.delivery_error(reason.clone());
                self.reject_print(format!("虚拟演练未通过 · {reason}"));
                true
            }
        }
    }
}
