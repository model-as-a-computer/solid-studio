//! ADR-14 virtual printing. Slicing a review plate cannot approve a release.
#[path = "review_plate.rs"]
mod review_plate;
pub use review_plate::{slice_review_plate, PlateSource};
use solid_domain::{
    resolve_solidworks_home, AmsTray, PrintPlateManifest, PrinterDeviceInfo, PrinterJobStatus,
};
use std::path::{Path, PathBuf};
use thiserror::Error;
const SM3D_MAGIC: &[u8; 4] = b"SM3D";
const SM3D_VERSION: u32 = 1;

#[derive(Debug, Error)]
pub enum PrintBayError {
    #[error("confirmation_required: physical or virtual print start requires explicit confirmed=true after reviewing 8-Gate and first-layer checks")]
    ConfirmationRequired {
        printer_id: String,
        plate_job_path: String,
    },
    #[error("eight_gates_not_passed: 8-Gate signoff must pass 8/8 before sending print job")]
    EightGatesNotPassed,
    #[error(
        "first_layer_check_failed: first-layer adhesion check failed; resolve overhangs before printing"
    )]
    FirstLayerUnsafe,
    #[error("printer_not_found: unknown printer_id '{0}'")]
    PrinterNotFound(String),
    #[error("invalid_tray: AMS tray index {0} out of range")]
    InvalidTray(usize),
    #[error("invalid_action: unsupported printer action '{0}'")]
    InvalidAction(String),
    #[error("virtual_job_invalid: {0}")]
    Job(String),
    #[error("slice_error: {0}")]
    Slice(String),
}

impl PrintBayError {
    pub fn error_code(&self) -> &'static str {
        match self {
            Self::ConfirmationRequired { .. } => "confirmation_required",
            Self::EightGatesNotPassed => "eight_gates_not_passed",
            Self::FirstLayerUnsafe => "first_layer_check_failed",
            Self::PrinterNotFound(_) => "printer_not_found",
            Self::InvalidTray(_) => "invalid_tray",
            Self::InvalidAction(_) => "invalid_action",
            Self::Slice(_) => "slice_error",
            Self::Job(_) => "virtual_job_invalid",
        }
    }

    pub fn to_structured_json(&self) -> serde_json::Value {
        match self {
            Self::ConfirmationRequired {
                printer_id,
                plate_job_path,
            } => serde_json::json!({
                "error_code": "confirmation_required",
                "message": self.to_string(),
                "printer_id": printer_id,
                "plate_job_path": plate_job_path,
                "required_action": "Re-invoke printer_send_and_start with confirmed=true after user confirmation",
            }),
            other => serde_json::json!({
                "error_code": other.error_code(),
                "message": other.to_string(),
            }),
        }
    }
}

pub type PrintResult<T> = std::result::Result<T, PrintBayError>;

/// Default portable output directory for Direct 3D Print Bay artifacts (`$SOLIDWORKS_HOME/out/print_bay`).
pub fn default_print_bay_out_dir() -> PathBuf {
    resolve_solidworks_home().join("out/print_bay")
}

/// Retain the direct Rust entry point for callers with the actual reference
/// assembly. The quoted TCO belongs to the BOM, not a slice simulation.
pub fn slice_adora_14_plate(
    out_dir: &Path,
    printer_id: &str,
    material: &str,
    layer_height_mm: f64,
    part_filter: Option<&[String]>,
    _robot_tco_cny: f64,
) -> PrintResult<PrintPlateManifest> {
    slice_review_plate(out_dir, printer_id, material, layer_height_mm, part_filter, PlateSource::AdoraExample)
}

use fab::model::TrayId;
use solid_fab::printer_link as fab;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

const DEVICE: &str = "bambu_x1c_virtual";
const VIRTUAL_AMS: [(&str, &str, u32); 4] = [
    ("PETG", "深灰", 0x485564),
    ("PLA+", "白", 0xe8e8e8),
    ("PETG-CF", "深橙", 0xeb8a34),
    ("PA12-CF", "黑", 0x1e2430),
];

