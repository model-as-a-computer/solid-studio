//! Build the same set of SLS bodies as Ship would emit after this choice.
use super::*;
use crate::model::PowderDisplay;
use solid_moldflow::powder::{self as bed, Input, GF, NYLON};

#[derive(Default)]
pub(super) struct Job {
    key: String,
    rx: Option<Receiver<Result<PowderDisplay, String>>>,
}

impl SlsStageState {
    pub fn grade(&self, id: &str) -> &'static str {
        if self.grades.get(id).copied().unwrap_or(self.default_gf) {
            GF
        } else {
            NYLON
        }
    }
    pub(super) fn select(&mut self, id: &str) {
        self.material_pa12_gf = self.grade(id) == GF;
        self.material_label = if self.material_pa12_gf {
            "PA12-GF 玻纤尼龙"
        } else {
            "PA12 通用尼龙"
        }
        .into();
    }
}

fn display(
    key: String,
    parts: Vec<(PartNode, String, String)>,
    active: &str,
    affected: &[String],
    all: bool,
) -> Result<PowderDisplay, String> {
    let mut input = vec![];
    for (part, id, material) in parts {
        let mesh = super::spatial::triangles(&part)?
            .into_iter()
            .map(|t| t.map(|p| p.map(f64::from)))
            .collect();
        input.push(Input { id, material, mesh });
    }
    let trays = bed::plan(&input).map_err(|error| {
        // Preserve the failing member of a mixed tray, even if it is not selected.
        if let Some((id, _)) = error.rsplit_once(" · Empty solid or exceeds ") {
            format!("{id} · 零件为空或超出粉箱可用范围")
        } else {
            error
        }
    })?;
    let tray = trays
        .iter()
        .find(|t| t.placements.iter().any(|p| p.part_id == active))
        .ok_or("未找到拼盘成员")?;
    let target = tray
        .placements
        .iter()
        .find(|p| p.part_id == active)
        .ok_or("未找到检查结果")?;
    let mut lo = [f64::INFINITY; 3];
    let mut hi = [f64::NEG_INFINITY; 3];
    let mut triangles = vec![];
    for p in &tray.placements {
        if !all && p.part_id != active {
            continue;
        }
        for a in 0..3 {
            lo[a] = lo[a].min(p.bounds_min_mm[a]);
            hi[a] = hi[a].max(p.bounds_max_mm[a]);
        }
    }
    let s = 2.15 / (hi[0] - lo[0]).max(hi[1] - lo[1]).max(hi[2] - lo[2]).max(0.01);
    for p in &tray.placements {
        if !all && p.part_id != active {
            continue;
        }
        let m = input.iter().find(|m| m.id == p.part_id).ok_or("零件网格失效")?;
        for t in &m.mesh {
            triangles.push(t.map(|q| {
                let x = q[0] + p.translation_mm[0] - (lo[0] + hi[0]) / 2.;
                let y = q[1] + p.translation_mm[1] - (lo[1] + hi[1]) / 2.;
                let z = q[2] + p.translation_mm[2] - lo[2];
                [(s * x) as f32, (s * z) as f32, (-s * y) as f32]
            }));
        }
    }
    let bad = trays
        .iter()
        .flat_map(|t| &t.placements)
        .filter(|p| !p.powder_escape.clear())
        .collect::<Vec<_>>();
    let ok = !bad.iter().any(|p| affected.contains(&p.part_id));
    let e = &target.powder_escape;
    let [x, y, z] = target.bounds_min_mm;
    let sampling = if e.pitch_mm > 0. {
        format!("网格 {:.2} mm", e.pitch_mm)
    } else if e.clear() {
        "实心矩形".into()
    } else {
        e.method.clone()
    };
    let summary = format!(
        "粉箱 {}/{} · 本箱 {} 件 · {}",
        tray.tray,
        trays.len(),
        tray.placements.len(),
        e.label()
    );
    let detail=format!("{}\n{} · 装填率 {:.3}% · 间距 ≥5 mm\n放置 ({x:.1}, {y:.1}, {z:.1}) mm\nØ3 mm · {sampling} · 滞留 {:.1} mm³\n全部粉箱待复核 {} 件{}",
        summary,target.material,tray.density(),e.trapped_mm3,bad.len(),
        bad.first().map_or(String::new(),|p|format!(" · {}",p.part_id)));
    let mid_x = 0.5 * (lo[0] + hi[0]);
    let mid_y = 0.5 * (lo[1] + hi[1]);
    let active_index = tray
        .placements
        .iter()
        .position(|p| p.part_id == active)
        .ok_or("未放置当前零件")?;
    let center = |k: usize| 0.5 * (target.bounds_min_mm[k] + target.bounds_max_mm[k]);
    let bed_xz = [-mid_x, tray.bed_mm[0] - mid_x, mid_y - tray.bed_mm[1], mid_y].map(|v| (s * v) as f32);
    let anchor_xz = [center(0) - mid_x, mid_y - center(1)].map(|v| (s * v) as f32);
    Ok(PowderDisplay {
        key,
        bed_xz,
        anchor_xz,
        active_index,
        tray: tray.clone(),
        triangles,
        height: ((hi[2] - lo[2]) * s) as f32,
        z_mm: [lo[2], hi[2]],
        summary,
        detail,
        ok,
    })
}

