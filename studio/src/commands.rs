//! The chat composer only accepts complete commands. An actionable sentence
//! becomes typed data here. Confirmation never reinterprets the user's text.
use super::*;

#[derive(Clone, Debug)]
enum Change {
    Batch(u32),
    Load(f32),
    Strategy(GlobalStrategy),
    Cooling(Option<&'static str>, Option<CoolingChannelKind>),
    Ejector(f32),
    Slice(f32, &'static str),
    Assign(ProcessKind),
    Approval,
    Lock(bool),
    Strengthen,
    Queue,
    SimulatePrint(String),
    Export,
    Locate(String, bool),
    Camera(crate::model::CameraView),
    Gate(fill::GateEdit),
    Plane(Option<crate::model::Section>, Option<crate::model::Section>),
    FillLayer(FillField),
    Cnc(CncVariant),
    Printer(SlaPrinterArch),
    Compensate,
}

pub(super) struct Proposal {
    change: Change,
    revision: String,
    selected: String,
    stage: TopStage,
    process: AdaptProcess,
    scope: AdaptScopeMode,
    detail: String,
}

fn quantity(s: &str) -> Option<u32> {
    let raw = s.trim().trim_end_matches("units").trim_end_matches('台').trim();
    let mut groups = raw.split(',');
    let first = groups.next()?;
    if first.is_empty()
        || (raw.contains(',') && first.len() > 3)
        || groups.any(|s| s.len() != 3)
        || !raw.bytes().all(|b| b.is_ascii_digit() || b == b',')
    {
        return None;
    }
    raw.replace(',', "")
        .parse::<u32>()
        .ok()
        .filter(|n| (1..=50000).contains(n))
}

fn after<'a>(s: &'a str, prefixes: &[&str]) -> Option<&'a str> {
    prefixes.iter().find_map(|p| s.strip_prefix(p)).map(str::trim)
}

fn number(s: &str, lo: f32, hi: f32) -> Option<f32> {
    s.trim()
        .parse::<f32>()
        .ok()
        .filter(|x| x.is_finite() && (lo..=hi).contains(x))
}

/// The position is a percentage of the visible members’ CAD bounds.
/// Reject incomplete or out-of-range positions instead of silently
/// interpreting an unlabelled millimetre value as a percentage.
fn view_command(s: &str, current: Option<crate::model::Section>) -> Option<Change> {
    use crate::model::CameraView::*;
    let orientation = match s {
        "正视图" | "前视图" | "主视图" | "front view" => Some(Front),
        "后视图" | "背视图" | "back view" | "rear view" => Some(Back),
        "俯视图" | "顶视图" | "top view" => Some(Top),
        "仰视图" | "底视图" | "bottom view" => Some(Bottom),
        "右视图" | "right view" => Some(Right),
        "左视图" | "left view" => Some(Left),
        "复位视角" | "重置视图" | "reset view" => Some(Home),
        "正交" | "正交投影" | "orthographic" | "orthographic view" => Some(Orthographic),
        "透视" | "透视投影" | "perspective" | "perspective view" => Some(Perspective),
        _ => None,
    };
    if let Some(view) = orientation {
        return Some(Change::Camera(view));
    }
    let old = current.unwrap_or_default();
    let field = match s {
        "查看汇合线" | "查看熔接线" | "show weld lines" => Some(FillField::Meetings),
        "查看排气" | "查看困气" | "show vent review" | "show air traps" => {
            Some(FillField::VentReview)
        }
        "查看前沿温度" | "show flow temperature" => Some(FillField::Temperature),
        "查看腔压" | "show cavity pressure" => Some(FillField::Pressure),
        "查看充模时间" | "show fill time" => Some(FillField::Arrival),
        _ => None,
    };
    if let Some(field) = field {
        return Some(Change::FillLayer(field));
    }
    if matches!(s, "关闭剖切" | "退出剖切" | "close section" | "exit section") {
        return current.map(|_| Change::Plane(current, None));
    }
    if matches!(s, "反向剖切" | "反转剖切" | "flip section") {
        return current.map(|p| {
            Change::Plane(
                current,
                Some(crate::model::Section {
                    reverse: !p.reverse,
                    ..p
                }),
            )
        });
    }
    let raw = after(s, &["section ", "cross section ", "剖切", "剖面"])?;
    let (axis, value) = match raw.chars().next()? {
        'x' => (SectionAxis::X, &raw[1..]),
        'y' => (SectionAxis::Y, &raw[1..]),
        'z' => (SectionAxis::Z, &raw[1..]),
        _ => return None,
    };
    let value = value.trim().trim_start_matches('轴').trim();
    let ratio = if value.is_empty() {
        0.5
    } else {
        number(value.strip_suffix(['%', '％'])?, 1., 99.)? / 100.
    };
    Some(Change::Plane(
        current,
        Some(crate::model::Section {
            axis,
            ratio,
            reverse: old.reverse,
        }),
    ))
}