fn printer() -> PrinterDeviceInfo {
    let ams_trays = VIRTUAL_AMS
        .iter()
        .enumerate()
        .map(|(i, &(material, color, rgb))| {
            let spec = solid_fab::filament(material).expect("virtual tray preset");
            AmsTray {
                tray_index: i + 1,
                label: format!("#{} {material} {color}", i + 1),
                material: material.into(),
                color_name: color.into(),
                color_hex: format!("#{rgb:06x}"),
                remaining_grams: 1000.,
                nozzle_temp_c: spec.hotend.parse().unwrap(),
                bed_temp_c: spec.bed.parse().unwrap(),
            }
        })
        .collect();
    PrinterDeviceInfo {
        printer_id: DEVICE.into(),
        name: "Fab · 虚拟 X1C".into(),
        model: "Bambu Lab X1 Carbon".into(),
        protocol: "Fab VirtualLink".into(),
        is_virtual: true,
        online: true,
        bed_mm: [256.; 3],
        nozzle_current_c: 0.,
        nozzle_target_c: 0.,
        bed_current_c: 0.,
        bed_target_c: 0.,
        state: "Idle".into(),
        active_tray_index: 0,
        ams_trays,
    }
}

struct Run {
    link: fab::PrinterLink,
    layer_height: f64,
    status: PrinterJobStatus,
}

impl Run {
    fn active(&self) -> bool {
        matches!(
            self.status.state.as_str(),
            "Starting" | "Heating" | "Printing" | "Paused"
        )
    }

    fn update(&mut self) -> PrintResult<()> {
        use fab::JobStage::*;
        let Some(snap) = self.link.poll() else {
            return Ok(());
        };
        if !snap.virtual_printer
            || snap.model != "Bambu Lab X1 Carbon"
            || !matches!(
                snap.status,
                fab::ConnectionStatus::Connected | fab::ConnectionStatus::Connecting
            )
        {
            return Err(PrintBayError::Job("Virtual printer disconnected".into()));
        }
        let Some(job) = &snap.job else { return Ok(()) };
        let s = &mut self.status;
        if snap.job_sends != 1 || s.job_name.as_deref() != Some(job.name.as_str()) {
            return Err(PrintBayError::Job("Reply does not belong to this job".into()));
        }
        if let Some((_, fab::CommandState::Failed(reason))) = &snap.command {
            return Err(PrintBayError::Job(reason.clone()));
        }
        let (state, action) = match &job.stage {
            Starting => ("Starting", "准备中"),
            Accepted => ("Heating", "预热"),
            Printing => ("Printing", "正在演练"),
            Paused => ("Paused", "已暂停"),
            Finished => ("Completed", "演练完成"),
            Cancelled => ("Cancelled", "已停止"),
            Failed(e) => return Err(PrintBayError::Job(e.clone())),
            _ => return Err(PrintBayError::Job("Unrecognized virtual print stage".into())),
        };
        let fields = &snap.state;
        let n = fields.layer.unwrap_or(0);
        let pct = fields.progress.unwrap_or(0.);
        if !(0.0..=100.).contains(&pct)
            || n > s.total_layers
            || fields.total_layers.is_some_and(|v| v != 0 && v != s.total_layers)
            || state == "Completed" && (pct != 100. || n != s.total_layers)
        {
            return Err(PrintBayError::Job(
                "Plate layers or progress do not match the Fab report".into(),
            ));
        }
        s.state = state.into();
        s.current_layer = n;
        s.current_z_mm = (self.layer_height * n as f64 * 1000.).round() / 1000.;
        s.progress_pct = pct;
        s.remaining_min = fields.remaining_minutes.unwrap_or(0.).ceil() as u32;
        s.nozzle_current_c = fields
            .extruders
            .first()
            .and_then(|e| e.temperature.current)
            .unwrap_or(0.);
        s.nozzle_target_c = fields
            .extruders
            .first()
            .and_then(|e| e.temperature.target)
            .unwrap_or(0.);
        s.bed_current_c = fields.bed.current.unwrap_or(0.);
        s.bed_target_c = fields.bed.target.unwrap_or(0.);
        s.message = format!("虚拟打印 · {action} · {n}/{} 层 · 未连接实体机", s.total_layers);
        Ok(())
    }

