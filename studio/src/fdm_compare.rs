//! FDM alternatives use real slices. Selecting a preset always reproduces
//! its measured parameters, including the current nozzle and orientation.
use super::*;
use crate::cad_loader::TriMesh;
use std::sync::{
    atomic::{AtomicBool, Ordering},
    Arc,
};

impl FdmVariant {
    pub fn profile(self, nozzle_mm: f32) -> (FdmFilament, SliceParams) {
        let (filament, layer_height_mm, infill_pct, pattern, wall_loops, support_enabled) = match self {
            Self::StrengthPetgCf => (FdmFilament::PetgCf, 0.20, 30., "gyroid", 4, true),
            Self::FastDraftPla => (FdmFilament::PlaPlus, 0.28, 15., "grid", 2, false),
            Self::FineDetail => (FdmFilament::PlaPlus, 0.16, 20., "gyroid", 3, true),
        };
        (
            filament,
            SliceParams {
                layer_height_mm,
                nozzle_mm,
                infill_pct,
                infill_pattern: pattern.into(),
                wall_loops,
                support_enabled,
                tree_support: false,
            },
        )
    }
    fn name(self) -> &'static str {
        match self {
            Self::StrengthPetgCf => "F-A 强化",
            Self::FastDraftPla => "F-B 快速",
            Self::FineDetail => "F-C 精细",
        }
    }
    fn index(self) -> usize {
        match self {
            Self::StrengthPetgCf => 0,
            Self::FastDraftPla => 1,
            Self::FineDetail => 2,
        }
    }
}

type Outcome = Result<FabSliceSummary, String>;

struct PresetResult {
    index: usize,
    key: SliceCacheKey,
    measured: Result<(Option<BeadsFile>, FabSliceSummary), String>,
}

#[derive(Default)]
pub(super) struct Comparison {
    group: Option<(String, String, u16, u32, PrinterProfile)>,
    rows: [Option<Outcome>; 3],
    rx: Option<Receiver<PresetResult>>,
    cancelled: Arc<AtomicBool>,
}
impl Drop for Comparison {
    fn drop(&mut self) {
        self.cancelled.store(true, Ordering::Release);
    }
}

impl StudioState {
    pub fn preset_matches(&self, variant: FdmVariant) -> bool {
        let (material, params) = variant.profile(self.slice_params.nozzle_mm);
        self.fdm_filament == material && self.slice_params == params
    }

    fn comparison_group(&self) -> Option<(String, String, u16, u32, PrinterProfile)> {
        let key = self.active_fdm_key.as_ref()?;
        Some((
            self.selected_part_id.clone(),
            key.mesh_sha256.clone(),
            key.orientation_deg,
            self.slice_params.nozzle_mm.to_bits(),
            self.printer_profile,
        ))
    }

    pub fn preset_result(&self, variant: FdmVariant) -> Option<&Outcome> {
        if self.comparison_group() != self.comparison.group {
            return None;
        }
        self.comparison.rows[variant.index()].as_ref()
    }

    pub fn preset_label(&self, variant: FdmVariant) -> String {
        let (filament, params) = variant.profile(self.slice_params.nozzle_mm);
        if matches!(self.fdm_preview(), FdmPreview::Blocked(_)) {
            return format!("{} · {:.2} / {:.0}% · {}", variant.name(), params.layer_height_mm,
                params.infill_pct, filament.label().split_whitespace().next().unwrap_or(""));
        }
        let result = if self.preset_matches(variant) && self.current_fdm_slice() {
            self.active_slice_summary.as_ref().map(Ok)
        } else {
            self.preset_result(variant).map(|r| r.as_ref())
        };
        let cost = match result {
            Some(Ok(summary)) => format!(
                "¥{:.2} · {:.1} 分",
                summary.usage().unit_cny(0., self.batch_qty),
                summary.print_time_min
            ),
            Some(Err(_)) => "无法切片".into(),
            None if self.preset_matches(variant) && self.slicing_in_progress() => "切片中".into(),
            None if self.preset_matches(variant) && matches!(self.fdm_preview(), FdmPreview::Failed(_)) => "切片失败".into(),
            None if self.slicing_in_progress() || self.current_fdm_slice() => "待切片".into(),
            _ => "未验证".into(),
        };
        format!(
            "{} · {:.2} / {:.0}% · {cost}",
            variant.name(),
            params.layer_height_mm,
            params.infill_pct
        )
    }