/// Gate numbers are one-based in the UI. All three coordinates and the
/// unit must be explicit. Keep malformed coordinates out of other parsers.
fn gate_command(raw: &str) -> Option<(usize, [f32; 3])> {
    let (gate, value) = raw.split_once(" to ").or_else(|| raw.split_once('到'))?;
    let gate = gate.trim().strip_prefix('#').unwrap_or(gate.trim());
    let gate: usize = gate.parse().ok()?;
    let value = value.trim();
    let value = value
        .strip_suffix("mm")
        .or_else(|| value.strip_suffix("毫米"))?
        .trim();
    let value = match value.strip_prefix('(') {
        Some(body) => body.strip_suffix(')')?,
        None => value,
    };
    let fields = if value.contains([',', '，']) {
        value.split([',', '，']).collect::<Vec<_>>()
    } else {
        value.split_whitespace().collect::<Vec<_>>()
    };
    let [x, y, z] = fields.as_slice() else {
        return None;
    };
    let coordinate = |s: &str| s.trim().parse::<f32>().ok().filter(|n| n.is_finite());
    Some((gate, [coordinate(x)?, coordinate(y)?, coordinate(z)?]))
}

fn parse_change(s: &str) -> Option<Change> {
    use Change::*;
    if let Some(raw) = after(
        s,
        &[
            "把批量改为",
            "把批量改成",
            "批量设为",
            "批量改为",
            "批量改成",
            "设置批量",
            "改成",
            "改为",
            "拉到",
            "调到",
            "set batch to ",
            "change batch to ",
            "set quantity to ",
            "change quantity to ",
            "set batch ",
        ],
    ) {
        return quantity(raw.trim_end_matches("重算工艺")).map(Batch);
    }
    if let Some(raw) = after(
        s,
        &[
            "set load to ",
            "set load ",
            "载荷改为",
            "负载设为",
            "设置负载",
            "查看 ",
            "查看",
        ],
    ) {
        let v = raw
            .trim_end_matches("末端负载受力热图")
            .trim_end_matches("受力热图")
            .trim();
        return number(
            v.strip_suffix("kg").or_else(|| v.strip_suffix("公斤"))?,
            0.01,
            20.,
        )
        .map(Load);
    }
    if let Some(raw) = after(s, &["改 ", "填充改为", "set infill to ", "reslice at "]) {
        let (n, method) = raw.split_once('%')?;
        let pat = match method.trim().trim_end_matches("重切").trim() {
            "gyroid" | "螺旋" => "gyroid",
            "grid" | "网格" => "grid",
            "triangles" | "三角" => "triangles",
            _ => return None,
        };
        return number(n, 5., 95.).map(|p| Slice(p, pat));
    }
    if let Some(raw) = after(
        s,
        &[
            "把当前件改为",
            "当前工艺改为",
            "切换工艺为",
            "assign to ",
            "set process to ",
            "change process to ",
        ],
    ) {
        return match raw {
            "fdm" => Some(Assign(ProcessKind::Fdm)),
            "cnc" => Some(Assign(ProcessKind::Cnc)),
            "sla" => Some(Assign(ProcessKind::Sla)),
            "mold" | "注塑" => Some(Assign(ProcessKind::Mold)),
            "sls" | "mjf" => Some(Assign(ProcessKind::SlsMjf)),
            _ => None,
        };
    }
    if let Some(raw) = after(
        s,
        &[
            "换 ",
            "材料改为",
            "切换材料为",
            "set resin to ",
            "change resin to ",
            "set material to ",
        ],
    ) {
        let id = raw.trim_end_matches("对比").trim();
        let spec = resin_catalog_50()
            .iter()
            .find(|m| m.id.eq_ignore_ascii_case(id) || m.short_tag.eq_ignore_ascii_case(id))
            .map(|m| m.id)
            .or(match id {
                "pa66+gf30" | "pa66-gf30" => Some("pa66_gf30"),
                "abs" => Some("abs_pa757"),
                "pc/abs" => Some("pc_abs"),
                "pom" => Some("pom_500p"),
                _ => None,
            })?;
        return Some(Cooling(Some(spec), None));
    }
    Some(match s {
        "切直钻水路并换 pom 对比冷却翘曲" => {
            Cooling(Some("pom_500p"), Some(CoolingChannelKind::StraightDrilled))
        }
        "切直钻水路对比" | "切直钻水路" | "use straight cooling" => {
            Cooling(None, Some(CoolingChannelKind::StraightDrilled))
        }
        "切随形水路" | "use conformal cooling" => Cooling(None, Some(CoolingChannelKind::Conformal)),
        "增大顶针 Ø6mm 消除顶白" | "增大顶针 ø6mm 消除顶白" | "增大顶针 ø6mm" | "增大顶针 Ø6mm" => {
            Ejector(6.)
        }
        "切换零开模试产" | "切换零开模" | "use zero tooling" => {
            Strategy(GlobalStrategy::ZeroMold)
        }
        "切换混搭最优" | "use hybrid strategy" => Strategy(GlobalStrategy::HybridOptimal),
        "切换全钢模" | "use steel tooling" => Strategy(GlobalStrategy::AllSteel),
        "开始打印" | "下发打印" | "发送到打印队列" | "queue print" | "send to printer" | "start printing" => {
            Queue
        }
        "导出交付包" | "按制造单元导出" | "export package" | "export units" => Export,
        "定型当前零件" | "定型当前件" | "确认定型" | "commit current part" => Approval,
        "锁定当前单元" | "lock current unit" => Lock(true),
        "解锁当前单元" | "unlock current unit" => Lock(false),
        "强化高危件" | "strengthen risky parts" => Strengthen,
        "修正物理试装" | "修复变形干涉" | "compensate fit" => Compensate,
        "cnc 切三轴扩角 r3.0" | "切三轴扩角 r3.0" => Cnc(CncVariant::ThreeAxisRelaxR3),
        "切换五轴 cnc" => Cnc(CncVariant::FiveAxisOneSetup),
        "切工业激光 sla" | "切到工业激光 sla" => Printer(SlaPrinterArch::TopDownLaser),
        "切桌面倒挂 msla" => Printer(SlaPrinterArch::BottomUpMsla),
        _ => return None,
    })
}

