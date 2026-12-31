//! Engineering replies are joined to the requesting revision, source and
//! selection. Queue during startup, cancel on document changes and never
//! convert a transport failure into engineering evidence.
use super::optimizer::OPTIMIZE;
use super::*;
use crate::v3_engine::{LoadScenario, SurfaceGrade};
use serde_json::{json, Value};
use std::collections::BTreeMap;

use super::cooling::{EJECT, PACK, WARP};
pub(super) const WALL: &str = "fea_size_wall_anisotropic";
pub(super) const DRAW: &str = "drawing_export_iso_2d_pdf";
pub(super) const ADVISE: &str = "mdo_recommend_process_mix";
const DATUM: &str = "datum_lock_and_offset";
const FIT: &str = "assembly_verify_deformed_fit";
const SWEEP: &str = "assembly_simulate_contact_fit";
const YIELD: &str = "assembly_monte_carlo_yield";
pub(super) const STRESS: &str = "fea_analyze_load";

fn rejection_reason(tool: &str, value: &Value) -> String {
    let reason = value.as_str().map(str::to_owned).unwrap_or_else(|| value.to_string());
    let label = match tool {
        ADVISE => "工艺组合",
        OPTIMIZE => "方案寻优",
        WALL => "壁厚反算",
        DRAW => "工程图",
        STRESS => "静载校核",
        DATUM => "装配基准",
        FIT => "装配配合",
        SWEEP => "运动校核",
        YIELD => "装配良率",
        PACK => "保压与冷却",
        EJECT => "顶出校核",
        WARP if reason.contains("CalculiX") => "CalculiX 校核失败 · 请检查求解器配置",
        WARP => "翘曲校核",
        _ => tool,
    };
    format!("{label} · {reason}")
}

fn status_summary(text: &str) -> String {
    // Keep full measurements together when shortening an unusually long engine reply.
    let Some((end, _)) = text.char_indices().nth(216) else {
        return text.to_owned();
    };
    let head = &text[..end];
    let cut = head.rfind(" · ").filter(|i| *i >= end / 2).unwrap_or(end);
    format!("{}…", head[..cut].trim_end())
}

#[derive(Default)]
pub(super) struct Engineering {
    pending: BTreeMap<&'static str, Request>,
    pub(super) explorer: super::tradeoff::Explorer,
    pub(super) wall: Option<(String, String, WallSizingResult)>,
    pub wall_picker: Option<(String, bool)>,
    pub boundaries: super::mechanical::Boundaries,
    pub stress_attempt: String,
    pub recipes: BTreeMap<String, Value>,
    pub purchases: solid_domain::procurement::Specifications,
    pub step_links: solid_ingest::linked_step::Links,
    pub plans: super::adaptation::Plans,
    pub layouts: super::fill::Layouts,
    pub reports: BTreeMap<String, (String, Value)>,
    pub fit_edit: super::fit_edit::Edit,
    pub fit_check: Option<super::fit_edit::Check>,
    // Keep transport state separate from per-tool rejections. A background
    // stress refresh must not erase an infeasible allocation or vice versa.
    pub error: String,
    failures: BTreeMap<String, Failure>,
}

struct Failure {
    revision: String,
    part: Option<String>,
    reason: String,
}

struct Request {
    id: Option<u64>,
    revision: String,
    part: String,
    args: Value,
    per_part: bool,
}

fn number(v: &Value, field: &str) -> Result<f32, String> {
    v[field]
        .as_f64()
        .filter(|x| x.is_finite())
        .map(|n| n as f32)
        .ok_or_else(|| format!("缺少工程计算字段 {field}"))
}
fn scenario(s: LoadScenario) -> &'static str {
    match s {
        LoadScenario::CantileverLoad => "cantilever_load",
        LoadScenario::DropEnclosure => "drop_enclosure",
        LoadScenario::RotaryTorque => "torque_drive",
        LoadScenario::PrecisionMount => "precision_optical",
    }
}