    pub(super) fn poll_comparison(&mut self) -> bool {
        if self.top_stage != TopStage::Adapt
            || self.adapt_process != AdaptProcess::Fdm
            || self.adapt_sub_tab != AdaptSubTab::ProcessSim
            || !self.current_fdm_slice()
        {
            if self.comparison.rx.is_some() {
                self.comparison = Comparison::default();
            }
            return false;
        }
        let group = self.comparison_group();
        if self.comparison.group != group {
            let Some(part) = self.active_part() else {
                return false;
            };
            let path = PathBuf::from(&part.meshbin_path);
            let id = part.part_id.clone();
            let Some(key) = &self.active_fdm_key else { return false; };
            let angle = key.orientation_deg;
            let digest = key.mesh_sha256.clone();
            self.comparison = Comparison::default();
            self.comparison.group = group;
            let mut pending = Vec::new();
            for variant in [
                FdmVariant::StrengthPetgCf,
                FdmVariant::FastDraftPla,
                FdmVariant::FineDetail,
            ] {
                let index = variant.index();
                let (material, params) = variant.profile(self.slice_params.nozzle_mm);
                let key = match SliceCacheKey::from_digest(
                    &id,
                    &digest,
                    &self.workspace.source_sha256,
                    &params,
                    material.label().split_whitespace().next().unwrap_or(""),
                    self.printer_profile.id(),
                    angle,
                ) {
                    Ok(k) => k,
                    Err(e) => {
                        self.comparison.rows[index] = Some(Err(e));
                        continue;
                    }
                };
                if self.active_fdm_key.as_ref() == Some(&key) {
                    self.comparison.rows[index] = self.active_slice_summary.clone().map(Ok);
                } else if let Some((_, s)) = self.slice_cache.get(&key) {
                    self.comparison.rows[index] = Some(Ok(s.clone()));
                } else {
                    pending.push((index, key, params));
                }
            }
            if !pending.is_empty() {
                let (tx, rx) = mpsc::sync_channel(1);
                self.comparison.rx = Some(rx);
                let cancel = self.comparison.cancelled.clone();
                std::thread::spawn(move || {
                    if cancel.load(Ordering::Acquire) {
                        return;
                    }
                    // Decode and verify one snapshot for the group off the UI thread.
                    let snapshot = TriMesh::read_hashed_meshbin(&path);
                    for (i, key, params) in pending {
                        if cancel.load(Ordering::Acquire) {
                            break;
                        }
                        let result = (|| {
                            let (mesh, measured) = snapshot.as_ref().ok_or("网格未就绪")?;
                            if measured != &key.mesh_sha256 {
                                return Err("网格已改变".into());
                            }
                            let (beads, s) =
                                crate::fab_beads::run_slice(&id, &path, mesh, &params, &key, "presets",
                                    &|| cancel.load(Ordering::Acquire), &|_| {})?;
                            // Don't queue large previews behind an occupied UI.
                            Ok(((beads.segments.len() <= 500_000).then_some(beads), s))
                        })();
                        if tx.send(PresetResult { index: i, key, measured: result }).is_err() {
                            break;
                        }
                        SignalToUI::set_ui_signal();
                    }
                });
            } else if std::env::var_os("SOLID_CAPTURE_ROOT").is_some() {
                eprintln!("[studio-ready] presets");
            }
            return true;
        }
        if let Some(rx) = &self.comparison.rx {
            match rx.try_recv() {
                Ok(PresetResult { index, key, measured }) => {
                    // Reuse the already decoded paths only under their exact mesh,
                    // material, machine, orientation and slicing parameters.
                    let result = measured.map(|(beads, summary)| {
                        if let Some(beads) = beads {
                            self.slice_cache.insert(key, (beads, summary.clone()));
                        }
                        summary
                    });
                    self.comparison.rows[index] = Some(result);
                    if self.comparison.rows.iter().all(|r| r.is_some()) {
                        self.comparison.rx = None;
                        if std::env::var_os("SOLID_CAPTURE_ROOT").is_some() {
                            eprintln!("[studio-ready] presets");
                        }
                    }
                    return true;
                }
                Err(mpsc::TryRecvError::Disconnected) => {
                    self.comparison.rx = None;
                    for r in &mut self.comparison.rows {
                        if r.is_none() {
                            *r = Some(Err("切片中断".into()));
                        }
                    }
                    return true;
                }
                _ => {}
            }
        }
        false
    }
}