impl StudioState {
    pub fn proposal_text(&self) -> Option<&str> {
        self.prompt_proposal.as_ref().map(|p| p.detail.as_str())
    }

    fn change_description(&self, change: &Change) -> Result<String, String> {
        use Change::*;
        let part = self.active_part().ok_or("请先选择部件")?;
        let unit = self.active_unit_for_selected_part().ok_or("缺少制造单元")?;
        let ids = if unit.locked_indivisible || self.adapt_scope == AdaptScopeMode::IndivisibleUnit {
            unit.part_ids.join(", ")
        } else {
            part.part_id.clone()
        };
        let rev = self.engineering_fingerprint();
        Ok(match change {
            Batch(n) => format!("首批 {} → {n} 台 · 重算工艺报价", self.batch_qty),
            Load(v) => format!("载荷 {:.2} → {v:.2} kg · 重新求解", self.fea_load_kg),
            Strategy(k) => {
                self.graph.as_ref().ok_or("请先载入模型")?.strategy_plan(*k,self.assignment_rules())?;
                format!("全机策略 {:?} → {k:?}", self.strategy)
            },
            Cooling(material, kind) => format!(
                "树脂 {} → {} · 水路 {} → {}",
                self.mold.material_id,
                material.as_ref().map_or(self.mold.material_id.as_str(), |s| *s),
                self.mold.cooling_type.label(),
                kind.unwrap_or(self.mold.cooling_type).label()
            ),
            Ejector(d) => format!("顶针 Ø{} → Ø{d} mm", self.mold.ejector_pin_dia_mm),
            Slice(n, k) => format!(
                "FDM 填充 {}% {} → {n}% {k}",
                self.slice_params.infill_pct, self.slice_params.infill_pattern
            ),
            Assign(k) => {
                let mut preview=self.graph.clone().ok_or("请先载入模型")?;
                preview.assign_member(&self.selected_part_id,*k,DecisionState::Exploring,
                    self.adapt_scope==AdaptScopeMode::IndivisibleUnit,self.assignment_rules())?;
                format!("{ids} · {} → {} · 需重新定型",part.assigned_process.display_label(),k.display_label())
            },
            Lock(b) => format!(
                "{} · 锁定 {} → {}",
                unit.display_name, unit.locked_indivisible, *b
            ),
            Strengthen => format!(
                "将未达 {:.2}× 或变形超限的可编辑单元改为 CNC 并重新求解",
                self.advisor_goal.target_safety
            ),
            Approval => format!("{ids} · 确认当前 {} 方案", self.adapt_process.label()),
            SimulatePrint(job) => {
                if self.printer_job.active
                    || self.printer_job.profile != PrinterProfile::BambuX1C
                    || !matches!(
                        self.printer_job.status.as_str(),
                        "queued" | "finished" | "cancelled"
                    )
                    || !self.can_release_production_pack().0
                {
                    return Err("请先将当前签核通过的 FDM 文件加入虚拟队列。".into());
                }
                format!(
                    "Fab 虚拟打印 · 20×\n{} · {} 层 · {:.1} g\n{} · 不连接实体机",
                    self.printer_job.file_label,
                    self.printer_job.layer_count,
                    self.printer_job.est_material_g,
                    job
                )
            }
            Queue => format!("版本 {} → {:?} 虚拟队列", solid_domain::prefix(&rev, 12), self.printer_profile),
            Export => format!("生成版本 {} · {} 台 · 校验完成后发布", solid_domain::prefix(&rev, 12), self.batch_qty),
            Gate(edit) => edit.detail.clone(),
            Camera(view) => {
                if !matches!(self.top_stage, TopStage::Import | TopStage::Allocate) {
                    return Err("请在装配或分配阶段调整整机视角".into());
                }
                format!("切换到{}", view.label())
            }
            Plane(_, target) => {
                if !matches!(self.top_stage, TopStage::Import | TopStage::Allocate) {
                    return Err("请在装配或分配阶段剖切".into());
                }
                match target {
                    Some(p) => format!(
                        "{:?} 轴剖切 {:.0}% · {}",
                        p.axis,
                        p.ratio * 100.,
                        if p.reverse { "反向" } else { "正向" }
                    ),
                    None => "关闭剖切".into(),
                }
            }
            FillLayer(field) => format!(
                "切换表面充模估算 · {}",
                match field {
                    FillField::Meetings => "汇合线",
                    FillField::VentReview => "排气复核区",
                    FillField::Arrival => "到达时间",
                    FillField::Pressure => "终态腔压",
                    FillField::Temperature => "前沿温度",
                }
            ),
            Locate(id, cut) => format!("{} {id} · 保留当前工艺", if *cut { "临时剖切" } else { "定位" }),
            Cnc(k) => format!("CNC {:?} → {k:?}", self.cnc.variant),
            Printer(k) => format!("SLA {:?} → {k:?}", self.sla.printer_arch),
            Compensate => "计算物理试装让位方案并重新校验".into(),
        })
    }

    pub fn resolve_prompt(&mut self, accept: bool) {
        let Some(p) = self.prompt_proposal.take() else {
            return;
        };
        if !accept {
            self.push_chat(false, "已放弃建议，当前方案保持不变。".into());
            return;
        }
        if p.revision != self.engineering_fingerprint()
            || p.selected != self.selected_part_id
            || p.stage != self.top_stage
            || p.process != self.adapt_process
            || p.scope != self.adapt_scope
        {
            self.push_chat(false, "设计或选区已变更，建议已失效。请重新输入。".into());
            return;
        }
        self.execute_change(p.change);
    }