impl StudioState {
    pub(super) fn cancel_advisor_request(&mut self) {
        self.engineering.pending.remove(ADVISE);
        self.engineering.failures.remove(ADVISE);
        self.stop_trade_preview();
        self.engineering.explorer.axis = TradeAxis::Batch;
    }
    pub(super) fn cancel_optimizer_request(&mut self) {
        self.engineering.pending.remove(OPTIMIZE);
        self.engineering.failures.remove(OPTIMIZE);
        self.engineering.reports.remove(OPTIMIZE);
    }
    pub fn material_for(&self, kind: ProcessKind) -> String {
        match kind {
            ProcessKind::Fdm => self.fdm_filament.preset().name.into(),
            ProcessKind::SlsMjf => self.sls.grade(&self.selected_part_id).into(),
            ProcessKind::Cnc => "Al 6061-T6".into(),
            ProcessKind::Mold => self.mold.material_id.clone(),
            ProcessKind::Sla => "光敏树脂".into(),
            ProcessKind::StandardHardware => self.engineering.purchases.get(&self.selected_part_id)
                .cloned().unwrap_or_else(||"采购规格待核".into()),
        }
    }

    pub(super) fn quotes(&self) -> Value {
        let Some(g) = &self.graph else {
            return Value::Null;
        };
        let mut rates = json!({});
        for p in g.parts.iter().filter(|p| p.metrics.printable_solid()) {
            let Some(id) = self.workspace.part_map.get(&p.part_id) else {
                continue;
            };
            let combined = g
                .units
                .iter()
                .any(|u| u.unit_id == p.unit_id && u.locked_indivisible && u.part_ids.len() > 1);
            for q in &p.options {
                let (piece, tool) = p.base_rates(q.process, combined);
                rates[id][q.process.wire_key()] = json!([piece, tool]);
                if q.process == ProcessKind::Mold {
                    rates[id]["mold_capacity"] = json!(p.mold_capacity);
                }
            }
        }
        rates
    }

    pub fn set_constraints(&mut self, budget: &str, scale: &str) -> Result<(), String> {
        let price = if budget.trim().is_empty() {
            self.advisor_goal.budget_cap_cny
        } else {
            budget
                .trim()
                .replace(',', "")
                .parse::<f64>()
                .map_err(|_| "请输入单台预算")?
        };
        let qty = if scale.trim().is_empty() {
            self.advisor_goal.scale_batch.max(self.batch_qty)
        } else {
            scale
                .trim()
                .replace(',', "")
                .parse::<u32>()
                .map_err(|_| "请输入放量批次")?
        };
        if !(0.0..=1e9).contains(&price) || qty < self.batch_qty || qty > 1_000_000 {
            return Err("预算不能为负，放量批次不得小于首批或超出 100 万".into());
        }
        if price != self.advisor_goal.budget_cap_cny || qty != self.advisor_goal.scale_batch {
            self.push_undo_snapshot();
            self.advisor_goal.budget_cap_cny = price;
            self.advisor_goal.scale_batch = qty;
            self.refresh_tco();
        }
        Ok(())
    }
    pub fn toggle_exclusion(&mut self) {
        let Some(p) = self.active_part() else {
            return;
        };
        let id = p.part_id.clone();
        let name = p.display_name.clone();
        self.push_undo_snapshot();
        let locked = &mut self.advisor_goal.locked_part_ids;
        let remove = locked.contains(&id);
        if remove {
            locked.retain(|p| p != &id);
        } else {
            locked.push(id);
        }
        self.refresh_tco();
        self.push_receipt(format!(
            "{} · {name}",
            if remove {
                "允许优化"
            } else {
                "维持当前工艺"
            }
        ));
    }

    pub fn engineering_pending(&self, tool: &str) -> bool {
        self.engineering.pending.contains_key(tool)
    }
    pub fn engineering_error(&self) -> &str {
        self.analysis_issue(&[]).unwrap_or("")
    }

    pub fn analysis_issue(&self, tools: &[&str]) -> Option<&str> {
        if !self.engineering.error.is_empty() {
            return Some(&self.engineering.error);
        }
        if self.engineering.failures.is_empty() {
            return None;
        }
        let revision = self.engineering_fingerprint();
        self.engineering.failures.iter().find_map(|(key, issue)| {
            ((tools.is_empty() || tools.contains(&key.as_str()))
                && issue.revision == revision
                && issue.part.as_ref().is_none_or(|id| id == &self.selected_part_id))
            .then_some(issue.reason.as_str())
        })
    }

