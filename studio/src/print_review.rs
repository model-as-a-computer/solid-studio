//! Confirm a print assignment only when every affected member can be sliced.
//! A cache eviction or reopening a project must not discard the toolpath that
//! was confirmed. The engine independently cuts the exported job and compares it.
use super::*;
use crate::cad_loader::{digest_bytes, file_digest, TriMesh};
use serde::{Deserialize, Serialize};
use solid_geometry::printing::Usage;
use solid_moldflow::powder::{self as bed, Input};
use std::collections::BTreeMap;

#[derive(Clone, Debug, Serialize, Deserialize)]
pub(super) struct Proof {
    process: ProcessKind,
    usage: Usage,
    signature: String,
    sha256: String,
    layers: u32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    moves: Option<usize>,
}

pub(super) type Proofs = BTreeMap<String, Proof>;

impl Proof {
    pub(super) fn process(&self) -> ProcessKind {
        self.process
    }

    fn filament(key: &SliceCacheKey, s: &FabSliceSummary) -> Result<Self, String> {
        if s.layer_count == 0 || s.total_moves == 0 {
            return Err("FDM 空切片".into());
        }
        Ok(Self {
            process: ProcessKind::Fdm,
            usage: s.usage(),
            signature: key.signature.clone(),
            sha256: s.beads_sha256.clone(),
            layers: s.layer_count,
            moves: Some(s.total_moves),
        })
    }
    fn resin(signature: String, s: &SlaSliceStack) -> Result<Self, String> {
        if s.suction_cups_active > 0 {
            return Err("仍有未通气截面，请更改朝向、排液或抽壳设置".into());
        }
        if s.physical_total_layers == 0 || s.layers.len() != s.physical_total_layers as usize {
            return Err("SLA 层数不完整".into());
        }
        Ok(Self {
            process: ProcessKind::Sla,
            usage: Usage::Sla {
                resin_cm3: s.resin_cm3,
            },
            signature,
            sha256: s.stream_sha256.clone(),
            layers: s.physical_total_layers,
            moves: None,
        })
    }
    pub(super) fn wire(&self) -> serde_json::Value {
        let mut data = serde_json::json!({"sha256":self.sha256,"layers":self.layers});
        if let Some(moves) = self.moves {
            data["moves"] = serde_json::json!(moves)
        }
        data
    }
    fn matches(&self, process: ProcessKind, signature: &str) -> bool {
        self.usage.valid()
            && self.process == process
            && self.signature == signature
            && self.layers > 0
            && self.sha256.len() == 64
            && self.sha256.bytes().all(|b| b.is_ascii_hexdigit())
            && match process {
                ProcessKind::Fdm => self.moves.is_some_and(|v| v > 0),
                ProcessKind::Sla => self.moves.is_none(),
                _ => false,
            }
    }
}

enum Work {
    Filament(SliceCacheKey, SliceParams),
    Resin(SlaSliceCacheKey, String),
}

impl Work {
    fn signature(&self) -> &str {
        match self {
            Self::Filament(k, _) => &k.signature,
            Self::Resin(_, signature) => signature,
        }
    }
    fn slice(self, id: &str, path: &Path) -> Result<Proof, String> {
        let (mesh, digest) = TriMesh::read_hashed_meshbin(path).ok_or("无法读取零件网格")?;
        match self {
            Self::Filament(k, params) if digest == k.mesh_sha256 => {
                let (_, s) = crate::fab_beads::preflight(id, path, &mesh, &params, &k)?;
                Proof::filament(&k, &s)
            }
            Self::Resin(k, signature) if digest == k.geometry_sha256 => {
                let s = crate::sla_slicer::slice_trimesh_to_sla_stack(
                    id,
                    &mesh,
                    k.tilt_deg_x10 as f32 / 10.,
                    k.hollow_enabled,
                    k.drain_holes_enabled,
                    k.lattice,
                    k.layer_um as f32 / 1000.,
                )?;
                Proof::resin(signature, &s)
            }
            _ => Err("确认期间网格更改，请重新切片".into()),
        }
    }
}

struct Proposal {
    before: String,
    next: AssemblyGraph,
    message: String,
    proofs: Proofs,
}

pub(super) struct Pending {
    proposal: Proposal,
    rx: Receiver<Result<Proofs, String>>,
}

