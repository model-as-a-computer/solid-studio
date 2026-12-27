//! Display the selected source while a printer preview is missing. Never turn
//! the source into a slice, tray, approval, or a manufactured part.
use super::*;
use solid_moldflow::{powder, sla_slicer::raster};

pub struct PreviewNotice {
    pub state: &'static str,
    pub reason: String,
    pub hint: String,
    pub envelope: String,
    pub busy: bool,
}

impl StudioState {
    pub fn print_model_only(&self) -> bool {
        self.top_stage == TopStage::Adapt
            && self.adapt_sub_tab == AdaptSubTab::ProcessSim
            && self.adapt_scope == AdaptScopeMode::SinglePart
            && match self.adapt_process {
                AdaptProcess::Sla => self.active_sla_stack.is_none(),
                AdaptProcess::Sls => self.sls.preview.is_none(),
                AdaptProcess::Mold | AdaptProcess::Cnc => !self.process_availability().allows(self.adapt_process),
                _ => false,
            }
    }

    pub fn preview_notice(&self) -> Option<PreviewNotice> {
        if !self.print_model_only() {
            return None;
        }
        let p = self.active_part()?;
        if matches!(self.adapt_process, AdaptProcess::Mold | AdaptProcess::Cnc) {
            let reason = self.process_availability().reason(self.adapt_process)?;
            return Some(PreviewNotice {
                state: "工艺不可用",
                reason: reason.reason().into(),
                hint: "可检查截面或切换零件".into(),
                envelope: String::new(),
                busy: false,
            });
        }
        let sla = self.adapt_process == AdaptProcess::Sla;
        let busy = if sla {
            self.sla_slicing_in_progress
        } else {
            self.powder_pending()
        };
        let state = match (sla, busy) {
            (true, true) => "正在切片",
            (false, true) => "正在拼盘",
            (true, false) => "未生成切片",
            (false, false) => "未生成粉箱",
        };
        let bed = if sla {
            [raster::BED_X, raster::BED_Y, raster::HEIGHT]
        } else {
            [powder::BED - 2. * powder::GAP; 3]
        };
        let envelope = if sla {
            format!("成形范围 {:.2} × {:.2} × {:.0} mm", bed[0], bed[1], bed[2])
        } else {
            format!("粉箱可用范围 {:.0} × {:.0} × {:.0} mm", bed[0], bed[1], bed[2])
        };
        // A single measured span lower-bounds the diameter in every pose.
        // The source bounding-box diagonal would overestimate it. Passing this
        // necessary test is never a fit verdict; only the real planner can pass.
        let span = f64::from(p.metrics.bbox_size_mm.into_iter().fold(0.0_f32, f32::max));
        let diagonal = bed.iter().map(|d| d * d).sum::<f64>().sqrt();
        let too_long = span.is_finite() && span > diagonal + 1e-4;
        let invalid = !p.metrics.printable_solid();
        let (reason, hint) = if busy {
            ("等待工艺计算结果".into(), "计算结束后将自动更新视图".into())
        } else if invalid {
            let issue = match p.metrics.boundary_edges {
                Some(n) if n > 0 => format!("网格有 {n} 条异常边"),
                _ => "网格未闭合或体积无效".into(),
            };
            if too_long {
                (
                    format!("{issue} · 跨度 {span:.1} mm 超限"),
                    "请拆分零件并修复网格后重新导入".into(),
                )
            } else {
                (issue, "请修复为闭合实体后重新导入".into())
            }
        } else if too_long {
            (
                format!("跨度 {span:.1} mm 超出成形范围"),
                "请拆分零件或更换成形范围更大的工艺".into(),
            )
        } else if sla {
            let error = self.sla.slice_error.as_str();
            (
                if error.is_empty() {
                    "尚无可用切片"
                } else {
                    error
                }
                .into(),
                envelope.clone(),
            )
        } else {
            (self.sls.status.clone(), envelope.clone())
        };
        Some(PreviewNotice {
            state,
            reason,
            hint,
            envelope,
            busy,
        })
    }

    pub(super) fn print_preview_failed(&mut self, job: &str, reason: &str) {
        // A rejected job is a terminal result too. Remote callers must not
        // wait for a success marker which cannot arrive.
        if std::env::var_os("SOLID_CAPTURE_ROOT").is_some() {
            eprintln!("[studio-failed] {job} {reason}");
        }
        if self.print_model_only() {
            self.cam_distance = 5.8;
            self.cam_pan_x = 0.;
            self.cam_pan_y = 0.;
        }
    }

    pub fn inspect_print_source(&mut self) {
        if self.inspecting().is_some() {
            self.return_from_inspection();
        } else {
            self.begin_inspection(&self.selected_part_id.clone(), true);
        }
    }
}