    pub fn allocation_issue(&self) -> Option<&str> {
        self.analysis_issue(&[ADVISE, OPTIMIZE])
    }
    pub(super) fn finished_check(&self) -> bool {
        self.top_stage == TopStage::Ship && self.engineering.plans.values().any(|p| p.allowance.is_some())
    }
    pub fn current_report(&self, tool: &str) -> Option<&Value> {
        self.engineering
            .reports
            .get(tool)
            .filter(|(r, v)| {
                r == &self.engineering_fingerprint()
                    && (tool != DATUM || (v["studio_finished"] == true) == self.finished_check())
                    && (!matches!(tool, WALL | PACK | WARP | EJECT | DRAW)
                        || self
                            .workspace
                            .part_map
                            .get(&self.selected_part_id)
                            .is_some_and(|p| v["part_id"] == *p))
            })
            .map(|(_, v)| v)
    }
    pub(super) fn invalidate_engineering(&mut self) {
        self.engineering.pending.clear();
        self.engineering.explorer = Default::default();
        self.engineering.reports.clear();
        self.engineering.failures.clear();
        self.engineering.fit_edit = Default::default();
        self.engineering.fit_check = None;
        self.engineering.wall = None;
        self.engineering.stress_attempt.clear();
        self.fea_cache = Default::default();
        self.tco_cache.safety_factor = 0.;
        self.optimizer_result = None;
        self.refresh_v3_analyses();
        self.engineering.error = "连接中断，当前分析未验证".into();
    }

    pub(super) fn request_analysis(&mut self, tool: &'static str, args: Value, per_part: bool) {
        if self.graph.is_none() {
            return;
        }
        let revision = self.engineering_fingerprint();
        let part = self.selected_part_id.clone();
        if self
            .engineering
            .pending
            .get(tool)
            .is_some_and(|q| q.revision == revision && q.part == part && q.args == args)
        {
            return;
        }
        self.engineering.failures.remove(tool);
        self.engineering.reports.remove(tool);
        if tool == WALL {
            self.engineering.wall = None;
        }
        if tool == FIT {
            self.engineering.fit_edit = Default::default();
        }
        self.engineering.pending.insert(
            tool,
            Request {
                id: None,
                revision,
                part,
                args,
                per_part,
            },
        );
        self.poll_analyses();
    }

