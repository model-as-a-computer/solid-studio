use super::*;
use std::time::Instant;

type CachedSlice = (BeadsFile, FabSliceSummary);

/// At most eight entries. The most recently displayed or computed preview
/// is last. Retire only enough older entries to fit the next result.
#[derive(Default)]
pub(super) struct PreviewCache {
    entries: Vec<(SliceCacheKey, CachedSlice)>,
}

impl PreviewCache {
    const LIMIT: usize = 8;
    const MOVES: usize = 3_000_000;

    pub(super) fn clear(&mut self) {
        self.entries.clear();
    }

    pub(super) fn get(&self, key: &SliceCacheKey) -> Option<&CachedSlice> {
        self.entries.iter().find(|(k, _)| k == key).map(|(_, value)| value)
    }

    pub(super) fn recall(&mut self, key: &SliceCacheKey) -> Option<CachedSlice> {
        let index = self.entries.iter().position(|(k, _)| k == key)?;
        let entry = self.entries.remove(index);
        let result = entry.1.clone();
        self.entries.push(entry);
        Some(result)
    }

    pub(super) fn insert(&mut self, key: SliceCacheKey, value: CachedSlice) {
        let moves = value.0.segments.len();
        // An unusually large stream is only held by the current viewport.
        if moves > 2_000_000 {
            return;
        }
        self.entries.retain(|(k, _)| k != &key);
        let mut total = moves;
        let mut keep = 0;
        for (_, (beads, _)) in self.entries.iter().rev().take(Self::LIMIT - 1) {
            total += beads.segments.len();
            if total > Self::MOVES {
                break;
            }
            keep += 1;
        }
        self.entries.drain(..self.entries.len() - keep);
        self.entries.push((key, value));
    }
}

/// Only a request actually handed to the worker owns a running clock.
#[derive(Default)]
pub(super) enum FdmJob {
    #[default]
    Idle,
    Running {
        part: String,
        started: Instant,
        seconds: u64,
        stage: Option<solid_fab::SliceStage>,
    },
    Failed { part: String, reason: String },
}

/// The sidebar, viewport controls and review action must agree, even when
/// the last receipt is replaced or a worker result arrives out of order.
#[derive(Clone, Copy)]
pub enum FdmPreview<'a> {
    Idle,
    Blocked(Option<usize>),
    Running(u64),
    Failed(&'a str),
    Ready(&'a FabSliceSummary),
}

impl FdmPreview<'_> {
    pub fn explanation(self) -> Option<String> {
        match self {
            Self::Blocked(Some(n)) if n > 0 => Some(format!(
                "网格有 {n} 条边未正确配对。请修复开口、重叠面或面朝向后重新导入。"
            )),
            Self::Blocked(_) => Some("网格未闭合或体积无效。请修复实体后重新导入。".into()),
            Self::Failed(reason) => Some(reason.to_owned()),
            _ => None,
        }
    }
}

impl StudioState {
    /// Offer an explicit navigation target when the current visual is open.
    /// Check the same route as the tab, including a locked unit. The new
    /// part still needs a real slice.
    pub fn fdm_alternative(&self) -> Option<&PartNode> {
        if self.top_stage != TopStage::Adapt || self.adapt_process != AdaptProcess::Fdm
            || self.adapt_scope != AdaptScopeMode::SinglePart || self.adapt_sub_tab != AdaptSubTab::ProcessSim
            || !matches!(self.fdm_preview(), FdmPreview::Blocked(_)) || self.reviewing_prints()
        {
            return None;
        }
        let parts = &self.graph.as_ref()?.parts;
        let index = parts.iter().position(|p| p.part_id == self.selected_part_id)?;
        parts[index + 1..].iter().chain(&parts[..index])
            .find(|p| self.availability_for(p).allows(AdaptProcess::Fdm))
    }

    pub fn slicing_in_progress(&self) -> bool {
        matches!(self.fdm_job, FdmJob::Running { .. })
    }