    fn execute_change(&mut self, c: Change) {
        use Change::*;
        match c {
            Batch(n) => {
                self.set_global_batch(n);
                if self.ai_follow {
                    self.enter_allocate_stage();
                }
            }
            Load(n) => {
                if self.ai_follow {
                    self.enter_import_stage();
                }
                self.set_fea_load_kg(n);
            }
            Strategy(k) => {
                self.apply_global_strategy(k);
                if self.ai_follow {
                    self.enter_allocate_stage();
                }
            }
            Cooling(m, k) => {
                let changed = k.is_some_and(|v| v != self.mold.cooling_type)
                    || m.is_some_and(|v| v != self.mold.material_id);
                if changed {
                    self.push_undo_snapshot();
                }
                if let Some(kind) = k {
                    self.mold.cooling_type = kind;
                }
                if let Some(material) = m {
                    self.mold.material_id = material.into();
                }
                if changed {
                    self.mold_settings_changed();
                }
                if self.ai_follow {
                    self.mold.sub_mode = MoldSubMode::CoolingWarpage;
                    self.enter_adapt_process(AdaptProcess::Mold, None);
                }
                self.dispatch_mold_v22_mcp_sync();
            }
            Ejector(d) => {
                if d != self.mold.ejector_pin_dia_mm {
                    self.push_undo_snapshot();
                    self.mold.ejector_pin_dia_mm = d;
                    self.mold_settings_changed();
                }
                self.dispatch_mold_v22_mcp_sync();
            }
            Slice(n, pat) => self.reslice_active_node(n, pat),
            Assign(k) => {
                let Some(mut g) = self.graph.clone() else {return;};
                let group = self.adapt_scope == AdaptScopeMode::IndivisibleUnit;
                if let Err(e) = g.assign_member(&self.selected_part_id, k, DecisionState::Exploring, group,self.assignment_rules()) {
                    self.push_chat(false, e);
                    return;
                }
                self.push_undo_snapshot();
                self.graph = Some(g);
            }
            Approval => {
                self.commit_active_node();
                return;
            }
            Lock(target) => {
                if self
                    .active_unit_for_selected_part()
                    .is_some_and(|u| u.locked_indivisible != target)
                {
                    self.toggle_active_unit_lock();
                }
            }
            Strengthen => {
                self.strengthen_risky_parts_to_cnc();
            }
            Compensate => self.fix_fit_interference_and_rerun(),
            SimulatePrint(job) => {
                let result = if job != self.printer_job.job_id {
                    Err("排队任务已更改，请重新确认。".into())
                } else {
                    self.start_virtual()
                };
                self.push_chat(
                    false,
                    result
                        .err()
                        .unwrap_or_else(|| "已请求启动虚拟打印，正在校验打印包。".into()),
                );
                return;
            }
            Queue => {
                if let Err(e) = self.dispatch_to_printer_queue() {
                    self.push_chat(false, e);
                }
                return;
            }
            Export => {
                if self.ai_follow {
                    self.enter_ship_stage();
                }
                self.export_atomic_units();
                return;
            }
            Gate(edit) => {
                match self.confirm_gate(edit) {
                    Ok(()) => self.push_chat(false, format!("已移动浇口，可撤销。{}", self.fill_detail())),
                    Err(e) => self.push_chat(false, e),
                }
                return;
            }
            Camera(view) => {
                self.change_camera(view);
                self.push_chat(false, format!("已切换到{}。", view.label()));
                return;
            }
            Plane(expected, target) => {
                if self.current_section() != expected {
                    self.push_chat(false, "剖切平面已改变，请重新输入。".into());
                    return;
                }
                if let Some(p) = target {
                    self.move_section(p.axis, p.ratio, p.reverse, true);
                    self.push_chat(
                        false,
                        format!(
                            "已沿 {:?} 轴剖切 {:.0}% · {}",
                            p.axis,
                            p.ratio * 100.,
                            if p.reverse { "反向" } else { "正向" }
                        ),
                    );
                } else {
                    self.hide_section();
                    self.push_chat(false, "已关闭剖切。".into());
                }
                return;
            }
            FillLayer(field) => {
                self.inspect_mold(MoldSubMode::Moldflow);
                self.set_fill_field(field);
                self.push_chat(false, self.fill_detail());
                return;
            }
            Locate(id, section) => {
                self.locate_part(&id, section);
                return;
            }
            Cnc(k) => {
                self.select_cnc_method(k);
                if self.ai_follow {
                    self.enter_adapt_process(AdaptProcess::Cnc, None);
                }
            }
            Printer(k) => {
                self.set_sla_printer_arch(k);
                if self.ai_follow {
                    self.enter_adapt_process(AdaptProcess::Sla, None);
                }
            }
        }
        self.refresh_tco();
        self.push_chat(
            false,
            format!(
                "已更新当前方案 · {} 台 · 单台 {}。可撤销。",
                self.batch_qty,
                self.unit_budget_label()
            ),
        );
    }