    pub(super) fn poll_analyses(&mut self) -> bool {
        if self.engineering.pending.is_empty() {
            return false;
        }
        if !self.engine_ready() {
            if !self.workspace.engine_error.is_empty() && !self.workspace.loading {
                self.invalidate_engineering();
                self.engineering.error = self.workspace.engine_error.clone();
                self.status_toast = self.engineering.error.clone();
                self.push_receipt(self.status_toast.clone());
                return true;
            }
            return false;
        }
        let tools = self
            .engineering
            .pending
            .iter()
            .filter_map(|(t, q)| q.id.is_none().then_some(*t))
            .collect::<Vec<_>>();
        if tools.is_empty() {
            return false;
        }
        let rev = self.engineering_fingerprint();
        for tool in tools {
            let Some(mut req) = self.engineering.pending.remove(tool) else {
                continue;
            };
            if req.revision != rev || (req.per_part && req.part != self.selected_part_id) {
                self.push_receipt("设计已更改，取消过期计算");
                continue;
            }
            if !self.octos_bridge.has_tool(tool) {
                self.analysis_error(tool, req.per_part, format!("引擎不支持 {tool}"));
                continue;
            }
            let mut args = req.args.clone();
            if req.per_part {
                let Some(id) = self.workspace.part_map.get(&req.part) else {
                    self.analysis_error(tool, req.per_part, "无法匹配零件".into());
                    continue;
                };
                args["part_id"] = json!(id);
            }
            if tool == ADVISE || tool == OPTIMIZE {
                let Ok(ids) = self
                    .advisor_goal
                    .locked_part_ids
                    .iter()
                    .map(|id| self.workspace.part_map.get(id).ok_or("无法匹配锁定件"))
                    .collect::<Result<Vec<_>, _>>()
                else {
                    self.analysis_error(tool, req.per_part, "请移除已不存在的锁定件".into());
                    continue;
                };
                args["locked_part_ids"] = json!(ids);
                args["process_pool"] = json!(self
                    .brief
                    .intent
                    .pool
                    .iter()
                    .map(|p| p.wire_key())
                    .collect::<Vec<_>>());
                args["studio_quotes"] = self.quotes();
            }
            if matches!(tool, FIT | YIELD | SWEEP) {
                args["cooling_layout"] = json!(self.cooling_layout());
            }
            if matches!(tool, ADVISE | STRESS | OPTIMIZE | SWEEP | FIT | YIELD) {
                args["mechanical_by_part"] = json!(self.mechanical_programs());
            }
            if matches!(
                tool,
                OPTIMIZE | ADVISE | STRESS | DATUM | FIT | SWEEP | YIELD | DRAW
            ) {
                let g = self.graph.as_ref().unwrap();
                let mut overrides = BTreeMap::new();
                for p in &g.parts {
                    if let Some(id) = self.workspace.part_map.get(&p.part_id) {
                        overrides.insert(id, p.assigned_process.wire_key());
                    }
                }
                args["studio_processes"] = json!(overrides);
                if !self.repaired_meshes.is_empty() {
                    let mut mesh_overrides = BTreeMap::new();
                    for (local_id, mesh_path) in &self.repaired_meshes {
                        if let Some(eng_id) = self.workspace.part_map.get(local_id) {
                            mesh_overrides.insert(eng_id, mesh_path.as_str());
                        }
                    }
                    if !mesh_overrides.is_empty() {
                        args["studio_mesh_overrides"] = json!(mesh_overrides);
                    }
                }
                let Ok(edits) = self.geometry_changes() else {
                    self.analysis_error(tool, req.per_part, "几何修改与零件对应失败".into());
                    continue;
                };
                args["geometry_changes"] = edits;
                args["studio_units"]=json!(g.units.iter().map(|u|json!({"id":u.unit_id,
                    "label":u.display_name,"locked":u.locked_indivisible,
                    "members":u.part_ids.iter().filter_map(|id|self.workspace.part_map.get(id)).collect::<Vec<_>>()
                })).collect::<Vec<_>>());
                args["studio_revision"] = json!(rev);
                args["studio_source_sha256"] = json!(self.workspace.source_sha256);
                if tool != OPTIMIZE {
                    args["batch_qty"] = json!(self.batch_qty);
                }
                if tool == DATUM {
                    // Present the rules once, on the approved nominal
                    // geometry. The issuer measures the corrected output.
                    if args["studio_finished"] != true {
                        if let Some(map) = args["geometry_changes"].as_object_mut() {
                            for v in map.values_mut() {
                                if let Some(obj) = v.as_object_mut() {
                                    obj.remove("allowance");
                                }
                            }
                        }
                    }
                    if let Some(pins) = args["spatial_pins"].as_array_mut() {
                        for pin in pins {
                            let id = pin["part_id"].as_str().unwrap_or("");
                            pin["part_id"] = json!(self.workspace.part_map.get(id));
                        }
                    }
                }
            }
            req.id = Some(self.octos_bridge.call_mcp_tool(tool, &args.to_string()));
            self.engineering.pending.insert(tool, req);
        }
        true
    }

    pub(super) fn clear_cooling(&mut self, error: String) {
        for key in [PACK, WARP, EJECT] {
            self.engineering.pending.remove(key);
            self.engineering.reports.remove(key);
            self.engineering.failures.remove(key);
        }
        self.analysis_error(PACK, true, error);
    }
    fn analysis_error(&mut self, tool: &str, per_part: bool, reason: String) {
        let message = format!("未验证 · {reason}");
        let issue = Failure {
            revision: self.engineering_fingerprint(),
            part: per_part.then(|| self.selected_part_id.clone()),
            reason: message.clone(),
        };
        self.engineering.failures.insert(tool.to_string(), issue);
        let summary = status_summary(&message);
        self.push_receipt(message);
        self.status_toast = summary;
    }

