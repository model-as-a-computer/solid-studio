//! Process adjustments are prepared against an immutable copy. A whole unit
//! is published with one rename and one undo record, after every part and
//! every written mesh has been checked against its requested operation.
use super::*;
use crate::cad_loader::{parse_stl_triangles, write_checked_stl};
use crate::model::CncSubMode;
use serde::{Deserialize, Serialize};
use solid_geometry::dfm::{self, Measurement, Method, Recipe};
use std::{collections::BTreeMap, fs};

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub(super) struct Plan {
    pub cnc: CncVariant,
    pub mold: MoldVariant,
    pub edits: [bool; 4],
    pub applied: Option<Measurement>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub walls: Vec<dfm::wall::Measurement>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub allowance: Option<solid_geometry::allowance::Plan>,
}
pub(super) type Plans = BTreeMap<String, Plan>;

impl Plan {
    pub fn recipe(&self, target: ProcessKind) -> Recipe {
        if target == ProcessKind::Cnc {
            return Recipe::cnc(self.cnc.method());
        }
        Recipe {
            method: Method::Mold,
            radius_mm: if self.edits[0] { 2.5 } else { 0. },
            draft_deg: if self.edits[1] { 1.5 } else { 0. },
            through: self.edits[2],
            shell_mm: if self.edits[3] { 2. } else { 0. },
            target: None,
        }
    }
    fn pending(&self, k: ProcessKind) -> bool {
        if self.allowance.as_ref().is_some_and(|a| a.process != k.wire_key()) {
            return true;
        }
        if !matches!(k, ProcessKind::Cnc | ProcessKind::Mold) {
            return false;
        }
        let expected = self.recipe(k);
        if let Some(a) = self.applied.as_ref().filter(|a| a.process == expected.process()) {
            let mut used = a.recipe;
            used.target = None;
            return expected != used;
        }
        expected.changes_mesh() || (k == ProcessKind::Cnc && self.cnc != CncVariant::FiveAxisOneSetup)
    }
}