    // Wait for a real device event, never substitute the requested progress
    // or a success string for the printer's acknowledgement.
    fn wait(&mut self, done: impl Fn(&PrinterJobStatus) -> bool) -> PrintResult<PrinterJobStatus> {
        let deadline = Instant::now() + Duration::from_secs(30);
        loop {
            self.update()?;
            if done(&self.status) {
                return Ok(self.status.clone());
            }
            if !self.active() {
                return Err(PrintBayError::Job(self.status.message.clone()));
            }
            if Instant::now() > deadline {
                return Err(PrintBayError::Job("Fab did not acknowledge in 30 seconds".into()));
            }
            std::thread::sleep(Duration::from_millis(8));
        }
    }
}

#[derive(Clone, Default)]
pub struct VirtualPrinterSession {
    run: Arc<Mutex<Option<Run>>>,
}

impl std::fmt::Debug for VirtualPrinterSession {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("VirtualPrinterSession")
            .field("device", &DEVICE)
            .finish()
    }
}

impl VirtualPrinterSession {
    pub fn list_devices(&self, include_virtual: bool) -> Vec<PrinterDeviceInfo> {
        if !include_virtual {
            return vec![];
        }
        let mut p = printer();
        if let Ok(mut active) = self.run.lock() {
            if let Some(run) = active.as_mut() {
                if run.update().is_err() {
                    p.online = false;
                    p.state = "Unavailable".into();
                } else {
                    let s = &run.status;
                    p.nozzle_current_c = s.nozzle_current_c;
                    p.nozzle_target_c = s.nozzle_target_c;
                    p.bed_current_c = s.bed_current_c;
                    p.bed_target_c = s.bed_target_c;
                    p.state = s.state.clone();
                    p.active_tray_index = s.ams_tray_index;
                }
            }
        }
        vec![p]
    }

    pub fn send_and_start(
        &mut self,
        printer_id: &str,
        plate_job_path: &str,
        ams_tray_index: usize,
        confirmed: bool,
        approval: Option<(&str, &str)>,
    ) -> PrintResult<PrinterJobStatus> {
        if !confirmed {
            return Err(PrintBayError::ConfirmationRequired {
                printer_id: printer_id.into(),
                plate_job_path: plate_job_path.into(),
            });
        }
        if printer_id != DEVICE {
            return Err(PrintBayError::PrinterNotFound(printer_id.into()));
        }
        let Some((digest, revision)) = approval else {
            return Err(PrintBayError::EightGatesNotPassed);
        };
        let mut active = self.run.lock().map_err(|e| PrintBayError::Job(e.to_string()))?;
        if let Some(run) = active.as_mut() {
            run.update()?;
            if run.active() {
                return Err(PrintBayError::Job(
                    "Finish or stop the active virtual job first".into(),
                ));
            }
        }
        let plate = Path::new(plate_job_path);
        let manifest = plate
            .parent()
            .and_then(Path::parent)
            .ok_or(PrintBayError::EightGatesNotPassed)?
            .join("manifest.json");
        let code = plate.with_extension("");
        if plate != code.with_extension("gcode.3mf")
            || code.extension().and_then(|s| s.to_str()) != Some("gcode")
        {
            return Err(PrintBayError::Job("Select the issued .gcode.3mf file".into()));
        }
        let mut job = crate::release::checked_plate(&manifest, digest, revision, &code, "bambu_x1c")
            .map_err(PrintBayError::Job)?;
        let p = printer();
        let tray = p
            .ams_trays
            .iter()
            .find(|t| t.tray_index == ams_tray_index)
            .ok_or(PrintBayError::InvalidTray(ams_tray_index))?;
        if tray.material != job.profile.filament {
            return Err(PrintBayError::Job(format!(
                "Tray {} has {}, expected {}",
                ams_tray_index, tray.material, job.profile.filament
            )));
        }
        job.setup.trays = VIRTUAL_AMS
            .iter()
            .enumerate()
            .map(|(i, &(material, _, rgb))| fab::VirtualTray {
                id: TrayId {
                    ams: 0,
                    slot: i as u8,
                },
                head: 0,
                material: Some(material.into()),
                colour: Some(rgb),
            })
            .collect();
        job.print.trays = vec![Some(TrayId {
            ams: 0,
            slot: (ams_tray_index - 1) as u8,
        })];
        if let Some(reason) = fab::job::preflight(&fab::virtual_link::report(&job.setup), &job.print) {
            return Err(PrintBayError::Job(reason));
        }
        let link = fab::PrinterLink::virtual_printer(job.setup);
        link.send(fab::Command::Print(job.print));
        let mut run = Run {
            link,
            layer_height: job.profile.layer_height_mm as f64,
            status: PrinterJobStatus {
                printer_id: DEVICE.into(),
                printer_name: p.name,
                state: "Starting".into(),
                job_name: code.file_stem().map(|v| v.to_string_lossy().into_owned()),
                plate_job_path: Some(plate_job_path.into()),
                ams_tray_index,
                ams_material: tray.material.clone(),
                current_layer: 0,
                total_layers: job.layers,
                current_z_mm: 0.,
                progress_pct: 0.,
                remaining_min: 0,
                nozzle_current_c: 0.,
                nozzle_target_c: 0.,
                bed_current_c: 0.,
                bed_target_c: 0.,
                first_layer_ok: true,
                eight_gates_passed: true,
                message: String::new(),
            },
        };
        let result = run.wait(|s| s.state == "Printing" || s.state == "Completed")?;
        *active = Some(run);
        Ok(result)
    }