    pub fn fdm_stage_label(&self) -> &'static str {
        use solid_fab::SliceStage;
        match self.fdm_job {
            FdmJob::Running { stage: Some(SliceStage::Planning), .. } => "规划刀路",
            FdmJob::Running { stage: Some(SliceStage::Writing), .. } => "生成打印指令",
            FdmJob::Running { stage: Some(SliceStage::Encoding), .. } => "编码并校验路径",
            FdmJob::Running { stage: None, .. } => "检查网格",
            _ => "",
        }
    }

    pub fn fdm_preview(&self) -> FdmPreview<'_> {
        let Some(p) = self.active_part() else { return FdmPreview::Idle };
        if !p.metrics.printable_solid() {
            return FdmPreview::Blocked(p.metrics.boundary_edges);
        }
        match &self.fdm_job {
            FdmJob::Running { part, seconds, .. } if *part == p.part_id => return FdmPreview::Running(*seconds),
            FdmJob::Failed { part, reason } if *part == p.part_id => return FdmPreview::Failed(reason),
            _ => {}
        }
        if let Some(summary) = self.active_slice_summary.as_ref() {
            if self.active_beads.is_some() && self.active_fdm_key.is_some()
                && summary.part_id == self.selected_part_id && summary.layer_count > 0 && summary.total_moves > 0
            {
                return FdmPreview::Ready(summary);
            }
        }
        FdmPreview::Idle
    }

    pub fn current_fdm_slice(&self) -> bool {
        matches!(self.fdm_preview(), FdmPreview::Ready(_))
    }

    pub(super) fn clear_fdm_preview(&mut self) {
        self.cancel_fdm_job();
        self.active_fdm_key = None;
        self.active_beads = None;
        self.active_slice_summary = None;
        self.move_playing = false;
        self.active_layer = 1;
        self.active_move = 1;
    }

    pub(super) fn cancel_fdm_job(&mut self) {
        if self.slicing_in_progress() {
            self.slice_gen = self.slice_gen.wrapping_add(1);
            self.fab_worker.cancel_pending_slices(self.slice_gen);
        }
        self.fdm_job = FdmJob::Idle;
    }

    pub(super) fn fail_fdm_preview(&mut self, reason: String) {
        self.clear_fdm_preview();
        if std::env::var_os("SOLID_CAPTURE_ROOT").is_some() {
            eprintln!("[studio-failed] fdm {reason}");
        }
        let reason = if let Some((_, size)) = reason.split_once("exceeds the 256 mm build volume at full size ") {
            format!("零件原尺寸 {size} 超出 256 mm 成形范围。请检查导入单位或拆分模型。")
        } else { reason };
        self.push_receipt(format!("切片失败 · {reason}"));
        self.fdm_job = FdmJob::Failed { part: self.selected_part_id.clone(), reason };
    }

    pub(super) fn poll_fdm_preview(&mut self) -> bool {
        let mut changed = false;
        loop {
            match self.fab_worker.try_recv() {
                Ok(ev) => changed |= self.handle_fab_event(ev),
                Err(mpsc::TryRecvError::Disconnected) if self.slicing_in_progress() => {
                    self.fail_fdm_preview("切片线程已退出，请重试".into());
                    return true;
                }
                Err(_) => break,
            }
        }
        if let FdmJob::Running { started, seconds, .. } = &mut self.fdm_job {
            let elapsed = started.elapsed().as_secs();
            changed |= *seconds != elapsed;
            *seconds = elapsed;
        }
        changed
    }

    pub fn stop_fdm_preview(&mut self) {
        if matches!(self.fdm_preview(), FdmPreview::Running(_)) {
            self.clear_fdm_preview();
            self.push_receipt("已停止切片");
        }
    }

    pub fn fdm_review_action(&mut self) {
        if self.reviewing_prints() { return; }
        match self.fdm_preview() {
            FdmPreview::Blocked(_) => {
                if self.inspecting().is_some() {
                    self.return_from_inspection();
                } else {
                    self.begin_inspection(&self.selected_part_id.clone(), true);
                }
            }
            FdmPreview::Running(_) => {}
            FdmPreview::Idle | FdmPreview::Failed(_) => self.start_fdm_preview(false),
            FdmPreview::Ready(_) => self.commit_active_node(),
        }
    }
}