    pub(super) fn handle_analysis(&mut self, id: u64, tool: &str, ok: bool, v: &Value) -> bool {
        if !self
            .engineering
            .pending
            .get(tool)
            .is_some_and(|q| q.id == Some(id))
        {
            return false;
        }
        let req = self.engineering.pending.remove(tool).unwrap();
        if req.revision != self.engineering_fingerprint()
            || (req.per_part && req.part != self.selected_part_id)
        {
            return true;
        }
        if tool == STRESS {
            self.fea_cache.note = "静载未验证 · 可重试".into();
        }
        if !ok {
            self.analysis_error(tool, req.per_part, rejection_reason(tool, v));
            if std::env::var_os("SOLID_CAPTURE_ROOT").is_some() {
                eprintln!("[studio-ready] rejected {tool}");
            }
            return true;
        }
        if matches!(
            tool,
            OPTIMIZE | ADVISE | STRESS | DATUM | FIT | SWEEP | YIELD | DRAW
        ) && v["studio_revision"] != req.revision
        {
            self.analysis_error(tool, req.per_part, "引擎回执缺少匹配的设计版本".into());
            return true;
        }
        let result = match tool {
            OPTIMIZE => self.optimizer_reply(&req.revision, &req.args, v),
            PACK | WARP | EJECT => super::cooling::validate(
                tool,
                self.workspace
                    .part_map
                    .get(&req.part)
                    .map(String::as_str)
                    .unwrap_or(""),
                &req.args,
                v,
            ),
            "cnc_analyze_toolpath" => {
                if v["mesh_path"] != req.args["mesh_path"]
                    || v["batch_qty"] != req.args["batch_qty"]
                    || !v["options"].as_array().is_some_and(|a| a.len() == 3)
                    || v["toolpath_preview_only"] != true
                {
                    Err("机加工体检零件、数量或工艺缺失".into())
                } else {
                    self.receive_cnc(v)
                }
            }
            DRAW => self.validate_drawing(&req.args, v),
            WALL => self.resolve_wall(&req.args, v),
            ADVISE => self.resolve_advisor(&req, v),
            STRESS => self.resolve_stress(v),
            DATUM => self.validate_datums(v),
            FIT => self.validate_fit(v),
            SWEEP => self.validate_motion(&req.args, v),
            _ => Ok(v["summary_zh"]
                .as_str()
                .unwrap_or("引擎已返回分析数据")
                .to_string()),
        };
        match result {
            Ok(message) => {
                let revision = req.revision;
                let mut record = v.clone();
                if tool == FIT {
                    let mut samples = record["sampling"].take();
                    samples["studio_revision"] = json!(revision);
                    self.engineering
                        .reports
                        .insert(YIELD.into(), (revision.clone(), samples));
                }
                self.engineering
                    .reports
                    .insert(tool.to_string(), (revision, record));
                if matches!(tool, DATUM | FIT | SWEEP | YIELD) {
                    self.refresh_v3_analyses();
                }
                if std::env::var_os("SOLID_CAPTURE_ROOT").is_some() {
                    eprintln!("[studio-ready] {tool}");
                }
                if matches!(tool, PACK | WARP | EJECT) {
                    if let Some(r) = self.cooling_report() {
                        let verdict = if r.passes() { "估算通过" } else { "有风险" };
                        self.status_toast = format!(
                            "{} · {} · {verdict}",
                            self.mold.active_resin().short_tag,
                            r.summary()
                        );
                        self.push_receipt(self.status_toast.clone());
                        if std::env::var_os("SOLID_CAPTURE_ROOT").is_some() {
                            eprintln!("[studio-ready] cooling");
                        }
                    } else if [PACK, WARP, EJECT].iter().all(|t| !self.engineering_pending(t))
                        && self.analysis_issue(&[PACK, WARP, EJECT]).is_none()
                    {
                        self.analysis_error(tool, req.per_part, "冷却、翘曲或顶出回执不一致".into());
                    }
                    return true;
                }
                if tool == SWEEP && !self.physical_fit.missing_studies.is_empty() {
                    let missing = &self.physical_fit.missing_studies;
                    self.push_chat(
                        false,
                        format!(
                            "漂移未验证 · 缺少 {} 件的静载校核\n{}",
                            missing.len(),
                            missing.join("、")
                        ),
                    );
                }
                if tool != STRESS
                    || self
                        .graph
                        .as_ref()
                        .is_some_and(|g| g.color_mode == ColorCodeMode::StressHeatmap)
                {
                    self.status_toast = message.chars().take(132).collect();
                    self.push_receipt(self.status_toast.clone());
                }
            }
            Err(e) => {
                self.analysis_error(tool, req.per_part, e);
                if std::env::var_os("SOLID_CAPTURE_ROOT").is_some() {
                    eprintln!("[studio-ready] rejected {tool}");
                }
            }
        }
        true
    }

    pub fn wall_checked(&self) -> bool {
        self.engineering
            .wall
            .as_ref()
            .is_some_and(|(r, id, _)| r == &self.engineering_fingerprint() && id == &self.selected_part_id)
    }