impl StudioState {
    pub(super) fn refresh_powder(&mut self) {
        self.sls.select(&self.selected_part_id);
        let Some(g) = self.graph.as_mut() else {
            return;
        };
        for p in &mut g.parts {
            let grade = self.sls.grade(&p.part_id);
            Self::price_powder(p, grade);
        }
    }

    pub(super) fn price_powder(p: &mut PartNode, grade: &str) {
        let v = p.metrics.volume_cm3;
        let area = p.metrics.surface_area_cm2;
        if let Some(q) = p.options.iter_mut().find(|q| q.process == ProcessKind::SlsMjf) {
            let Ok((price, mass)) = bed::quote(grade, v, area) else {
                return;
            };
            q.unit_cost_cny = price;
            q.mass_g = mass;
            q.label = format!("SLS 尼龙 {grade}");
        }
    }

    fn powder_scope(&self) -> Vec<String> {
        let Some(p) = self.active_part() else {
            return vec![];
        };
        if p.is_purchased() {
            return vec![];
        }
        if let Some(u) = self
            .graph
            .as_ref()
            .and_then(|g| g.units.iter().find(|u| u.unit_id == p.unit_id))
        {
            if u.locked_indivisible || self.adapt_scope == AdaptScopeMode::IndivisibleUnit {
                return u.part_ids.clone();
            }
        }
        vec![p.part_id.clone()]
    }
    pub fn set_sls_material_gf(&mut self, gf: bool) {
        let ids = self.powder_scope();
        if ids.is_empty() || ids.iter().all(|id| (self.sls.grade(id) == GF) == gf) {
            return;
        }
        self.push_undo_snapshot();
        for id in &ids {
            if gf == self.sls.default_gf {
                self.sls.grades.remove(id);
            } else {
                self.sls.grades.insert(id.clone(), gf);
            }
            if let Some(p) = self.graph.as_mut().and_then(|g| g.part_by_id_mut(id)) {
                if p.assigned_process == ProcessKind::SlsMjf {
                    p.decision_state = DecisionState::Exploring;
                    p.refresh_colors();
                }
            }
        }
        self.refresh_tco();
        self.poll_powder();
        self.push_receipt(format!(
            "{} 件粉材改为 {} · 已更新估价",
            ids.len(),
            self.sls.material_label
        ));
    }
    fn powder_key(&self) -> String {
        format!(
            "{}:{}:{:?}:{}:{}",
            self.engineering_fingerprint(),
            self.selected_part_id,
            self.adapt_scope,
            self.sls.show_nesting,
            self.workspace.part_map.len()
        )
    }
    pub(super) fn powder_pending(&self) -> bool {
        self.powder_job.rx.is_some() || self.powder_job.key.is_empty()
    }
    pub fn powder_ready(&self) -> bool {
        self.sls
            .preview
            .as_ref()
            .is_some_and(|p| p.ok && p.key == self.powder_key())
    }
    pub(super) fn poll_powder(&mut self) -> bool {
        if self.top_stage != TopStage::Adapt
            || self.adapt_sub_tab != AdaptSubTab::ProcessSim
            || self.adapt_process != AdaptProcess::Sls
        {
            return false;
        }
        let key = self.powder_key();
        if self.powder_job.key != key {
            self.powder_job = Job {
                key: key.clone(),
                rx: None,
            };
            if self.inspecting().is_some() {
                self.return_from_inspection();
            }
            self.sls.playing = false;
            self.sls.preview = None;
            self.sls.select(&self.selected_part_id);
            let Some(g) = &self.graph else {
                return false;
            };
            // A virtual tray can include the selected purchased member.
            // The purchase, BOM and material mutation scope stay unchanged.
            let ids = match self.study_member() {
                Some(p) if p.is_purchased() => vec![p.part_id.clone()],
                _ => self.powder_scope(),
            };
            if ids.is_empty() {
                self.sls.status = "请选择可自制零件".into();
                self.print_preview_failed("powder", "请选择可自制零件");
                return true;
            }
            // Never offer a tray for an open active mesh which print review
            // cannot accept. A computed, sealed tray remains inspectable.
            if self.active_part().is_some_and(|p| !p.metrics.printable_solid()) {
                self.sls.status = "请先修复当前零件的实体网格".into();
                self.print_preview_failed("powder", "请先修复当前零件的实体网格");
                return true;
            }
            let mut parts = vec![];
            let mut affected = vec![];
            let id_of = |id: &str| {
                self.workspace
                    .part_map
                    .get(id)
                    .cloned()
                    .unwrap_or_else(|| id.into())
            };
            for p in &g.parts {
                if ids.contains(&p.part_id) {
                    affected.push(id_of(&p.part_id));
                } else if p.assigned_process != ProcessKind::SlsMjf {
                    continue;
                }
                parts.push((p.clone(), id_of(&p.part_id), self.sls.grade(&p.part_id).into()));
            }
            let active = id_of(&self.selected_part_id);
            let all = self.sls.show_nesting;
            let (tx, rx) = mpsc::channel();
            self.powder_job.rx = Some(rx);
            self.sls.status = "正在核验粉末床拼盘、间距与抽粉通道…".into();
            std::thread::spawn(move || {
                let _ = tx.send(display(key, parts, &active, &affected, all));
            });
            return true;
        }
        let Some(rx) = &self.powder_job.rx else {
            return false;
        };
        let result = match rx.try_recv() {
            Ok(v) => v,
            Err(mpsc::TryRecvError::Empty) => return false,
            Err(_) => Err("粉床计算中断，请重试".into()),
        };
        self.powder_job.rx = None;
        match result {
            Err(e) => {
                self.print_preview_failed("powder", &e);
                self.sls.status = e;
            }
            Ok(p) => {
                self.sls.status = p.summary.clone();
                self.sls.preview = Some(std::sync::Arc::new(p));
                if std::env::var_os("SOLID_CAPTURE_ROOT").is_some() {
                    eprintln!("[studio-ready] powder");
                }
            }
        }
        true
    }
    pub fn powder_details(&self) -> String {
        if let Some(n) = self.preview_notice() {
            let mut detail = format!("{}\n{}\n{}", n.state, n.reason, n.envelope);
            if !n.busy && n.reason != self.sls.status {
                detail.push_str(&format!("\n{}", self.sls.status));
            }
            return detail;
        }
        let price = self.active_part().map_or(0., |p| {
            p.price_at(ProcessKind::SlsMjf, self.batch_qty as f64, false).0
        });
        let text = self
            .sls
            .preview
            .as_ref()
            .map_or(self.sls.status.as_str(), |v| v.detail.as_str());
        format!("单件估算 ¥{price:.2} · {} 台\n{text}", self.batch_qty)
    }
}