struct Prepared {
    graph: AssemblyGraph,
    plans: Plans,
    stage: PathBuf,
    active: String,
    count: usize,
}
pub(super) struct DfmExportEvent {
    revision: String,
    part: String,
    process: AdaptProcess,
    scope: AdaptScopeMode,
    result: Result<Prepared, String>,
}
fn prepare(
    mut g: AssemblyGraph,
    base: AssemblyGraph,
    batch: u32,
    pins: Vec<SpatialCommentPin>,
    mut plans: Plans,
    id: &str,
    k: ProcessKind,
    whole: bool,
    requested: Plan,
    rules: crate::model::eligibility::AssignmentRules,
    stage: PathBuf,
) -> Result<Prepared, String> {
    let n = g.assign_member(id, k, DecisionState::Committed, whole, rules)?;
    let item = g.part_by_id(id).ok_or("找不到零件")?;
    let unit = g
        .units
        .iter()
        .find(|u| u.unit_id == item.unit_id)
        .ok_or("找不到制造单元")?;
    let ids = if whole || unit.locked_indivisible {
        unit.part_ids.clone()
    } else {
        vec![id.to_string()]
    };
    if ids.len() != n {
        return Err("制造单元成员已更改".into());
    }
    // A choice replaces the prior operation on these members. It never rounds
    // a previously rounded corner, or applies shrink twice.
    for member in &ids {
        if let Some(p) = plans.get_mut(member) {
            if p.allowance.is_some() {
                return Err("请先在基准公差页移除已确认补偿，再调整改模工艺".into());
            }
            p.applied = None;
        }
    }
    spatial::rebuild(&base, &mut g, &pins, batch, &plans)?;
    let mut active = String::new();
    let mut outputs = Vec::new();
    for (i, member) in ids.iter().enumerate() {
        let part = g.part_by_id(member).ok_or("成员缺失")?;
        let mut choice = plans.get(member).cloned().unwrap_or_default();
        if k == ProcessKind::Cnc {
            choice.cnc = requested.cnc;
        } else {
            choice.mold = requested.mold;
            choice.edits = requested.edits;
        }
        let mut recipe = choice.recipe(k);
        if recipe.through {
            recipe.target = pins
                .iter()
                .rev()
                .find(|p| {
                    p.part_id == *member
                        && !p.applied
                        && p.region
                            .as_ref()
                            .is_some_and(|r| r.kind == solid_geometry::Region::Note)
                })
                .map(|p| p.world_pos);
        }
        let raw = spatial::triangles(part)?;
        let (mesh, m) = dfm::manufacture(&raw, recipe).map_err(|e| format!("{} · {e}", part.display_name))?;
        if k == ProcessKind::Cnc && !m.accessible() {
            return Err(format!(
                "{} · {} 面刀轴不可达，需重选装夹或工艺",
                part.display_name,
                m.inaccessible_faces.len()
            ));
        }
        if k == ProcessKind::Cnc && recipe.method == Method::ThreeAxisR3 {
            if m.cnc_features.as_ref().is_none_or(|c| c.undersize(3.) != 0) {
                return Err("仍有未达到 R3 的内角".into());
            }
            let reach = solid_geometry::mill_access::survey(&mesh, recipe.method, 6.)?;
            if !reach.passed() {
                return Err(format!("{} · {}", part.display_name, reach.description()));
            }
        }
        if recipe.through && !m.accessible() {
            return Err(format!(
                "插穿已试算，仍有 {} 个倒扣面，不能取消侧抽芯",
                m.inaccessible_faces.len()
            ));
        }
        let file = format!("{i:03}_{}_{}", sanitize_id(member), recipe.process());
        if member == id {
            active = format!("{file}.stl");
        }
        outputs.push((file, mesh, m.clone()));
        choice.applied = Some(m);
        plans.insert(member.clone(), choice);
    }
    spatial::rebuild(&base, &mut g, &pins, batch, &plans)?;
    fs::create_dir_all(stage.parent().ok_or("改模路径无效")?).map_err(|e| e.to_string())?;
    fs::create_dir(&stage).map_err(|e| e.to_string())?;
    let write = || -> Result<(), String> {
        for (file, mesh, m) in &outputs {
            let path = stage.join(format!("{file}.stl"));
            write_checked_stl(&path, mesh)?;
            dfm::verify(&parse_stl_triangles(&path)?, m)?;
            let path = stage.join(format!("{file}.json"));
            fs::write(&path, serde_json::to_vec_pretty(m).map_err(|e| e.to_string())?)
                .map_err(|e| e.to_string())?;
            let read: Measurement = serde_json::from_slice(&fs::read(path).map_err(|e| e.to_string())?)
                .map_err(|e| e.to_string())?;
            dfm::verify(mesh, &read)?;
        }
        Ok(())
    };
    if let Err(e) = write() {
        let _ = fs::remove_dir_all(&stage);
        return Err(e);
    }
    Ok(Prepared {
        graph: g,
        plans,
        stage,
        active,
        count: n,
    })
}