    pub fn request_advisor_mix(&mut self) {
        self.engineering.explorer = Default::default();
        self.cancel_optimizer_request();
        self.optimizer_result = None;
        self.refresh_tco();
        let goal = &self.advisor_goal;
        let grade = match goal.surface_grade {
            SurfaceGrade::Functional => "industrial",
            SurfaceGrade::Consumer => "cosmetic_a_class",
            SurfaceGrade::OpticalFine => "optical",
        };
        let args = json!({"initial_batch":self.batch_qty,"scale_batch":goal.scale_batch.max(self.batch_qty),
            "surface_grade":grade,"scenario_template":scenario(goal.scenario),"load_kg":self.fea_load_kg,
            "min_fos":goal.target_safety,"budget_cap_cny":(goal.budget_cap_cny>0.).then_some(goal.budget_cap_cny)});
        self.status_toast = "等待引擎核对约束和工艺清单".into();
        self.request_analysis(ADVISE, args, false);
    }

    fn resolve_advisor(&mut self, req: &Request, v: &Value) -> Result<String, String> {
        let graph = self.graph.as_ref().ok_or("请先载入模型")?;
        if v["initial_batch"] != self.batch_qty
            || v["scale_batch"] != req.args["scale_batch"]
            || v["total_parts"] != graph.parts.len()
            || v["source_path"] != graph.source_path
            || v["scenario_template"] != req.args["scenario_template"]
            || (number(v, "load_kg")? - self.fea_load_kg).abs() > 1e-6
            || (number(v, "min_fos")? - self.advisor_goal.target_safety).abs() > 1e-6
            || v["budget_cap_cny"] != req.args["budget_cap_cny"]
        {
            return Err("推荐未采用本次批量、约束或模型".into());
        }
        if v["budget_pass"] != true || v["feasible"] == false {
            return Err(v["infeasible_reason"]
                .as_str()
                .unwrap_or("没有满足预算和制造约束的工艺分配")
                .into());
        }
        self.advisor_preview(v)
    }

    pub(super) fn request_datums(&mut self) {
        let pins = self
            .datum_lock
            .pins
            .iter()
            .map(|p| {
                json!({"pin_id":format!("pin-{}",p.pin_num),
            "part_id":p.part_id,"xyz":p.world_pos,"comment":p.note})
            })
            .collect::<Vec<_>>();
        self.request_analysis(
            DATUM,
            json!({"spatial_pins":pins,"studio_finished":self.finished_check()}),
            false,
        );
        self.datum_lock.datums.clear();
        self.datum_lock.clearance_rows.clear();
        self.datum_lock.insert_count = 0;
    }

    fn validate_fit(&mut self, v: &Value) -> Result<String, String> {
        let fit: solid_domain::AssemblyDeformedFitReport =
            serde_json::from_value(v.clone()).map_err(|_| "装配报告不完整")?;
        let mc: solid_domain::AssemblyMonteCarloYieldReport =
            serde_json::from_value(v["sampling"].clone()).map_err(|_| "装配抽样报告缺失")?;
        if !mc.matches_fit(&fit) || (!fit.pairs.is_empty() && mc.trials != 1000) {
            return Err("抽样与装配几何不符".into());
        }
        let g = self.graph.as_ref().ok_or("未载入模型")?;
        if g.parts.len() > 1
            && (fit.fields.len() != g.parts.len()
                || g.parts.iter().any(|p| {
                    self.workspace
                        .part_map
                        .get(&p.part_id)
                        .and_then(|id| fit.fields.get(id))
                        .is_none_or(|f| {
                            f.process.as_str() != p.assigned_process.wire_key()
                                || f.thermal
                                    .as_ref()
                                    .is_some_and(|t| t.cooling != self.cooling_layout())
                        })
                }))
        {
            return Err("加工模型、冷却方式或零件列表不符".into());
        }
        self.verify_and_offer(&fit, &mc)?;
        Ok(fit.summary_zh)
    }