    fn locate_part(&mut self, id: &str, section: bool) {
        if section && !matches!(self.top_stage, TopStage::Import | TopStage::Allocate) {
            self.push_chat(false, "请在装配或分配阶段检视零件剖面。".into());
            return;
        }
        if self.brief.busy() {
            self.push_chat(false, "请稍候，正在测量父级接口。".into());
            return;
        }
        self.begin_inspection(id, section);
        // Selection is independent of process assignment and navigation.
        if self.top_stage == TopStage::Adapt {
            self.select_part_in_adapt(id);
        } else {
            // Focusing a housing must not toggle the peel switch.
            if let Some(p) = self.graph.as_ref().and_then(|g| g.part_by_id(id)) {
                self.selected_part_id = id.into();
                self.expanded_unit_id = p.unit_id.clone();
                self.pending_camera_focus_part = self.brief.inspection.is_none().then(|| id.into());
                self.restore_controls();
                self.refresh_v3_analyses();
            }
        }
        let action = if section { "已临时剖切" } else { "已定位" };
        self.push_chat(false, format!("{action} {id}。"));
    }

    pub fn run_ai_prompt(&mut self, raw: &str) {
        self.route_command(raw, false);
    }

    /// True when `raw` matches a deterministic local Studio CAD command rather than
    /// an open-ended question or UX report meant for the persistent Codex assistant.
    pub fn matches_local_command(&self, raw: &str) -> bool {
        let raw = raw.trim();
        if raw.is_empty() {
            return false;
        }
        let folded = raw.to_ascii_lowercase();
        let s = folded.trim_end_matches(['。', '.', '!', '！']).trim();
        if after(s, &["ask ", "咨询 ", "codex ", "/codex "]).is_some()
            || is_negated_or_question_prompt(s)
        {
            return false;
        }
        if matches!(
            s,
            "取消"
                | "放弃建议"
                | "cancel"
                | "reject"
                | "确认应用"
                | "确认修改"
                | "confirm change"
                | "apply change"
                | "undo"
                | "撤销"
                | "撤回"
                | "redo"
                | "重做"
        ) {
            return true;
        }
        let s = s
            .strip_prefix("please ")
            .or_else(|| s.strip_prefix("请"))
            .unwrap_or(s)
            .trim();
        if s.contains("寻优")
            || s.starts_with("optimize")
            || (s.contains("压到") && s.contains("成本"))
            || matches!(
                s,
                "方案 a"
                    | "方案 b"
                    | "方案 c"
                    | "方案a"
                    | "方案b"
                    | "方案c"
                    | "virtual print status"
                    | "打印进度"
                    | "虚拟打印进度"
                    | "show print progress"
                    | "pause virtual print"
                    | "暂停虚拟打印"
                    | "resume virtual print"
                    | "继续虚拟打印"
                    | "stop virtual print"
                    | "停止虚拟打印"
                    | "start virtual print"
                    | "开始虚拟打印"
            )
            || after(s, &["move gate ", "移动浇口", "挪动浇口"]).is_some()
            || parse_change(s).is_some()
            || view_command(s, self.current_section()).is_some()
        {
            return true;
        }
        if let Some((verb, _)) = s.split_once('@') {
            if matches!(
                verb.trim(),
                "" | "剖切"
                    | "剖面"
                    | "查看剖面"
                    | "section"
                    | "cross section"
                    | "高亮"
                    | "定位"
                    | "显示"
                    | "highlight"
                    | "show"
                    | "select"
                    | "focus"
                    | "聚焦"
            ) {
                return true;
            }
        }
        if let Some(raw_peel) = after(s, &["动感掀开", "掀开", "展开", "peel ", "explode "]) {
            if number(
                raw_peel
                    .trim_end_matches("并按进展染色")
                    .trim()
                    .trim_end_matches('%'),
                0.,
                100.,
            )
            .is_some()
            {
                return true;
            }
        }
        matches!(
            s,
            "返回整机"
                | "返回整机视图"
                | "show assembly"
                | "import"
                | "切到成本分配"
                | "allocate"
                | "打开交付"
                | "show delivery"
                | "ship"
                | "演示五轴 cnc 切削"
                | "演示五轴切削"
                | "打开 cnc"
                | "show cnc"
                | "演练注塑倒模"
                | "演示倒模"
                | "打开注塑"
                | "show mold"
                | "演练注塑改模仿真倒圆角"
                | "演练注塑改模仿真"
                | "演示改模"
                | "演练冷却翘曲"
                | "查看冷却"
                | "show cooling"
                | "查看模流"
                | "演练模流"
                | "拔模检查"
                | "查看拔模"
                | "拔模分析"
                | "检查拔模"
                | "draft analysis"
                | "show draft"
                | "模具工程"
                | "分型抽芯"
                | "自动分型"
                | "滑块检查"
                | "mold split"
                | "校核镶件"
                | "镶件强度"
                | "镶件有限元"
                | "insert strength"
                | "逐面核验"
                | "creo 对照"
                | "核对拔模角"
                | "draft audit"
                | "镶件复核"
                | "检查镶件"
                | "插穿检查"
                | "insert review"
                | "切到光敏 sla 拉升"
                | "打开 sla"
                | "show sla"
                | "sla 切抽壳剖面"
                | "切抽壳剖面"
                | "打开 fdm"
                | "show fdm"
                | "打开 sls"
                | "切到尼龙烧结"
                | "show sls"
                | "反算壁厚与加强筋"
                | "反算壁厚"
                | "壁厚反算"
                | "show wall sizing"
                | "核对候选基准"
                | "基准锁"
                | "查看基准"
                | "show datums"
                | "检查物理试装良率"
                | "物理试装"
                | "查看良率"
                | "show fit"
                | "查看卡扣"
                | "试装卡扣"
                | "打开装配图册"
                | "查看装配图册"
                | "show guide"
                | "查看三视图"
                | "打开2d图纸"
                | "show drawing"
                | "整组查看"
                | "不可分整组"
                | "单件精调"
                | "进展染色"
                | "show progress"
                | "成本热力"
                | "工艺染色"
                | "实体原色"
                | "合拢"
                | "完整整机"
                | "full view"
                | "仅看内部"
                | "show interior"
                | "查看最小件"
                | "定位垫片"
                | "播放"
                | "play"
                | "暂停"
                | "pause"
        )
    }