impl StudioState {
    pub fn reviewing_prints(&self) -> bool {
        self.pending_print.is_some()
    }
    pub fn needs_confirmation(&self) -> bool {
        self.graph.as_ref().is_some_and(|g| {
            g.parts.iter().any(|p| {
                p.decision_state != DecisionState::Committed
                    || (matches!(p.assigned_process, ProcessKind::Fdm | ProcessKind::Sla)
                        && !self.print_proofs.contains_key(&p.part_id))
            })
        })
    }

    pub(super) fn refresh_print_prices(&mut self) {
        let preset = self.fdm_filament.preset();
        let filament = preset.name;
        let Some(graph) = &mut self.graph else { return };
        for part in &mut graph.parts {
            let area = part.metrics.surface_area_cm2;
            let vol = part.metrics.volume_cm3;
            for q in &mut part.options {
                if !matches!(q.process, ProcessKind::Fdm | ProcessKind::Sla) {
                    continue;
                }
                if q.process == ProcessKind::Fdm {
                    q.label = format!("FDM {filament}");
                }
                if let Some(proof) = self
                    .print_proofs
                    .get(&part.part_id)
                    .filter(|r| r.process == q.process)
                {
                    q.unit_cost_cny = proof.usage.base_cny(area);
                    q.mass_g = proof.usage.mass_g();
                    match proof.usage {
                        Usage::Fdm {
                            minutes,
                            material_cny,
                            ..
                        } => {
                            q.print_time_min = Some(minutes);
                            q.lead_time_label = format!("{minutes:.1} min · 0 模费");
                            q.rationale =
                                format!("切片估算 · 耗材 ¥{material_cny:.2} + {minutes:.1} 分 × ¥0.24");
                        }
                        Usage::Sla { resin_cm3 } => {
                            q.rationale = format!("分层估算 · 树脂 {resin_cm3:.2} cm³ · 含支撑")
                        }
                    }
                } else {
                    // Always restore the geometric estimate after undo or a settings change.
                    let (cost, mass, minutes) = solid_geometry::printing::preliminary_with_grade(
                        q.process == ProcessKind::Sla, vol, area, preset.density_g_cm3, preset.price_per_kg);
                    q.unit_cost_cny = cost;
                    q.mass_g = mass;
                    q.print_time_min = minutes;
                    if let Some(minutes) = minutes {
                        q.lead_time_label = format!("{minutes:.0} min · 0 模费");
                    }
                    q.rationale = "几何估算 · 工艺定型后按切片核价".into();
                }
            }
        }
    }

    pub(super) fn drop_obsolete_proofs(&mut self) {
        self.print_proofs.retain(|id, r| {
            self.graph
                .as_ref()
                .and_then(|g| g.part_by_id(id))
                .is_some_and(|p| {
                    p.assigned_process == r.process && p.decision_state == DecisionState::Committed
                })
        });
    }

    pub(super) fn process_settings_changed(&mut self, k: ProcessKind) {
        if let Some(g) = &mut self.graph {
            for p in &mut g.parts {
                if p.assigned_process == k && p.decision_state == DecisionState::Committed {
                    p.decision_state = DecisionState::Exploring;
                    p.refresh_colors();
                }
            }
        }
        self.refresh_tco();
    }

    pub(super) fn fdm_key(&self, p: &PartNode) -> Result<SliceCacheKey, String> {
        SliceCacheKey::new(
            &p.part_id,
            Path::new(&p.meshbin_path),
            &self.workspace.source_sha256,
            &self.slice_params,
            &self.material_for(ProcessKind::Fdm),
            self.printer_profile.id(),
            self.load_case(&p.part_id).fdm_orientation_deg,
        )
    }

    pub(super) fn sla_key(&self, p: &PartNode) -> Result<SlaSliceCacheKey, String> {
        let tilt = self.sla.variant.tilt_deg();
        let hollow = tilt != 0. && self.sla.show_hollow_cavity;
        let layer = if self.sla.printer_arch == SlaPrinterArch::BottomUpMsla {
            0.05
        } else {
            0.10
        };
        Ok(SlaSliceCacheKey::new(
            &p.part_id,
            tilt,
            hollow,
            hollow && self.sla.show_drain_holes,
            file_digest(Path::new(&p.meshbin_path))?,
            layer,
            hollow && self.sla.show_honeycomb,
        ))
    }