    fn validate_motion(&self, args: &Value, v: &Value) -> Result<String, String> {
        let report: solid_domain::AssemblyContactFitReport =
            serde_json::from_value(v.clone()).map_err(|_| "运动轨迹不完整")?;
        if report.frame_count != 26
            || !report.frames_match()
            || report.joint.as_ref().map(|j| j.name.as_str()) != args["joint_name"].as_str()
            || (report.load_kg - self.fea_load_kg as f64).abs() > 0.006
        {
            return Err("关节、载荷或帧号不匹配".into());
        }
        if let Some(j) = &report.joint {
            if !report.joints.available.contains(j)
                || j.members.is_empty()
                || j.members
                    .iter()
                    .any(|id| self.workspace.part_map.get(id) != Some(id))
            {
                return Err("关节成员与当前装配不符".into());
            }
        } else if report.translations_mm.len() != self.workspace.part_map.len()
            || self
                .workspace
                .part_map
                .values()
                .any(|id| !report.translations_mm.contains_key(id))
        {
            return Err("运动轨迹缺少零件".into());
        }
        Ok(report.summary_zh)
    }

    pub fn change_joint(&mut self, offset: isize) {
        if self.engineering_pending(SWEEP) {
            self.push_receipt("正在核对运动轨迹");
            return;
        }
        self.stop_all_playback();
        let f = &mut self.physical_fit;
        let list = &f.joints.available;
        if list.is_empty() {
            self.push_receipt("当前模型没有已核验的活动关节");
            return;
        }
        let current = f
            .selected_joint
            .as_ref()
            .and_then(|j| list.iter().position(|p| p.name == j.name))
            .map_or(0, |i| i + 1);
        let i = (current as isize + offset).rem_euclid((list.len() + 1) as isize) as usize;
        let mut args = json!({"load_kg":self.fea_load_kg,"intermediate_frames":24});
        if i > 0 {
            args["joint_name"] = json!(list[i - 1].name);
        }
        f.phase_t = 0.;
        f.frames = 0;
        f.trace.clear();
        f.refined.clear();
        f.extra_checks = 0;
        f.first_contact_ratio = None;
        f.snap_force_n = None;
        f.snap = None;
        f.snap_issue.clear();
        f.sweep_pass = false;
        f.nominal_ok = None;
        f.predicted_ok = None;
        f.path_unresolved = false;
        f.drift_complete = false;
        f.missing_studies.clear();
        f.translations_mm.clear();
        f.selected_joint = None;
        f.drift_pass = false;
        f.first_contact_pair = None;
        self.request_analysis(SWEEP, args, false);
        self.push_receipt("核对装合态、限位及帧间碰撞…");
    }

    pub fn scrub_fit(&mut self, phase: f32) {
        if !phase.is_finite() || self.physical_fit.frames < 2 {
            return;
        }
        self.stop_all_playback();
        self.physical_fit.phase_t = phase.clamp(0., 1.);
        self.physical_fit.scrubbed = true;
    }

    pub(super) fn request_fit(&mut self) {
        self.physical_fit = PhysicalFitState::default();
        self.engineering.reports.remove(YIELD);
        self.request_analysis(FIT, json!({"auto_compensate":true,"trials":1000}), false);
        self.request_analysis(
            SWEEP,
            json!({"load_kg":self.fea_load_kg,"intermediate_frames":24}),
            false,
        );
    }

    pub fn review_engineering(&mut self, primary: bool) {
        match (self.adapt_sub_tab, primary) {
            (AdaptSubTab::WallSizing, true) => self.apply_wall_sizing_to_part(),
            (AdaptSubTab::WallSizing, false) => self.enter_adapt_sub_tab(AdaptSubTab::DatumLock),
            (AdaptSubTab::DatumLock, true) => self.request_datums(),
            (AdaptSubTab::DatumLock, false) => self.enter_adapt_sub_tab(AdaptSubTab::PhysicalFit),
            (AdaptSubTab::PhysicalFit, true) => self.fix_fit_interference_and_rerun(),
            (AdaptSubTab::PhysicalFit, false) => self.enter_ship_stage(),
            _ => {}
        }
    }
}

#[cfg(test)]
mod receipt_tests {
    use super::*;

    #[test]
    fn engineering_rejection_keeps_units_and_marks_shortened_messages() {
        let line = "part_002 · 变形 1.441 / 上限 1.000 mm";
        let text = rejection_reason(ADVISE, &json!(line));
        assert_eq!(text, format!("工艺组合 · {line}"));
        assert_eq!(status_summary(&text), text);
        assert!(rejection_reason(WARP, &json!("CalculiX 未运行")).contains("校核失败"));
        let long = format!("{} · {}", "预警".repeat(100), "长回复".repeat(30));
        assert_eq!(status_summary(&long), format!("{}…", "预警".repeat(100)));
        assert!(status_summary(&"曲".repeat(230)).ends_with('…'));
    }
}