    pub fn try_run_local_command(&mut self, raw: &str) -> bool {
        if self.matches_local_command(raw) {
            self.route_command(raw, false);
            true
        } else {
            false
        }
    }
    pub fn adapt_caption(&self) -> &'static str {
        match self.adapt_sub_tab {
            AdaptSubTab::WallSizing => "壁厚刚度反算",
            AdaptSubTab::DatumLock => "基准与公差",
            AdaptSubTab::PhysicalFit => "物理试装",
            AdaptSubTab::ProcessSim => self.adapt_process.label(),
        }
    }

    /// Keep chip captions and commands together. Engineering tabs own their
    /// actions even when a process simulation was active on the previous tab.
    pub fn stage_shortcuts(&self) -> [(&'static str, &'static str); 3] {
        let cmd = |q| (q, q);
        let optimize = ("✦ AI 自主寻优", "按当前批量和目标寻优");
        let batch = ("拉到 1,000 台", "拉到 1,000 台重算工艺");
        let cnc = cmd("演示五轴 CNC 切削");
        let export = cmd("按制造单元导出");
        let engineering = [
            cmd("反算壁厚与加强筋"),
            cmd("核对候选基准"),
            cmd("检查物理试装良率"),
        ];
        match self.top_stage {
            TopStage::Import => [
                if self.graph.as_ref().is_some_and(|g| g.parts.len() == 1) {
                    if self.current_section().is_some() {
                        cmd("关闭剖切")
                    } else {
                        cmd("剖切 X 50%")
                    }
                } else {
                    cmd("动感掀开 65%")
                },
                ("受力热图 1kg", "查看 1.0 kg 末端负载受力热图"),
                optimize,
            ],
            TopStage::Allocate => [batch, cmd("切换零开模试产"), optimize],
            TopStage::Ship => [export, cmd("返回整机视图"), batch],
            TopStage::Adapt if self.adapt_sub_tab != AdaptSubTab::ProcessSim => engineering,
            TopStage::Adapt => match self.adapt_process {
                AdaptProcess::Fdm => [cmd("改 30% Gyroid 重切"), cmd("演练注塑倒模"), cnc],
                AdaptProcess::Mold if self.mold.sub_mode == MoldSubMode::CoolingWarpage => [
                    cmd("换 PA66+GF30 对比"),
                    cmd("切直钻水路对比"),
                    cmd("增大顶针 Ø6mm"),
                ],
                AdaptProcess::Mold => [cmd("演练冷却翘曲"), cmd("演练注塑改模仿真"), cnc],
                AdaptProcess::Cnc => [
                    ("切三轴扩角 R3.0", "CNC 切三轴扩角 R3.0"),
                    cmd("切到光敏 SLA 拉升"),
                    export,
                ],
                AdaptProcess::Sla => [
                    cmd(if self.sla.printer_arch == SlaPrinterArch::BottomUpMsla {
                        "切工业激光 SLA"
                    } else {
                        "切桌面倒挂 MSLA"
                    }),
                    cmd("切抽壳剖面"),
                    export,
                ],
                AdaptProcess::Sls | AdaptProcess::SheetMetal | AdaptProcess::VacuumCast => engineering,
            },
        }
    }

    pub fn run_quick_action(&mut self, raw: &str) {
        self.route_command(raw, true);
    }

    fn route_command(&mut self, raw: &str, button: bool) {
        let raw = raw.trim();
        if raw.is_empty() {
            return;
        }
        self.push_chat(true, raw.into());
        let folded = raw.to_ascii_lowercase();
        let s = folded.trim_end_matches(['。', '.', '!', '！']).trim();
        if matches!(s, "取消" | "放弃建议" | "cancel" | "reject") {
            if self.prompt_proposal.is_some() {
                self.resolve_prompt(false);
            } else {
                self.push_chat(false, "没有待应用的建议。".into());
            }
            return;
        }
        if matches!(s, "确认应用" | "确认修改" | "confirm change" | "apply change") {
            if self.prompt_proposal.is_some() {
                self.resolve_prompt(true);
            } else {
                self.push_chat(false, "请先查看具体变更。".into());
            }
            return;
        }
        self.prompt_proposal = None;
        if is_negated_or_question_prompt(s) {
            let reply = if s.contains("打印") || s.contains("print") {
                "没有下发任务。仅经校验的交付包可提交到虚拟打印队列。".to_owned()
            } else if s.contains("台") || s.contains("batch") || s.contains("quantity") {
                format!(
                    "当前首批 {} 台，单台估算 {}。如需修改，请输入“设置批量 500”。",
                    self.batch_qty,
                    self.unit_budget_label()
                )
            } else {
                format!("未执行变更。{}", self.live_context_summary())
            };
            self.push_chat(false, reply);
            return;
        }
        if matches!(s, "undo" | "撤销" | "撤回" | "redo" | "重做") {
            let changed = if matches!(s, "redo" | "重做") {
                self.redo_engineering_change()
            } else {
                self.undo_engineering_change()
            };
            self.push_chat(
                false,
                if changed {
                    "已更新工程并重新计算。"
                } else {
                    "没有对应的历史记录。"
                }
                .into(),
            );
            return;
        }
        let s = s
            .strip_prefix("please ")
            .or_else(|| s.strip_prefix("请"))
            .unwrap_or(s)
            .trim();
        if s.contains("寻优") || s.starts_with("optimize") || s.contains("压到") && s.contains("成本") {
            self.run_autonomous_optimizer(s);
            return;
        }
        if let Some(idx) = ["方案 a", "方案 b", "方案 c", "方案a", "方案b", "方案c"]
            .iter()
            .position(|p| s == *p)
        {
            let i = idx % 3;
            if let Some(result) = self.optimizer_result.as_mut() {
                result.review_idx = None;
            }
            self.review_optimizer_plan(i);
            return;
        }
        if matches!(
            s,
            "virtual print status" | "打印进度" | "虚拟打印进度" | "show print progress"
        ) {
            let detail = self.virtual_detail();
            self.push_chat(
                false,
                if detail.is_empty() {
                    self.printer_dispatch_ack.clone()
                } else {
                    detail.to_owned()
                },
            );
            return;
        }
        let action = match s {
            "pause virtual print" | "暂停虚拟打印" => Some(("pause", "暂停")),
            "resume virtual print" | "继续虚拟打印" => Some(("resume", "继续")),
            "stop virtual print" | "停止虚拟打印" => Some(("stop", "停止")),
            _ => None,
        };
        if let Some((op, label)) = action {
            let message = self
                .control_virtual(op)
                .err()
                .unwrap_or_else(|| format!("已请求{label}虚拟打印。"));
            self.push_chat(false, message);
            return;
        }
        let mut change = if matches!(s, "start virtual print" | "开始虚拟打印") {
            Some(Change::SimulatePrint(self.printer_job.job_id.clone()))
        } else if let Some(raw) = after(s, &["move gate ", "移动浇口", "挪动浇口"]) {
            let Some((n, point)) = gate_command(raw) else {
                self.push_chat(
                    false,
                    "请输入浇口编号、XYZ 与单位，例如“移动浇口 1 到 8, 18, 12 mm”。".into(),
                );
                return;
            };
            match self.prepare_gate(n, point) {
                Ok(edit) => Some(Change::Gate(edit)),
                Err(message) => {
                    self.push_chat(false, message);
                    return;
                }
            }
        } else {
            parse_change(s).or_else(|| view_command(s, self.current_section()))
        };
        if let Some((verb, id)) = s.split_once('@') {
            let id = id.trim();
            let ids = self
                .graph
                .iter()
                .flat_map(|g| g.parts.iter())
                .filter(|p| p.part_id.eq_ignore_ascii_case(id) || p.display_name.eq_ignore_ascii_case(id))
                .map(|p| p.part_id.clone())
                .collect::<Vec<_>>();
            if ids.len() != 1 {
                self.push_chat(false, "无法唯一识别部件，请使用完整的 @编号。".into());
                return;
            }
            let cut = matches!(
                verb.trim(),
                "剖切" | "剖面" | "查看剖面" | "section" | "cross section"
            );
            if (cut
                || matches!(
                    verb.trim(),
                    "高亮" | "定位" | "显示" | "highlight" | "show" | "select" | "focus" | "聚焦"
                ))
                && self.ai_follow
            {
                self.locate_part(&ids[0], cut);
                return;
            }
            if cut
                || matches!(
                    verb.trim(),
                    "" | "高亮" | "定位" | "显示" | "highlight" | "show" | "select" | "focus" | "聚焦"
                )
            {
                change = Some(Change::Locate(ids[0].clone(), cut));
            }
        }
        if let Some(c) = change {
            let detail = match self.change_description(&c) {
                Ok(d) => d,
                Err(e) => {
                    self.push_chat(false, e);
                    return;
                }
            };
            if button
                && !matches!(
                    c,
                    Change::Queue | Change::SimulatePrint(_) | Change::Approval | Change::Gate(_)
                )
                || self.ai_follow && matches!(c, Change::Camera(_) | Change::Plane(..) | Change::FillLayer(_))
            {
                self.execute_change(c);
                return;
            }
            self.push_chat(false, format!("建议 · {detail}"));
            self.prompt_proposal = Some(Proposal {
                revision: self.engineering_fingerprint(),
                selected: self.selected_part_id.clone(),
                stage: self.top_stage,
                scope: self.adapt_scope,
                process: self.adapt_process,
                change: c,
                detail,
            });
            return;
        }
        if let Some(raw) = after(s, &["动感掀开", "掀开", "展开", "peel ", "explode "]) {
            let progress = raw.ends_with("并按进展染色");
            if let Some(pct) = number(
                raw.trim_end_matches("并按进展染色").trim().trim_end_matches('%'),
                0.,
                100.,
            ) {
                if pct > 0. && self.graph.as_ref().is_none_or(|g| g.parts.len() < 2) {
                    self.push_chat(false, "展开需要两个以上的部件。可使用剖切查看该单件内部。".into());
                    return;
                }
                self.enter_import_stage();
                self.set_peel_factor(pct / 100.);
                if progress {
                    self.set_color_mode(ColorCodeMode::Progress);
                }
                self.push_chat(false, format!("已展开 {pct:.0}%。"));
                return;
            }
        }
        match s {
            "返回整机" | "返回整机视图" | "show assembly" | "import" => self.enter_import_stage(),
            "切到成本分配" | "allocate" => self.enter_allocate_stage(),
            "打开交付" | "show delivery" | "ship" => self.enter_ship_stage(),
            "演示五轴 cnc 切削" | "演示五轴切削" | "打开 cnc" | "show cnc" => {
                self.enter_adapt_process(AdaptProcess::Cnc, None)
            }
            "演练注塑倒模" | "演示倒模" | "打开注塑" | "show mold" => {
                self.inspect_mold(MoldSubMode::Demold)
            }
            "演练注塑改模仿真倒圆角" | "演练注塑改模仿真" | "演示改模" => {
                self.inspect_mold(MoldSubMode::DfmMorph)
            }
            "演练冷却翘曲" | "查看冷却" | "show cooling" => {
                self.inspect_mold(MoldSubMode::CoolingWarpage)
            }
            "查看模流" | "演练模流" => self.inspect_mold(MoldSubMode::Moldflow),
            "切到光敏 sla 拉升" | "打开 sla" | "show sla" => {
                self.enter_adapt_process(AdaptProcess::Sla, None)
            }
            "sla 切抽壳剖面" | "切抽壳剖面" => {
                self.enter_adapt_process(AdaptProcess::Sla, None);
                self.set_sla_sub_mode(SlaSubMode::HollowSection);
            }
            "打开 fdm" | "show fdm" => self.enter_adapt_process(AdaptProcess::Fdm, None),
            "打开 sls" | "切到尼龙烧结" | "show sls" => {
                self.enter_adapt_process(AdaptProcess::Sls, None)
            }
            "反算壁厚与加强筋" | "反算壁厚" | "壁厚反算" | "show wall sizing" => {
                self.enter_adapt_sub_tab(AdaptSubTab::WallSizing)
            }
            "核对候选基准" | "基准锁" | "查看基准" | "show datums" => {
                self.enter_adapt_sub_tab(AdaptSubTab::DatumLock)
            }
            "检查物理试装良率" | "物理试装" | "查看良率" | "show fit" => {
                self.enter_adapt_sub_tab(AdaptSubTab::PhysicalFit)
            }
            "查看卡扣" | "试装卡扣" => self.trigger_try_snap(),
            "打开装配图册" | "查看装配图册" | "show guide" => {
                self.enter_ship_stage();
                self.set_ship_view_mode(ShipViewMode::AssemblyGuide);
            }
            "查看三视图" | "打开2d图纸" | "show drawing" => {
                self.enter_ship_stage();
                self.set_ship_view_mode(ShipViewMode::Dual3D2D);
            }
            "整组查看" | "不可分整组" => self.set_adapt_scope(AdaptScopeMode::IndivisibleUnit),
            "单件精调" => self.set_adapt_scope(AdaptScopeMode::SinglePart),
            "进展染色" | "show progress" => self.set_color_mode(ColorCodeMode::Progress),
            "成本热力" => self.set_color_mode(ColorCodeMode::CostHeatmap),
            "工艺染色" => self.set_color_mode(ColorCodeMode::Process),
            "实体原色" => self.set_color_mode(ColorCodeMode::Material),
            "合拢" | "完整整机" | "full view" => self.set_view_mode(PeelViewMode::Full),
            "仅看内部" | "show interior" => self.set_view_mode(PeelViewMode::Interior),
            "查看最小件" | "定位垫片" => {
                if let Some(id) = self.small_part_id() {
                    self.locate_part(&id, false);
                }
                return;
            }
            "播放" | "play" => {
                if !self.is_any_sim_playing() {
                    self.toggle_sim_play();
                }
            }
            "暂停" | "pause" => {
                if self.is_any_sim_playing() {
                    self.toggle_sim_play();
                }
            }
            _ => {
                // Open-ended local chat cannot authorize a design change.
                if let Some(question) = after(s, &["ask ", "咨询 "]) {
                    self.octos_bridge
                        .ask_octos_async(self.live_context_summary(), question.to_owned());
                } else {
                    self.push_chat(false,format!("未执行变更。当前 {} 台。请明确输入“设置批量 500”、“set batch to 500”或“定位 @编号”。",self.batch_qty));
                }
                return;
            }
        }
        self.push_chat(false, format!("当前视图 · {}", self.live_context_summary()));
    }

    fn inspect_mold(&mut self, mode: MoldSubMode) {
        self.mold.sub_mode = mode;
        self.enter_adapt_process(AdaptProcess::Mold, None);
    }
}

#[cfg(test)]
mod codex_routing_tests {
    use super::*;

    #[test]
    fn routes_natural_ux_questions_to_codex_and_keeps_cad_commands_local() {
        let s = StudioState::new();
        // Deterministic local CAD commands stay instant
        assert!(s.matches_local_command("设置批量 500"));
        assert!(s.matches_local_command("演练注塑倒模"));
        assert!(s.matches_local_command("复位视角"));
        assert!(s.matches_local_command("undo"));
        assert!(s.matches_local_command("highlight @part_1"));
        // Natural UX questions / bug reports route to persistent Codex thread
        assert!(!s.matches_local_command("为什么这里 L1 选不了底座？"));
        assert!(!s.matches_local_command("左视图？"));
        assert!(!s.matches_local_command("do not switch to top view"));
        assert!(!s.matches_local_command("这个按钮点不动，帮我看下 studio/src 代码"));
        assert!(!s.matches_local_command("ask 帮我分析这个底座刚度"));
        assert!(!s.matches_local_command("codex 检查这里为什么裁切"));
    }
}