impl StudioState {
    pub fn original_mesh_path(&self) -> &str {
        self.workspace
            .base
            .as_ref()
            .and_then(|g| g.part_by_id(&self.selected_part_id))
            .map(|p| p.meshbin_path.as_str())
            .unwrap_or("")
    }
    fn active_plan(&self) -> Plan {
        let mut p = self
            .engineering
            .plans
            .get(&self.selected_part_id)
            .cloned()
            .unwrap_or_default();
        p.cnc = self.cnc.variant;
        p.mold = self.mold.variant;
        p.edits = [
            self.mold.morph_fillets,
            self.mold.morph_draft,
            self.mold.morph_pass_through,
            self.mold.morph_shell_uniform,
        ];
        p
    }
    pub(super) fn restore_controls(&mut self) {
        self.sls.select(&self.selected_part_id);
        let p = self
            .engineering
            .plans
            .get(&self.selected_part_id)
            .cloned()
            .unwrap_or_default();
        self.cnc.feature_focus = None;
        self.cnc.variant = p.cnc;
        self.cnc.sub_mode = if p.cnc == CncVariant::FiveAxisOneSetup {
            CncSubMode::FiveAxis
        } else {
            CncSubMode::ThreeAxisFlip
        };
        self.mold.variant = p.mold;
        [
            self.mold.morph_fillets,
            self.mold.morph_draft,
            self.mold.morph_pass_through,
            self.mold.morph_shell_uniform,
        ] = p.edits;
    }
    fn remember_choice(&mut self, k: ProcessKind) {
        self.stop_all_playback();
        let id = self.selected_part_id.clone();
        let choice = self.active_plan();
        self.engineering.plans.insert(id.clone(), choice);
        if let Some(g) = self.graph.as_mut() {
            g.reopen_members(&id,k,self.adapt_scope==AdaptScopeMode::IndivisibleUnit);
        }
        self.refresh_tco();
    }
    pub fn select_cnc_method(&mut self, kind: CncVariant) {
        self.cnc.feature_focus = None;
        if self.cnc.variant != kind {
            self.push_undo_snapshot();
            self.cnc.variant = kind;
            self.remember_choice(ProcessKind::Cnc);
        }
        self.cnc.sub_mode = if kind == CncVariant::FiveAxisOneSetup {
            CncSubMode::FiveAxis
        } else {
            CncSubMode::ThreeAxisFlip
        };
    }
    pub fn select_mold_method(&mut self, kind: MoldVariant) {
        if self.mold.variant != kind {
            self.push_undo_snapshot();
            self.mold.variant = kind;
            self.mold.morph_pass_through = kind == MoldVariant::PassThrough;
            self.remember_choice(ProcessKind::Mold);
        }
    }
    pub fn toggle_morph(&mut self, index: usize) {
        if index > 3 {
            return;
        }
        self.push_undo_snapshot();
        match index {
            0 => self.mold.morph_fillets = !self.mold.morph_fillets,
            1 => self.mold.morph_draft = !self.mold.morph_draft,
            2 => {
                self.mold.morph_pass_through = !self.mold.morph_pass_through;
                self.mold.variant = if self.mold.morph_pass_through {
                    MoldVariant::PassThrough
                } else {
                    MoldVariant::WithSliders
                };
            }
            _ => self.mold.morph_shell_uniform = !self.mold.morph_shell_uniform,
        }
        self.remember_choice(ProcessKind::Mold);
    }
    pub fn check_cnc(&mut self) {
        self.stop_all_playback();
        self.cnc.sub_mode = CncSubMode::CollisionCheck;
        self.request_cnc_reach();
    }
    pub(super) fn request_cnc_reach(&mut self) {
        self.cnc.feature_focus = None;
        self.cnc.reach = Default::default();
        self.cnc.reach_path.clear();
        if let Some(p) = self.active_part() {
            self.request_analysis(
                "cnc_analyze_toolpath",
                serde_json::json!({
                    "mesh_path":p.meshbin_path, "batch_qty":self.batch_qty,
                    "material":"al6061", "cutter_diameter_mm":6.0, "enlarge_fillet_mm":3.
                }),
                true,
            );
        }
    }
    pub(super) fn receive_cnc(&mut self, value: &serde_json::Value) -> Result<String, String> {
        use solid_geometry::mill_access::Survey;
        let p = self.active_part().ok_or("零件未载入")?;
        let mesh = spatial::triangles(p)?;
        let key = dfm::digest(&mesh);
        let mut pair: [Option<std::sync::Arc<Survey>>; 2] = Default::default();
        for (index, id, method) in [
            (0, "C-A", Method::FiveAxis),
            (1, "C-C", Method::ThreeAxisPreserve),
        ] {
            let v = value["options"]
                .as_array()
                .and_then(|a| a.iter().find(|o| o["option_id"] == id))
                .ok_or("缺少刀轴方案")?;
            let q: Survey =
                serde_json::from_value(v["clearance"].clone()).map_err(|_| "缺少刀具与刀柄复核")?;
            if q.mesh_sha256 != key
                || q.method != method
                || q.diameter_mm != 6.
                || q.stickout_mm != 25.
                || q.holder_diameter_mm != 20.
                || q.checked_faces != mesh.len()
                || q.sites != mesh.len() * 4
                || q.preview.is_empty()
                || q.preview.iter().any(|s| s.face as usize >= mesh.len())
                || (!q.passed() && v["geometry_screen_passed"] == true)
            {
                return Err("刀具、网格或进退刀采样不匹配".into());
            }
            pair[index] = Some(std::sync::Arc::new(q));
        }
        self.cnc.reach_path = p.meshbin_path.clone();
        self.cnc.reach = pair;
        Ok(format!("{} · 夹具待核", self.cnc.survey().unwrap().description()))
    }
    pub fn cnc_preview(&self, method: CncVariant) -> Option<&serde_json::Value> {
        let v = self.current_report("cnc_analyze_toolpath")?;
        if v["mesh_path"] != self.active_part()?.meshbin_path || v["batch_qty"] != self.batch_qty {
            return None;
        }
        let label = match method {
            CncVariant::FiveAxisOneSetup => "C-A",
            CncVariant::ThreeAxisRelaxR3 => "C-B",
            CncVariant::ThreeAxisSharp => "C-C",
        };
        v["options"].as_array()?.iter().find(|o| o["option_id"] == label)
    }
    pub fn applied_cnc(&self) -> Option<CncVariant> {
        let a = self
            .engineering
            .plans
            .get(&self.selected_part_id)?
            .applied
            .as_ref()?;
        match a.recipe.method {
            Method::FiveAxis => Some(CncVariant::FiveAxisOneSetup),
            Method::ThreeAxisPreserve => Some(CncVariant::ThreeAxisSharp),
            Method::ThreeAxisR3 => Some(CncVariant::ThreeAxisRelaxR3),
            _ => None,
        }
    }
    pub fn adaptation_status(&self) -> String {
        if self.adapting() {
            return "正在复测几何与加工面…".into();
        }
        let p = self.active_plan();
        let k = self.adapt_process.to_process_kind();
        if let Some(m) = p
            .applied
            .as_ref()
            .filter(|a| a.process == p.recipe(k).process() && !p.pending(k))
        {
            if k == ProcessKind::Cnc {
                let small = m.cnc_features.as_ref().map_or(0, |c| c.undersize(3.));
                if let Some(reach) = self
                    .cnc
                    .survey()
                    .filter(|q| q.mesh_sha256 == m.finished_sha256 && !q.passed())
                {
                    return format!("{} · 禁止直发", reach.description());
                }
                return format!(
                    "{} 面已测 · {} 次装夹 · {}",
                    m.checked_faces,
                    m.setups,
                    if small > 0 {
                        format!("{} 处需小刀或清根", small)
                    } else if m.radii.is_empty() {
                        "保留原角".into()
                    } else {
                        format!("{} 处 R3", m.radii.len())
                    }
                );
            }
            return format!(
                "复测 {:.2} → {:.2} cm³{}",
                m.volume_before_mm3 / 1000.,
                m.volume_after_mm3 / 1000.,
                if m.through_open { " · 已贯通" } else { "" }
            );
        }
        if p.recipe(k).changes_mesh() {
            "待复测 · 未计入改模收益".into()
        } else {
            "保留设计 · 待复核".into()
        }
    }
    pub(super) fn pending_edits(&self) -> bool {
        self.graph.as_ref().is_some_and(|g| {
            g.parts.iter().any(|p| {
                self.engineering
                    .plans
                    .get(&p.part_id)
                    .is_some_and(|plan| plan.pending(p.assigned_process))
            })
        })
    }
    pub fn adapting(&self) -> bool {
        self.dfm_export_rx.is_some()
    }
    pub(super) fn start_adaptation(&mut self, target: ProcessKind) {
        if self.adapting() {
            self.push_receipt("改模复测进行中");
            return;
        }
        let (Some(graph), Some(base)) = (self.graph.clone(), self.workspace.base.clone()) else {
            return;
        };
        let part = self.selected_part_id.clone();
        let requested = self.active_plan();
        if target == ProcessKind::Mold
            && self.mold.sub_mode != MoldSubMode::DfmMorph
            && requested.pending(target)
        {
            self.push_receipt("请先在改模仿真页复测并确认几何");
            return;
        }
        let revision = self.engineering_fingerprint();
        let process = self.adapt_process;
        let scope = self.adapt_scope;
        let root = self
            .active_project_dir
            .as_ref()
            .filter(|_| !self.legacy_preview())
            .map(|d| d.join("03_adapt"))
            .unwrap_or_else(paths::dfm_exports_dir);
        let stamp = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap_or_default()
            .as_nanos();
        let stage = root.join(format!(".stage-{}-{stamp}", std::process::id()));
        let plans = self.engineering.plans.clone();
        let batch = self.batch_qty;
        let pool=self.brief.intent.pool.clone();
        let pinned=self.advisor_goal.locked_part_ids.clone();
        let pins = self.datum_lock.pins.clone();
        let (tx, rx) = mpsc::channel();
        let thread = std::thread::Builder::new()
            .name("solid-verify-adapt".into())
            .spawn(move || {
                let result = prepare(
                    graph,
                    base,
                    batch,
                    pins,
                    plans,
                    &part,
                    target,
                    scope == AdaptScopeMode::IndivisibleUnit,
                    requested,
                    crate::model::eligibility::AssignmentRules{pool:&pool,pinned:&pinned},
                    stage,
                );
                if let Err(e) = tx.send(DfmExportEvent {
                    revision,
                    part,
                    process,
                    scope,
                    result,
                }) {
                    if let Ok(p) = e.0.result {
                        let _ = fs::remove_dir_all(&p.stage);
                    }
                }
                SignalToUI::set_ui_signal();
            });
        match thread {
            Ok(_) => {
                self.dfm_export_rx = Some(rx);
                self.push_receipt("正在计算并复测当前工艺");
            }
            Err(e) => self.push_receipt(format!("无法启动复测 · {e}")),
        }
    }
    pub(super) fn poll_adaptation(&mut self) -> bool {
        let Some(rx) = self.dfm_export_rx.as_ref() else {
            return false;
        };
        let event = match rx.try_recv() {
            Ok(e) => e,
            Err(mpsc::TryRecvError::Empty) => return false,
            Err(mpsc::TryRecvError::Disconnected) => {
                self.dfm_export_rx = None;
                self.push_receipt("复测中断，未应用变更");
                return true;
            }
        };
        self.dfm_export_rx = None;
        if event.revision != self.engineering_fingerprint()
            || event.part != self.selected_part_id
            || event.process != self.adapt_process
            || event.scope != self.adapt_scope
        {
            if let Ok(p) = event.result {
                let _ = fs::remove_dir_all(&p.stage);
            }
            self.push_receipt("设计或选择已更改，已丢弃早先的复测");
            return true;
        }
        let result = event.result.and_then(|p| {
            let out = p.stage.with_file_name(format!(
                "{}-{}",
                solid_domain::delivery_slug(solid_domain::prefix(&event.revision, 16)),
                p.stage
                    .file_name()
                    .unwrap()
                    .to_string_lossy()
                    .trim_start_matches(".stage-")
            ));
            if let Err(e) = fs::rename(&p.stage, &out) {
                let _ = fs::remove_dir_all(&p.stage);
                return Err(e.to_string());
            }
            self.push_undo_snapshot();
            self.engineering.plans = p.plans;
            self.graph = Some(p.graph);
            self.last_dfm_export_path = Some(out.join(&p.active));
            self.clear_fdm_preview();
            self.active_sla_stack = None;
            self.refresh_tco();
            if self.adapt_process == AdaptProcess::Cnc {
                self.request_cnc_reach();
            }
            if self.adapt_process == AdaptProcess::Mold && self.mold.sub_mode == MoldSubMode::CoolingWarpage {
                self.dispatch_mold_v22_mcp_sync();
            }
            if std::env::var_os("SOLID_CAPTURE_ROOT").is_some() {
                eprintln!("[studio-ready] machining");
            }
            Ok(format!("已确认 {} 件 · {}", p.count, self.adaptation_status()))
        });
        let message = result.unwrap_or_else(|e| format!("未应用 · {e}"));
        self.status_toast = message.clone();
        self.push_receipt(message.clone());
        self.push_chat(false, message);
        true
    }
}