    fn print_work(&self, p: &PartNode) -> Result<Work, String> {
        match p.assigned_process {
            ProcessKind::Fdm => Ok(Work::Filament(self.fdm_key(p)?, self.slice_params.clone())),
            ProcessKind::Sla => {
                let k = self.sla_key(p)?;
                let signature = digest_bytes(
                    &serde_json::to_vec(&("studio-sld-1", &self.workspace.source_sha256, &k))
                        .map_err(|e| e.to_string())?,
                );
                Ok(Work::Resin(k, signature))
            }
            _ => Err("并非打印成员".into()),
        }
    }

    fn cached_proof(&self, id: &str, work: &Work) -> Result<Option<Proof>, String> {
        match work {
            Work::Filament(key, _) => {
                let summary = self
                    .active_slice_summary
                    .as_ref()
                    .filter(|s| s.part_id == id && self.active_fdm_key.as_ref() == Some(key))
                    .or_else(|| self.slice_cache.get(key).map(|(_, s)| s));
                summary.map(|s| Proof::filament(key, s)).transpose()
            }
            Work::Resin(key, signature) => {
                let stack = self
                    .active_sla_stack
                    .as_ref()
                    .filter(|s| s.part_id == id && s.key == *key)
                    .or_else(|| self.sla_slice_cache.get(key));
                stack.map(|s| Proof::resin(signature.clone(), s)).transpose()
            }
        }
    }

    pub(super) fn print_evidence(&self, p: &PartNode) -> Result<Option<Proof>, String> {
        let work = self.print_work(p)?;
        if let Some(proof) = self.print_proofs.get(&p.part_id) {
            if !proof.matches(p.assigned_process, work.signature()) {
                return Err(format!("{} · 确认的切片已失效，请重新定型", p.part_id));
            }
            return Ok(Some(proof.clone()));
        }
        // Old projects without a stored proof remain inspectable as drafts.
        if p.decision_state == DecisionState::Committed {
            return Ok(None);
        }
        Ok(self.cached_proof(&p.part_id, &work).ok().flatten())
    }