    pub fn control_status(
        &mut self,
        printer_id: &str,
        action: &str,
        target_layer: Option<u32>,
    ) -> PrintResult<PrinterJobStatus> {
        if printer_id != DEVICE {
            return Err(PrintBayError::PrinterNotFound(printer_id.into()));
        }
        let mut active = self.run.lock().map_err(|e| PrintBayError::Job(e.to_string()))?;
        let run = active
            .as_mut()
            .ok_or_else(|| PrintBayError::Job("No virtual job in this session".into()))?;
        run.update()?;
        let state = run.status.state.as_str();
        let (command, expected) = match action {
            "status" => return Ok(run.status.clone()),
            "pause" if state == "Printing" => (fab::Command::Pause, "Paused"),
            "resume" if state == "Paused" => (fab::Command::Resume, "Printing"),
            "stop" if run.active() => (fab::Command::Stop, "Cancelled"),
            "advance_sim" if state == "Printing" => {
                let total = run.status.total_layers;
                let n = target_layer.unwrap_or(total);
                if n <= run.status.current_layer || n > total {
                    return Err(PrintBayError::InvalidAction(
                        "Select a later layer within this job".into(),
                    ));
                }
                // Intermediate targets are lower bounds, observed via Fab.
                let speed = if n == total {
                    fab::Speed::ToEnd
                } else {
                    fab::Speed::Times(200.)
                };
                run.link.set_virtual_speed(speed);
                let reply = run.wait(|s| s.state == "Completed" || (n < total && s.current_layer >= n));
                run.link.set_virtual_speed(fab::Speed::Times(1.));
                return reply;
            }
            _ => return Err(PrintBayError::InvalidAction(format!("{action} in {state}"))),
        };
        run.link.send(command);
        run.wait(|s| s.state == expected)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fabricated_paths_and_missing_approval_cannot_start_a_job() {
        let mut vp = VirtualPrinterSession::default();
        let counters = fab::entry_counts();
        assert!(vp.list_devices(false).is_empty());
        assert_eq!(vp.list_devices(true).len(), 1);
        assert_eq!(
            vp.send_and_start(DEVICE, "invented.gcode.3mf", 1, false, None)
                .unwrap_err()
                .error_code(),
            "confirmation_required"
        );
        assert_eq!(
            vp.send_and_start(DEVICE, "invented.gcode.3mf", 1, true, None)
                .unwrap_err()
                .error_code(),
            "eight_gates_not_passed"
        );
        assert!(vp
            .send_and_start(
                DEVICE,
                "nowhere/02_fdm/fake.gcode.3mf",
                1,
                true,
                Some(("bad", "bad"))
            )
            .is_err());
        assert!(vp.control_status(DEVICE, "pause", None).is_err());
        assert_eq!(vp.list_devices(true)[0].state, "Idle");
        assert_eq!(counters, fab::entry_counts());
    }
}