    pub(super) fn review_prints(&mut self, member: Option<(&str, ProcessKind, bool)>) -> Result<(), String> {
        if self.pending_print.is_some() {
            return Err("正在复核各成员切片，请稍候".into());
        }
        let mut next = self.graph.clone().ok_or("请先载入模型")?;
        let mut ids = Vec::new();
        let message = if let Some((id, k, whole)) = member {
            let n = next.assign_member(id, k, DecisionState::Committed, whole, self.assignment_rules())?;
            let part = next.part_by_id(id).ok_or("零件缺失")?;
            let unit = next
                .units
                .iter()
                .find(|u| u.unit_id == part.unit_id)
                .ok_or("单元缺失")?;
            if whole || unit.locked_indivisible {
                ids = unit.part_ids.clone()
            } else {
                ids.push(id.to_owned())
            }
            format!("已确认 {n} 件工艺 · {}", k.display_label())
        } else {
            let current=next.parts.iter().map(|p|(p.part_id.clone(),p.assigned_process)).collect::<Vec<_>>();
            next.apply_plan(&current,self.assignment_rules())?;
            for p in &mut next.parts {
                p.decision_state = DecisionState::Committed;
                ids.push(p.part_id.clone());
            }
            "已确认全部零件工艺 · 装配与交付门禁需独立校验".into()
        };
        let mut work = Vec::new();
        let mut powder = Vec::new();
        let mut proofs = self.print_proofs.clone();
        for p in &next.parts {
            if !ids.contains(&p.part_id) {
                continue;
            }
            if p.is_purchased() && !self.engineering.purchases.contains_key(&p.part_id) {
                return Err(format!("{} · 请在导入目标页确认采购规格或改为自制",p.display_name));
            }
            if p.assigned_process != ProcessKind::StandardHardware
                && !p.metrics.printable_solid()
            {
                return Err(format!("{} · 缺少有效实体，请修复源几何后再确认", p.part_id));
            }
            if member.is_none() && p.assigned_process == ProcessKind::SlsMjf {
                powder.push((p.clone(), self.sls.grade(&p.part_id).to_owned()));
            }
            if !matches!(p.assigned_process, ProcessKind::Fdm | ProcessKind::Sla) {
                continue;
            }
            let task = self.print_work(p)?;
            if let Some(proof) = self
                .cached_proof(&p.part_id, &task)
                .map_err(|e| format!("{} · {e}", p.part_id))?
            {
                proofs.insert(p.part_id.clone(), proof);
            } else if !proofs
                .get(&p.part_id)
                .is_some_and(|q| q.matches(p.assigned_process, task.signature()))
            {
                work.push((p.part_id.clone(), PathBuf::from(&p.meshbin_path), task));
            }
        }
        let proposal = Proposal {
            before: self.engineering_fingerprint(),
            next,
            message,
            proofs,
        };
        if work.is_empty() && powder.is_empty() {
            return self.apply_print_proposal(proposal);
        }
        let (tx, rx) = mpsc::channel();
        self.push_receipt(format!(
            "复核 {} 件打印、抽粉条件 · 暂未确认",
            work.len() + powder.len()
        ));
        std::thread::Builder::new()
            .name("solid-print-review".into())
            .spawn(move || {
                let result = (|| {
                    let mut proofs = Proofs::new();
                    for (id, path, task) in work {
                        let proof = task.slice(&id, &path).map_err(|e| {
                            if e.contains("exceeds the 256 mm build volume") {
                                format!("{id} 超出 FDM 256 mm")
                            } else if e.contains("exceeds the selected profile") {
                                format!("{id} 超出 SLA 成形范围")
                            } else {
                                format!("{id} · {e}")
                            }
                        })?;
                        proofs.insert(id, proof);
                    }
                    if !powder.is_empty() {
                        let mut inputs = Vec::new();
                        for (part, material) in powder {
                            let mesh = super::spatial::triangles(&part)?
                                .into_iter()
                                .map(|t| t.map(|p| p.map(f64::from)))
                                .collect();
                            inputs.push(Input {
                                id: part.part_id,
                                material,
                                mesh,
                            });
                        }
                        for tray in bed::plan(&inputs)? {
                            if let Some(p) = tray.placements.iter().find(|p| !p.powder_escape.clear()) {
                                return Err(format!("{} · 抽粉复核失败", p.part_id));
                            }
                        }
                    }
                    Ok(proofs)
                })();
                let _ = tx.send(result);
                SignalToUI::set_ui_signal();
            })
            .map_err(|e| e.to_string())?;
        self.pending_print = Some(Pending { proposal, rx });
        Ok(())
    }

    fn apply_print_proposal(&mut self, proposal: Proposal) -> Result<(), String> {
        if proposal.before != self.engineering_fingerprint() {
            return Err("设计已更改，未确认旧切片".into());
        }
        for (id, proof) in &proposal.proofs {
            let p = proposal.next.part_by_id(id).ok_or("零件清单已更改")?;
            if p.assigned_process == proof.process
                && p.decision_state == DecisionState::Committed
                && !proof.matches(p.assigned_process, self.print_work(p)?.signature())
            {
                return Err(format!("{id} · 切片期间设置或网格已更改"));
            }
        }
        self.push_undo_snapshot();
        self.print_proofs = proposal.proofs;
        self.graph = Some(proposal.next);
        self.refresh_tco();
        self.push_receipt(proposal.message.clone());
        self.push_chat(
            false,
            format!(
                "{}，整机单台最新预估 {}。",
                proposal.message,
                self.unit_budget_label()
            ),
        );
        if std::env::var_os("SOLID_CAPTURE_ROOT").is_some() {
            eprintln!("[studio-ready] prints");
        }
        Ok(())
    }

    pub(super) fn poll_print_review(&mut self) -> bool {
        let Some(pending) = &self.pending_print else {
            return false;
        };
        let result = match pending.rx.try_recv() {
            Ok(result) => result,
            Err(mpsc::TryRecvError::Empty) => return false,
            Err(_) => Err("打印复核中断".into()),
        };
        let mut proposal = self.pending_print.take().unwrap().proposal;
        let before = proposal.before.clone();
        let result = result.and_then(|extra| {
            proposal.proofs.extend(extra);
            self.apply_print_proposal(proposal)
        });
        self.finish_queued_review(before, result);
        true
    }
}
