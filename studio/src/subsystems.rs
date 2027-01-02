//! ADR-25. A path is a functional location, never a manufacturing unit ID.
//! Each instance has at most one direct owner. Ancestors are implicit.
use super::*;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};

type Tree = BTreeMap<String, String>;

#[derive(Clone, Debug, Serialize, Deserialize)]
struct Version {
    name: String,
    parent: Option<usize>,
    members: Tree,
}

#[derive(Default, Clone, Debug, Serialize, Deserialize)]
pub(crate) struct Library {
    draft: Tree,
    base: Option<usize>,
    versions: Vec<Version>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    routes: Vec<RoutePlan>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
struct RoutePlan {
    name: String,
    assignments: BTreeMap<String, ProcessKind>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum EditorTab {
    #[default]
    Overview,
    Members,
    Versions,
    Analyze,
}

#[derive(Clone, Debug, Default)]
pub(crate) struct SubsystemCostBreakdown {
    pub total: usize,
    pub manufactured: usize,
    pub purchased: usize,
    pub repair_needed: usize,
    pub unpriced: usize,
    pub manufactured_unit_cny: f64,
    pub purchased_unit_cny: f64,
    pub tooling_cny: f64,
}

impl SubsystemCostBreakdown {
    pub fn unit_subtotal_cny(&self) -> f64 {
        self.manufactured_unit_cny + self.purchased_unit_cny
    }

    pub fn compact_label(&self) -> String {
        if self.total == 0 {
            return "未选成员".into();
        }
        if self.unpriced == self.total {
            return format!("{} 件待估", self.unpriced);
        }
        let mut parts = vec![if self.unpriced > 0 {
            format!("已估 {} 件 ¥{:.2}", self.total - self.unpriced, self.unit_subtotal_cny())
        } else {
            format!("单台 ¥{:.2}", self.unit_subtotal_cny())
        }];
        if self.tooling_cny > 0.5 {
            parts.push(format!("模 ¥{:.1}万", self.tooling_cny / 10_000.0));
        }
        if self.unpriced > 0 {
            parts.push(format!("{} 件待估", self.unpriced));
        }
        parts.join(" · ")
    }

    pub fn detail_label(&self) -> String {
        if self.total == 0 {
            return "勾选成员或点击上方子系统节点，即可查看自制/外购/模具/未核价明细。".into();
        }
        let mut lines = vec![format!(
            "成员 {} 件（自制 {} · 外购 {} · 待修复 {} · 待估 {}）",
            self.total, self.manufactured, self.purchased, self.repair_needed, self.unpriced
        )];
        if self.unpriced == self.total {
            return lines.join("\n");
        }
        let mut costs = Vec::new();
        if self.manufactured > 0 {
            costs.push(format!("自制加工 ¥{:.2}", self.manufactured_unit_cny));
        }
        if self.purchased > 0 {
            costs.push(format!("外购 ¥{:.2}", self.purchased_unit_cny));
        }
        if self.tooling_cny > 0.5 {
            costs.push(format!("前期模具 ¥{:.1}万", self.tooling_cny / 10_000.0));
        }
        if !costs.is_empty() {
            lines.push(costs.join(" · "));
        }
        lines.join("\n")
    }

    pub fn to_json(&self) -> serde_json::Value {
        serde_json::json!({
            "total": self.total,
            "manufactured_count": self.manufactured,
            "purchased_count": self.purchased,
            "repair_needed_count": self.repair_needed,
            "unpriced_count": self.unpriced,
            "manufactured_unit_cny": (self.manufactured_unit_cny * 100.0).round() / 100.0,
            "purchased_unit_cny": (self.purchased_unit_cny * 100.0).round() / 100.0,
            "unit_subtotal_cny": (self.unit_subtotal_cny() * 100.0).round() / 100.0,
            "tooling_cny": (self.tooling_cny * 100.0).round() / 100.0,
        })
    }
}

#[derive(Default)]
pub(crate) struct Editor {
    pub open: bool,
    pub tab: EditorTab,
    pub selected: BTreeSet<String>,
    pub node: usize,
    pub version: usize,
    pub message: String,
    pub process: Option<ProcessKind>,
    pub show_failures: bool,
    pub browse_parts: bool,
    pub folded: BTreeSet<String>,
    pub page: usize,
    pub route: usize,
    pub proposal: Option<(String, BTreeSet<String>)>,
}

impl Editor {
    pub(crate) fn reset_selection_feedback(&mut self) {
        self.message.clear();
        self.process = None;
        self.show_failures = false;
    }
}

/// Read-only projection of the 3D selection. Never fall back to the single-part
/// inspector or to the visible page of the part browser.
#[derive(Default)]
pub(crate) struct SelectionActions {
    pub cost: SubsystemCostBreakdown,
    pub current: Option<ProcessKind>,
    pub alternatives: Vec<ProcessKind>,
    pub failures: Vec<String>,
    pub grouped: bool,
    pub can_group: bool,
    pub can_study: bool,
    pub can_issue: bool,
    pub can_repair: bool,
    pub partial_lock: bool,
}

impl StudioState {
    pub(crate) fn selection_actions(&self) -> SelectionActions {
        let ids = &self.sub_editor.selected;
        let mut out = SelectionActions::default();
        let Some(g) = &self.graph else { return out };
        if ids.is_empty() { return out }
        out.cost = self.subsystem_cost_breakdown(ids);
        if out.cost.total != ids.len() { return out }
        let idle = !self.phase7.job_active;
        let Some(part) = ids.first().and_then(|id| g.part_by_id(id)) else { return out };
        let first = part.assigned_process;
        out.current = Some(first);
        for p in g.parts.iter().filter(|p| ids.contains(&p.part_id)) {
            out.grouped |= !self.subsystems.path(&p.part_id).is_empty();
            if p.assigned_process != first { out.current = None; }
            if !p.is_purchased() && !p.metrics.printable_solid() {
                if let Some(reason) = self.repair_note(&p.part_id) {
                    out.failures.push(format!("{}\n{reason}", p.part_id));
                }
                out.can_repair |= idle && self.repair_process(p).is_some();
            } else if !p.is_purchased() && !self.phase4.specialty_assignments.contains_key(&p.part_id) {
                out.can_study |= idle;
            }
        }
        out.partial_lock = g.units.iter().any(|u| u.locked_indivisible
            && u.part_ids.iter().any(|id| ids.contains(id))
            && u.part_ids.iter().any(|id| !ids.contains(id)));
        if idle {
            out.can_group = self.check_group_selection(ids, false, false).is_ok();
            out.can_issue = self.check_subsystem_issue().is_ok();
            if !out.partial_lock && out.cost.purchased == 0 {
                out.alternatives = brief::PROCESSES.into_iter()
                    .filter(|&k| Some(k) != out.current && self.check_routes_for_selection(&self.selection_routes(k)).is_ok())
                    .collect();
            }
        }
        out
    }

    fn selection_routes(&self, k: ProcessKind) -> BTreeMap<String, ProcessKind> {
        self.sub_editor.selected.iter().map(|id| (id.clone(), k)).collect()
    }
}

fn label(s: &str) -> bool {
    !s.is_empty()
        && s.trim() == s
        && s.chars().count() <= 32
        && !s.chars().any(char::is_control)
        && !s.starts_with(['=', '+', '-', '@'])
}

fn valid_path(s: &str) -> bool {
    s.split('/').count() <= 8 && s.split('/').all(label)
}

fn belongs(path: &str, root: &str) -> bool {
    path == root
        || path
            .strip_prefix(root)
            .is_some_and(|rest| rest.starts_with('/'))
}

impl Library {
    pub(crate) fn has_groups(&self) -> bool {
        !self.draft.is_empty()
    }

    pub fn empty(&self) -> bool {
        self.routes.is_empty()
            && self.versions.is_empty()
            && self.draft.is_empty()
            && self.base.is_none()
    }

    pub fn validate(&self, graph: &AssemblyGraph) -> Result<(), String> {
        let ids: BTreeSet<_> = graph.parts.iter().map(|p| p.part_id.as_str()).collect();
        let valid = |tree: &Tree| {
            tree.iter()
                .all(|(id, path)| ids.contains(id.as_str()) && valid_path(path))
        };
        if !valid(&self.draft) || self.base.is_some_and(|i| i >= self.versions.len()) {
            return Err("子系统草稿引用了未知零件、路径或版本".into());
        }
        let mut names = BTreeSet::new();
        for plan in &self.routes {
            if !label(&plan.name)
                || !names.insert(&plan.name)
                || plan.assignments.len() != ids.len()
                || plan.assignments.keys().any(|id| !ids.contains(id.as_str()))
            {
                return Err("工艺方案名称或成员无效".into());
            }
        }
        names.clear();
        for (i, v) in self.versions.iter().enumerate() {
            if !label(&v.name)
                || !names.insert(&v.name)
                || v.parent.is_some_and(|p| p >= i)
                || !valid(&v.members)
            {
                return Err(format!("子系统版本 V{} 无效，请核对模型及成员", i + 1));
            }
        }
        Ok(())
    }

    pub fn path(&self, id: &str) -> &str {
        self.draft.get(id).map(String::as_str).unwrap_or("")
    }

    pub fn nodes(&self) -> Vec<String> {
        let mut paths = BTreeSet::new();
        for path in self.draft.values() {
            let mut s = path.as_str();
            while paths.insert(s.to_owned()) {
                let Some((parent, _)) = s.rsplit_once('/') else {
                    break;
                };
                s = parent;
            }
        }
        std::iter::once(String::new()).chain(paths).collect()
    }

    pub fn count(&self) -> usize {
        self.versions.len()
    }

    pub fn title(&self, i: usize) -> String {
        self.versions
            .get(i)
            .map(|v| format!("V{} {}", i + 1, v.name))
            .unwrap_or_else(|| "新方案".into())
    }

    pub(crate) fn dirty(&self) -> bool {
        self.base.map_or(!self.draft.is_empty(), |i| {
            self.draft != self.versions[i].members
        })
    }

    pub fn current(&self) -> String {
        let name = self
            .base
            .map(|i| self.title(i))
            .unwrap_or_else(|| "新方案".into());
        if self.dirty() {
            format!("{name} · 草稿")
        } else {
            name
        }
    }

    fn select(&self, g: &AssemblyGraph, root: &str) -> BTreeSet<String> {
        g.parts
            .iter()
            .filter(|p| belongs(self.path(&p.part_id), root))
            .map(|p| p.part_id.clone())
            .collect()
    }

    pub(crate) fn matches_selection(&self, g: &AssemblyGraph, root: &str, ids: &BTreeSet<String>) -> bool {
        !ids.is_empty() && g.parts.iter().all(|p|
            ids.contains(&p.part_id) == belongs(self.path(&p.part_id), root))
    }

    pub(crate) fn can_switch(&self, index: usize) -> bool {
        !self.dirty() && index < self.count() && self.base != Some(index)
    }

    pub(crate) fn can_move(&self, ids: &BTreeSet<String>, path: &str) -> bool {
        valid_path(path.trim()) && ids.iter().any(|id| self.path(id) != path.trim())
    }

    pub(crate) fn can_save_version(&self, name: &str) -> bool {
        label(name.trim()) && !self.versions.iter().any(|v| v.name == name.trim())
    }

    pub(crate) fn can_save_route(&self, name: &str) -> bool {
        label(name.trim()) && !self.routes.iter().any(|r| r.name == name.trim())
    }

    fn edit(&mut self, action: Action, e: &Editor, text: &str) -> Result<String, String> {
        let text = text.trim();
        match action {
            Action::Move | Action::Release => {
                if e.selected.is_empty() {
                    return Err("请先勾选零件".into());
                }
                if action == Action::Move && !valid_path(text) {
                    return Err("请输入子系统名，用 / 分层，每层 1–32 字，最多 8 层".into());
                }
                for id in &e.selected {
                    if action == Action::Release {
                        self.draft.remove(id);
                    } else {
                        self.draft.insert(id.clone(), text.to_owned());
                    }
                }
                Ok(format!(
                    "已更新 {} 件归属，空节点自动移除",
                    e.selected.len()
                ))
            }
            Action::Save => {
                if !self.can_save_version(text) {
                    return Err("请输入不重复的版本名称，最多 32 字".into());
                }
                self.versions.push(Version {
                    name: text.into(),
                    parent: self.base,
                    members: self.draft.clone(),
                });
                self.base = Some(self.versions.len() - 1);
                Ok("已创建版本，保存工程后写入磁盘".into())
            }
            Action::Switch | Action::New => {
                if self.dirty() {
                    return Err("草稿有修改，请先存为版本或撤销修改".into());
                }
                self.base = (action == Action::Switch).then_some(e.version);
                self.draft = match self.base {
                    Some(i) => self
                        .versions
                        .get(i)
                        .ok_or("暂无可切换版本")?
                        .members
                        .clone(),
                    None => Tree::new(),
                };
                Ok("已切换划分，工艺和几何保持原样".into())
            }
            _ => Err("未知子系统操作".into()),
        }
    }
}

#[derive(Clone, Copy, PartialEq)]
pub(crate) enum Action {
    Move,
    Release,
    Save,
    Switch,
    New,
    Select,
    Compare,
    Clear,
    Repair,
    Assign,
    Filter,
    SaveRoute,
    ApplyRoute,
    DiffRoute,
    Suggest,
    Accept,
    Study,
    Export,
    Factory,
}

impl StudioState {
    pub(crate) fn clamp_subsystem_editor(&mut self) {
        let node_count = self.subsystems.nodes().len().max(1);
        self.sub_editor.node = self.sub_editor.node.min(node_count - 1);
        let ver_count = self.subsystems.count().max(1);
        self.sub_editor.version = self.sub_editor.version.min(ver_count - 1);
        let route_count = self.subsystems.route_count().max(1);
        self.sub_editor.route = self.sub_editor.route.min(route_count - 1);
    }

    pub(crate) fn subsystem_cost_breakdown(
        &self,
        ids: &BTreeSet<String>,
    ) -> SubsystemCostBreakdown {
        let mut out = SubsystemCostBreakdown::default();
        let Some(g) = self.graph.as_ref() else {
            return out;
        };
        let mut counted_tool_units: BTreeSet<&str> = BTreeSet::new();
        for p in &g.parts {
            if !ids.contains(&p.part_id) {
                continue;
            }
            out.total += 1;
            if p.is_purchased() {
                out.purchased += 1;
                if let Some(price) = p.current_price {
                    out.purchased_unit_cny += price[0];
                } else {
                    out.unpriced += 1;
                }
            } else {
                out.manufactured += 1;
                if !p.metrics.printable_solid() {
                    out.repair_needed += 1;
                }
                if let Some(price) = p.current_price {
                    out.manufactured_unit_cny += price[0];
                    if price[1] > 0.0 && counted_tool_units.insert(p.unit_id.as_str()) {
                        out.tooling_cny += price[1];
                    }
                } else {
                    out.unpriced += 1;
                }
            }
        }
        out
    }

    pub(crate) fn subsystems_inspect_json(&self) -> serde_json::Value {
        use serde_json::json;
        let nodes: Vec<serde_json::Value> = match self.graph.as_ref() {
            Some(g) => self
                .subsystems
                .nodes()
                .into_iter()
                .map(|path| {
                    let ids = self.subsystems.select(g, &path);
                    let cost = self.subsystem_cost_breakdown(&ids);
                    json!({
                        "path": if path.is_empty() { "未分组" } else { path.as_str() },
                        "raw_path": path,
                        "member_count": ids.len(),
                        "members": ids.into_iter().collect::<Vec<_>>(),
                        "cost": cost.to_json(),
                    })
                })
                .collect(),
            None => Vec::new(),
        };
        let versions: Vec<serde_json::Value> = self
            .subsystems
            .versions
            .iter()
            .enumerate()
            .map(|(i, v)| {
                json!({
                    "index": i,
                    "title": format!("V{} {}", i + 1, v.name),
                    "name": v.name,
                    "parent": v.parent,
                    "assigned_count": v.members.len(),
                })
            })
            .collect();
        let routes: Vec<serde_json::Value> = self
            .subsystems
            .routes
            .iter()
            .enumerate()
            .map(|(i, r)| {
                json!({
                    "index": i,
                    "title": format!("工艺 M{} · {}", i + 1, r.name),
                    "name": r.name,
                    "part_count": r.assignments.len(),
                })
            })
            .collect();
        let proposal = self.sub_editor.proposal.as_ref().map(|(path, ids)| {
            json!({
                "path": path,
                "members": ids.iter().cloned().collect::<Vec<_>>(),
            })
        });
        json!({
            "editor_open": self.sub_editor.open,
            "current": self.subsystems.current(),
            "dirty": self.subsystems.dirty(),
            "selected": self.sub_editor.selected.iter().cloned().collect::<Vec<_>>(),
            "selected_cost": self.subsystem_cost_breakdown(&self.sub_editor.selected).to_json(),
            "nodes": nodes,
            "versions": versions,
            "routes": routes,
            "pending_proposal": proposal,
        })
    }

    pub(crate) fn subsystem_selecting(&self) -> bool {
        self.sub_editor.open
            && self.top_stage == TopStage::Import
            && self.brief.view.panel == brief::Panel::Assets
            && !self.phase8.ruler_pick_mode
            && self.graph.as_ref().is_some_and(|g| g.color_mode != ColorCodeMode::StressHeatmap)
    }

    pub(crate) fn toggle_sub_part(&mut self, id: String) {
        let e = &mut self.sub_editor;
        if !e.selected.remove(&id) {
            e.selected.insert(id);
        }
        e.reset_selection_feedback();
    }

    pub(crate) fn subsystem_action(
        &mut self,
        action: Action,
        text: &str,
    ) -> Result<String, String> {
        let g = self.graph.as_ref().ok_or("请先载入装配")?;
        let e = &self.sub_editor;
        match action {
            Action::Clear => {
                self.sub_editor.selected.clear();
                self.sub_editor.reset_selection_feedback();
                return Ok(String::new());
            }
            Action::Select => {
                let nodes = self.subsystems.nodes();
                let idx = e.node.min(nodes.len().saturating_sub(1));
                self.sub_editor.node = idx;
                let path = &nodes[idx];
                self.sub_editor.selected = self.subsystems.select(g, path);
                self.sub_editor.reset_selection_feedback();
                self.zoom_to(0, "");
                return Ok("已选中该节点及全部下级成员".into());
            }
            Action::Filter => {
                self.sub_editor.reset_selection_feedback();
                self.sub_editor.selected = self
                    .filtered_import_parts()
                    .iter()
                    .map(|p| p.part_id.clone())
                    .collect();
                return Ok("已选择所有符合筛选的零件（含其他页）".into());
            }
            Action::Compare => {
                let v = self
                    .subsystems
                    .versions
                    .get(e.version)
                    .ok_or("请先保存版本")?;
                let changed: BTreeSet<_> = g
                    .parts
                    .iter()
                    .filter(|p| self.subsystems.draft.get(&p.part_id) != v.members.get(&p.part_id))
                    .map(|p| p.part_id.clone())
                    .collect();
                let n = changed.len();
                self.sub_editor.selected = changed;
                self.sub_editor.reset_selection_feedback();
                return Ok(format!(
                    "与 V{} 相比，{} 件归属不同，已选中差异件",
                    self.sub_editor.version + 1,
                    n
                ));
            }
            Action::Repair => {
                let ids = e.selected.clone();
                if ids.is_empty() {
                    return Err("请先选中成员".into());
                }
                self.start_precision_selection(None, Some(&ids))?;
                self.sub_editor.show_failures = false;
                return Ok(String::new());
            }
            Action::SaveRoute => {
                let mut next = self.subsystems.clone();
                next.routes.push(RoutePlan {
                    name: text.trim().into(),
                    assignments: g
                        .parts
                        .iter()
                        .map(|p| (p.part_id.clone(), p.assigned_process))
                        .collect(),
                });
                next.validate(g)?;
                self.push_undo_snapshot();
                self.sub_editor.route = next.routes.len() - 1;
                self.subsystems = next;
                self.recompute_dirty_and_stale();
                return Ok("已保存整机基础工艺分配，材料与专项参数不随方案切换".into());
            }
            Action::DiffRoute | Action::ApplyRoute => {
                let changes = self.route_changes().ok_or("请先保存工艺方案")?;
                if action == Action::DiffRoute {
                    self.sub_editor.selected = changes.into_keys().collect();
                    self.sub_editor.reset_selection_feedback();
                    return Ok(format!(
                        "基础工艺差异 {} 件",
                        self.sub_editor.selected.len()
                    ));
                }
                if changes.is_empty() {
                    return Ok("当前工艺已一致".into());
                }
                return self.apply_routes(changes);
            }
            Action::Assign => {
                let changes = self.selection_routes(e.process.ok_or("请先选择目标工艺")?);
                let message = self.apply_routes(changes)?;
                self.sub_editor.reset_selection_feedback();
                return Ok(message);
            }
            Action::Suggest => {
                let anchor = match e.selected.len() {
                    0 => &self.selected_part_id,
                    1 => e.selected.first().unwrap(),
                    _ => return Err("请只勾选一个参考件，再按名称前缀建议".into()),
                };
                let p = g.part_by_id(anchor).ok_or("请先指定当前零件")?;
                let tokens: Vec<_> = p.part_id.split(['_', '-']).collect();
                let prefix = tokens[..tokens.len().clamp(1, 2)].join("_");
                let ids = g
                    .parts
                    .iter()
                    .filter(|q| {
                        q.part_id
                            .split(['_', '-'])
                            .take(2)
                            .collect::<Vec<_>>()
                            .join("_")
                            == prefix
                    })
                    .map(|q| q.part_id.clone())
                    .collect();
                return self.propose_members(prefix, ids);
            }
            Action::Accept => {
                let (path, ids) = self.sub_editor.proposal.take().ok_or("暂无建议")?;
                self.sub_editor.selected = ids;
                self.sub_editor.reset_selection_feedback();
                return Ok(format!("已选取建议成员，请确认后移入 {path}"));
            }
            Action::Factory => return self.issue_subsystem(),
            Action::Study | Action::Export => {
                return self.subsystem_report(action == Action::Study)
            }
            _ => {}
        }
        let mut next = self.subsystems.clone();
        let msg = next.edit(action, e, text)?;
        next.validate(g)?;
        self.push_undo_snapshot();
        self.subsystems = next;
        if matches!(action, Action::Switch | Action::New) {
            self.sub_editor.selected.clear();
            self.sub_editor.reset_selection_feedback();
            self.sub_editor.folded.clear();
            self.sub_editor.page = 0;
            self.sub_editor.proposal = None;
        }
        if let Some(i) = self.subsystems.base {
            self.sub_editor.version = i;
        }
        if action != Action::Save {
            self.sub_editor.node = if action == Action::Move {
                self.subsystems
                    .nodes()
                    .iter()
                    .position(|s| s == text.trim())
                    .unwrap_or(0)
            } else {
                0
            };
        }
        self.clamp_subsystem_editor();
        self.recompute_dirty_and_stale();
        Ok(msg)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use Action::*;

    fn assembly() -> StudioState {
        let mut state = StudioState::new();
        state.graph = Some(AssemblyGraph {
            parts: ["a", "b", "c"]
                .into_iter()
                .map(|id| {
                    let mut p = PartNode {
                        part_id: id.into(),
                        unit_id: if id == "c" { "buy" } else { "joint" }.into(),
                        assigned_process: ProcessKind::Fdm,
                        ..Default::default()
                    };
                    if id == "c" {
                        p.assigned_process = ProcessKind::StandardHardware;
                        p.metrics.is_tiny_hardware = true;
                    }
                    p
                })
                .collect(),
            units: vec![
                ManufacturingUnit {
                    unit_id: "joint".into(),
                    display_name: "关节".into(),
                    process: ProcessKind::Fdm,
                    part_ids: vec!["a".into(), "b".into()],
                    ..Default::default()
                },
                ManufacturingUnit {
                    unit_id: "buy".into(),
                    display_name: "外购".into(),
                    process: ProcessKind::StandardHardware,
                    part_ids: vec!["c".into()],
                    ..Default::default()
                },
            ],
            ..Default::default()
        });
        state
    }

    #[test]
    fn subsystem_group_pick_replaces_selection_without_using_active_part_or_filter() {
        let mut s = assembly();
        s.top_stage = TopStage::Import;
        s.set_panel(brief::Panel::Assets);
        s.sub_editor.open = true;
        s.selected_part_id = "c".into();
        s.set_part_filter_query("c");
        assert!(s.group_seed().is_empty());
        s.toggle_sub_part("a".into());
        assert_eq!(s.group_seed(), BTreeSet::from(["a".into()]));
        assert!(s.import_lock_target().is_none());
        assert!(!s.selection_actions().can_group);
        s.toggle_sub_part("b".into());
        let seed = s.group_seed();
        assert_eq!(seed, BTreeSet::from(["a".into(), "b".into()]));
        assert!(s.selection_actions().can_group);
        s.regroup(&seed, "右臂", true, false).unwrap();
        let uid = s.selection_unit().unwrap().unit_id.clone();
        assert_eq!(s.import_lock_target().unwrap().unit_id, uid);
        let graph = s.graph.clone();
        s.select_manufacturing_unit("buy");
        assert_eq!(s.sub_editor.selected, BTreeSet::from(["c".into()]));
        s.sub_editor.process = Some(ProcessKind::Cnc);
        s.select_manufacturing_unit(&uid);
        assert_eq!(s.sub_editor.selected, seed);
        assert_eq!(s.sub_editor.process, None);
        assert_eq!(s.graph, graph);
        assert!(s.subsystems.empty());
        s.toggle_sub_part("b".into());
        let partial = s.selection_actions();
        assert!(partial.partial_lock && partial.alternatives.is_empty());
        assert!(!partial.can_group && !partial.can_issue && s.import_lock_target().is_none());
        s.sub_editor.open = false;
        assert_eq!(s.group_seed(), BTreeSet::from([s.selected_part_id.clone()]));
    }

    #[test]
    fn subsystem_repair_feedback_matches_the_selection_and_current_process() {
        let mut s = assembly();
        let pid = "a".to_owned();
        s.repair_feedback.insert(
            (pid.clone(), String::new(), solid_geometry::repair::RepairProcess::Fdm),
            "曲面偏差超限".into(),
        );
        s.toggle_sub_part("b".into());
        assert!(s.selection_actions().failures.is_empty());
        s.toggle_sub_part(pid);
        assert_eq!(s.selection_actions().failures, ["a\n曲面偏差超限"]);
        s.graph.as_mut().unwrap().parts[0].assigned_process = ProcessKind::Cnc;
        let mixed = s.selection_actions();
        assert!(mixed.failures.is_empty() && mixed.current.is_none() && mixed.can_group);
        assert!(s.check_group_selection(&s.sub_editor.selected, true, false).is_err());
        s.phase7.job_active = true;
        assert!(s.check_group_selection(&s.sub_editor.selected, false, false).is_err());
    }

    #[test]
    fn subsystem_actions_follow_selection_repair_routes_and_busy_state() {
        let mut s = assembly();
        let empty = s.selection_actions();
        assert!(!empty.can_repair && !empty.can_study && !empty.can_issue);
        s.brief.intent.pool = vec![ProcessKind::Fdm, ProcessKind::Cnc];
        for part in &mut s.graph.as_mut().unwrap().parts {
            part.metrics.bbox_size_mm = [25.; 3];
        }
        s.toggle_sub_part("a".into());
        let one = s.selection_actions();
        assert_eq!(one.alternatives, vec![ProcessKind::Cnc]);
        assert!(!one.cost.detail_label().contains("¥"));
        assert!(one.can_repair && !one.can_issue && !one.can_study);
        s.advisor_goal.locked_part_ids.push("a".into());
        assert!(s.selection_actions().alternatives.is_empty());
        s.toggle_sub_part("c".into());
        let mixed = s.selection_actions();
        assert!(!mixed.can_group && mixed.alternatives.is_empty());
        s.toggle_sub_part("c".into());
        s.toggle_sub_part("b".into());
        let part = &mut s.graph.as_mut().unwrap().parts[0];
        part.metrics.is_watertight = true;
        part.metrics.volume_cm3 = 10.;
        part.current_price = Some([10., 0.]);
        let partial = s.selection_actions();
        assert!(partial.can_study && partial.can_repair && !partial.can_issue);
        assert_eq!(partial.cost.compact_label(), "已估 1 件 ¥10.00 · 1 件待估");
        s.phase7.job_active = true;
        let busy = s.selection_actions();
        assert!(!busy.can_group && !busy.can_repair && !busy.can_study && !busy.can_issue);
        s.phase7.job_active = false;
        s.toggle_sub_part("b".into());
        let ready = s.selection_actions();
        assert!(!ready.can_repair && ready.can_study && ready.can_issue);
    }

    #[test]
    fn subsystem_branch_and_compare_preserve_manufacturing() {
        let mut s = assembly();
        s.toggle_sub_part("a".into());
        s.toggle_sub_part("c".into());
        s.subsystem_action(Move, "左臂/腕部").unwrap();
        assert!(s.subsystem_action(New, "").is_err());
        s.sub_editor.process = Some(ProcessKind::Fdm);
        assert!(s.subsystem_action(Assign, "").is_err());
        s.subsystem_action(Save, "原版").unwrap();
        assert!(s.subsystem_action(Save, "原版").is_err());
        s.toggle_sub_part("c".into());
        s.subsystem_action(Move, "左臂/肩部").unwrap();
        assert!(s.subsystem_action(Switch, "").is_err());
        s.subsystem_action(Save, "调整").unwrap();
        s.sub_editor.version = 0;
        s.subsystem_action(Compare, "").unwrap();
        assert_eq!(s.sub_editor.selected, BTreeSet::from(["a".into()]));
        s.graph.as_mut().unwrap().parts[0].assigned_process = ProcessKind::Cnc;
        let original = s.graph.clone();
        s.subsystem_action(Switch, "").unwrap();
        assert_eq!(s.subsystems.path("a"), "左臂/腕部");
        s.sub_editor.node = 1;
        s.subsystem_action(Select, "").unwrap();
        assert_eq!(s.sub_editor.selected.len(), 2);
        s.subsystem_action(Release, "").unwrap();
        s.subsystem_action(Save, "分支").unwrap();
        assert_eq!(s.subsystems.versions[2].parent, Some(0));
        assert_eq!(s.graph, original);
    }

    #[test]
    fn subsystem_issue_rejects_empty_unknown_invalid_and_partial_locked_selection() {
        let mut s = assembly();
        assert!(s.subsystem_action(Factory, "").unwrap_err().contains("选择"));
        s.sub_editor.selected.insert("missing".into());
        assert!(s.subsystem_action(Factory, "").unwrap_err().contains("变化"));
        s.sub_editor.selected = BTreeSet::from(["a".into()]);
        assert!(s.subsystem_action(Factory, "").unwrap_err().contains("待修复"));
        s.graph.as_mut().unwrap().units[0].locked_indivisible = true;
        assert!(s.subsystem_action(Factory, "").unwrap_err().contains("锁定"));
        assert!(!s.exporting_in_progress && s.last_delivery.is_none());
    }

    #[test]
    fn subsystem_cost_breakdown_and_inspect_json() {
        let mut s = assembly();
        {
            let g = s.graph.as_mut().unwrap();
            g.parts[0].current_price = Some([120.0, 50_000.0]);
            g.parts[1].current_price = Some([80.0, 50_000.0]); // same unit_id="joint", tooling deduped once
            g.parts[2].current_price = Some([35.0, 0.0]); // purchased hardware
            g.parts[0].metrics.volume_cm3 = 10.0;
            g.parts[0].metrics.boundary_edges = Some(0);
        }
        s.toggle_sub_part("a".into());
        s.toggle_sub_part("b".into());
        s.toggle_sub_part("c".into());
        s.subsystem_action(Move, "左臂/腕部").unwrap();
        s.subsystem_action(Save, "基础").unwrap();

        let cost = s.subsystem_cost_breakdown(&s.sub_editor.selected);
        assert_eq!(cost.total, 3);
        assert_eq!(cost.manufactured, 2);
        assert_eq!(cost.purchased, 1);
        assert_eq!(cost.unpriced, 0);
        assert!((cost.manufactured_unit_cny - 200.0).abs() < 1e-6);
        assert!((cost.purchased_unit_cny - 35.0).abs() < 1e-6);
        assert!((cost.tooling_cny - 50_000.0).abs() < 1e-6);

        let insp = s.subsystems_inspect_json();
        assert_eq!(insp["current"], "V1 基础");
        assert_eq!(insp["versions"].as_array().unwrap().len(), 1);
        assert!(insp["nodes"]
            .as_array()
            .unwrap()
            .iter()
            .any(|n| n["raw_path"] == "左臂/腕部" && n["member_count"] == 3));
    }

    #[test]
    fn subsystem_locked_assignment_is_atomic() {
        let mut s = assembly();
        let g = s.graph.as_mut().unwrap();
        g.units[0].locked_indivisible = true;
        let before = s.graph.clone();
        s.toggle_sub_part("a".into());
        s.sub_editor.process = Some(ProcessKind::Cnc);
        assert!(s
            .subsystem_action(Assign, "")
            .unwrap_err()
            .contains("完整单元"));
        assert_eq!(s.graph, before);
        s.subsystem_action(Move, "右腕").unwrap();
        assert_eq!(s.graph, before);
    }

    #[test]
    #[ignore = "requires isolated RP1 URDF"]
    fn subsystem_rp1() {
        assert!(std::env::var_os("SOLID_ISOLATED_WORKSPACE").is_some());
        let source = std::env::var_os("SOLID_REPAIR_URDF").unwrap();
        let mut s = StudioState::new();
        let g = crate::cad_loader::load_assembly_local(std::path::Path::new(&source), 200).unwrap();
        assert_eq!(g.parts.len(), 33);
        s.graph = Some(g.clone());
        for p in &g.parts {
            if ["left_shoulder", "left_elbow", "left_wrist"]
                .iter()
                .any(|prefix| p.part_id.starts_with(prefix))
            {
                s.toggle_sub_part(p.part_id.clone());
            }
        }
        assert_eq!(s.sub_editor.selected.len(), 7);
        s.subsystem_action(Move, "左臂").unwrap();
        s.subsystem_action(Save, "功能").unwrap();
        s.sub_editor
            .selected
            .retain(|id| id.starts_with("left_wrist"));
        s.subsystem_action(Move, "左臂/腕部").unwrap();
        s.subsystem_action(Save, "细分").unwrap();
        s.sub_editor.version = 0;
        s.subsystem_action(Compare, "").unwrap();
        assert_eq!(s.sub_editor.selected.len(), 3);
        s.subsystem_action(Switch, "").unwrap();
        assert_eq!(s.subsystems.select(&g, "左臂").len(), 7);
        assert_eq!(s.graph.as_ref(), Some(&g));
    }

    #[test]
    fn subsystem_workspace_roundtrip() {
        let mut s = assembly();
        let old = serde_json::to_value(s.snapshot().unwrap()).unwrap();
        assert!(old.get("subsystems").is_none());
        s.toggle_sub_part("a".into());
        s.subsystem_action(Move, "手臂").unwrap();
        s.subsystem_action(Save, "方案").unwrap();
        let data = serde_json::to_vec(&s.snapshot().unwrap()).unwrap();
        let mut loaded = assembly();
        loaded
            .apply_undo_snapshot(serde_json::from_slice(&data).unwrap())
            .unwrap();
        assert_eq!(loaded.subsystems.current(), "V1 方案");
        assert_eq!(loaded.subsystems.path("a"), "手臂");
        assert!(loaded.sub_editor.selected.is_empty());
        loaded
            .apply_undo_snapshot(serde_json::from_value(old).unwrap())
            .unwrap();
        assert!(loaded.subsystems.empty());
    }

    #[test]
    fn subsystem_suggestion_uses_viewport_pick() {
        let mut state = assembly();
        state.selected_part_id = "b".into();
        state.toggle_sub_part("a".into());
        state.subsystem_action(Suggest, "").unwrap();
        assert_eq!(state.sub_editor.proposal.as_ref().unwrap().0, "a");
        assert!(state.subsystems.empty());
    }

    #[test]
    fn subsystem_proposal_tree_and_route_roundtrip() {
        let mut s = assembly();
        s.graph.as_mut().unwrap().parts[0].metrics.bbox_size_mm = [20.; 3];
        s.brief.intent.pool = vec![ProcessKind::Fdm, ProcessKind::Cnc];
        s.propose_members("arm/wrist".into(), BTreeSet::from(["a".into()]))
            .unwrap();
        assert!(s.subsystems.empty() && s.sub_editor.selected.is_empty());
        s.subsystem_action(Accept, "").unwrap();
        assert!(s.subsystems.empty());
        s.subsystem_action(Move, "arm/wrist").unwrap();
        s.subsystem_action(Save, "A").unwrap();
        s.sub_editor.folded.insert("arm".into());
        assert_eq!(
            s.subsystems
                .rows(s.graph.as_ref().unwrap(), &s.sub_editor)
                .len(),
            2
        );
        s.subsystem_action(SaveRoute, "原型").unwrap();
        s.sub_editor.process = Some(ProcessKind::Cnc);
        s.subsystem_action(Assign, "").unwrap();
        assert_eq!(
            s.graph.as_ref().unwrap().parts[0].assigned_process,
            ProcessKind::Cnc
        );
        assert!(!s.graph.as_ref().unwrap().parts[0].metrics.printable_solid());
        s.subsystem_action(SaveRoute, "量产").unwrap();
        let data = serde_json::to_vec(&s.snapshot().unwrap()).unwrap();
        s.apply_undo_snapshot(serde_json::from_slice(&data).unwrap())
            .unwrap();
        s.subsystem_action(DiffRoute, "").unwrap();
        assert_eq!(s.sub_editor.selected, BTreeSet::from(["a".into()]));
        s.subsystem_action(ApplyRoute, "").unwrap();
        assert_eq!(
            s.graph.as_ref().unwrap().parts[0].assigned_process,
            ProcessKind::Fdm
        );
        assert_eq!(s.subsystems.path("a"), "arm/wrist");
    }

    #[test]
    fn subsystem_analysis_review_zip() {
        let mut s = assembly();
        let tris = solid_ingest::assembly::make_box_triangles([20.; 3])
            .into_iter()
            .map(|t| t.map(|v| v.map(|x| x as f32)))
            .collect::<Vec<_>>();
        let file =
            std::env::temp_dir().join(format!("subsystem-study-{}.meshbin", std::process::id()));
        crate::cad_loader::triangles_to_trimesh(&tris)
            .write_meshbin(&file)
            .unwrap();
        let p = &mut s.graph.as_mut().unwrap().parts[0];
        p.metrics = crate::cad_loader::compute_part_metrics(&tris, "a", None);
        p.meshbin_path = file.display().to_string();
        s.toggle_sub_part("a".into());
        s.toggle_sub_part("b".into());
        s.subsystem_action(Study, "").unwrap();
        let result = s
            .phase7
            .job_rx
            .take()
            .unwrap()
            .recv_timeout(std::time::Duration::from_secs(35))
            .unwrap();
        let phase7::AsyncJobOutcome::Subsystem(_, _, msg) = result else {
            panic!()
        };
        let msg = msg.unwrap();
        let dest = msg.rsplit_once(" · ").unwrap().1;
        let mut zip = zip::ZipArchive::new(std::fs::File::open(dest).unwrap()).unwrap();
        let doc: serde_json::Value =
            serde_json::from_reader(zip.by_name("BOM.json").unwrap()).unwrap();
        assert_eq!(doc["members"].as_array().unwrap().len(), 2);
        assert_eq!(doc["members"][0]["trials"][0]["verified"], true, "{msg}");
        assert_eq!(zip.len(), 2);
        std::fs::remove_file(file).unwrap();
        std::fs::remove_file(dest).unwrap();
    }

    #[test]
    fn subsystem_validation_and_undo() {
        let mut s = assembly();
        s.toggle_sub_part("a".into());
        for path in ["", "x//y", "x/", "/y", "x/ y"] {
            assert!(s.subsystem_action(Move, path).is_err());
        }
        s.subsystem_action(Move, "腕").unwrap();
        assert!(s.undo_engineering_change());
        assert!(s.subsystems.empty());
        assert!(s.redo_engineering_change());
        assert_eq!(s.subsystems.path("a"), "腕");
        s.subsystem_action(Save, "一").unwrap();
        let g = s.graph.as_ref().unwrap();
        s.subsystems.versions[0].parent = Some(0);
        assert!(s.subsystems.validate(g).is_err());
        s.subsystems.versions[0].parent = None;
        s.subsystems.versions[0]
            .members
            .insert("missing".into(), "腕".into());
        assert!(s.subsystems.validate(g).is_err());
    }
}

impl Library {
    pub fn route_title(&self, i: usize) -> String {
        self.routes
            .get(i)
            .map(|p| format!("工艺 M{} · {}", i + 1, p.name))
            .unwrap_or_else(|| "暂无基础工艺版本".into())
    }
    pub fn route_count(&self) -> usize {
        self.routes.len()
    }
    pub fn rows(&self, g: &AssemblyGraph, e: &Editor) -> Vec<(usize, String)> {
        self.nodes()
            .iter()
            .enumerate()
            .filter_map(|(i, path)| {
                if path
                    .match_indices('/')
                    .any(|(j, _)| e.folded.contains(&path[..j]))
                {
                    return None;
                }
                let ids = self.select(g, path);
                if ids.is_empty() { return None; }
                let count = ids.intersection(&e.selected).count();
                let branch = self.draft.values().any(|s| s != path && belongs(s, path));
                let icon = if !branch {
                    "·"
                } else if e.folded.contains(path) {
                    "▶"
                } else {
                    "▼"
                };
                let name = if path.is_empty() {
                    "未归入子系统"
                } else {
                    path.rsplit('/').next()?
                };
                Some((
                    i,
                    format!(
                        "{}{} {}  {count}/{}",
                        "　".repeat(path.matches('/').count()),
                        icon,
                        name,
                        ids.len()
                    ),
                ))
            })
            .collect()
    }
}
impl StudioState {
    pub(crate) fn propose_members(
        &mut self,
        path: String,
        ids: BTreeSet<String>,
    ) -> Result<String, String> {
        let g = self.graph.as_ref().ok_or("未载入模型")?;
        if !valid_path(&path) || ids.is_empty() || ids.iter().any(|id| g.part_by_id(id).is_none()) {
            return Err("建议路径或零件 ID 无效".into());
        }
        let n = ids.len();
        self.sub_editor.proposal = Some((path.clone(), ids));
        self.sub_editor.open = true;
        self.brief.view.panel = brief::Panel::Assets;
        if self.top_stage != TopStage::Import {
            self.enter_import_stage()
        }
        let msg = format!("建议 {path} · {n} 件，采纳仅更新选区");
        self.sub_editor.message = msg.clone();
        Ok(msg)
    }

    fn route_changes(&self) -> Option<BTreeMap<String, ProcessKind>> {
        let g = self.graph.as_ref()?;
        let plan = self.subsystems.routes.get(self.sub_editor.route)?;
        Some(plan.assignments.iter()
            .filter(|(id, k)| g.part_by_id(id).is_none_or(|p| p.assigned_process != **k))
            .map(|(id, k)| (id.clone(), *k))
            .collect())
    }

    pub(crate) fn can_apply_route(&self) -> bool {
        self.route_changes().is_some_and(|changes| self.check_routes_for_selection(&changes).is_ok())
    }

    fn check_routes_for_selection(&self, changes: &BTreeMap<String, ProcessKind>) -> Result<usize, String> {
        if changes.is_empty() {
            return Err("请先选中成员".into());
        }
        let g = self.graph.as_ref().ok_or("未载入装配")?;
        let rules = self.assignment_rules();
        let mut pending = 0;
        for (id, &k) in changes {
            let p = g.part_by_id(id).ok_or("成员已变化")?;
            if p.is_purchased()
                || k == ProcessKind::StandardHardware
                || self.phase4.specialty_assignments.contains_key(id)
            {
                return Err(format!("{id} 为外购或专项工艺，请单独处理"));
            }
            let u = g
                .units
                .iter()
                .find(|u| u.unit_id == p.unit_id)
                .ok_or("缺少制造单元")?;
            pending += usize::from(!p.metrics.printable_solid());
            if u.locked_indivisible {
                if u.part_ids.first().and_then(|m| changes.get(m)) != Some(&k) {
                    return Err("请选中完整单元并指定统一工艺".into());
                }
                if u.part_ids.first() == Some(id) {
                    if u.part_ids.iter().any(|m| changes.get(m) != Some(&k)) {
                        return Err("请选中完整单元并指定统一工艺".into());
                    }
                    let members = u
                        .part_ids
                        .iter()
                        .map(|m| g.part_by_id(m).ok_or("制造单元缺少成员"))
                        .collect::<Result<Vec<_>, _>>()?;
                    rules.check_routes(&members, k, true)?;
                }
            } else {
                rules.check_routes(&[p], k, true)?;
            }
        }
        Ok(pending)
    }

    fn apply_routes(&mut self, changes: BTreeMap<String, ProcessKind>) -> Result<String, String> {
        let pending = self.check_routes_for_selection(&changes)?;
        self.push_undo_snapshot();
        let g = self.graph.as_mut().unwrap();
        for p in &mut g.parts {
            if let Some(&k) = changes.get(&p.part_id) {
                if p.assigned_process != k {
                    p.assigned_process = k;
                    p.decision_state = DecisionState::Exploring;
                    p.refresh_colors();
                }
            }
        }
        g.recompute_rollup();
        self.refresh_tco();
        self.recompute_dirty_and_stale();
        Ok(format!(
            "已试选 {} 件 · {pending} 件须修复后复核，未定型",
            changes.len()
        ))
    }
}

impl StudioState {
    fn subsystem_report(&mut self, study: bool) -> Result<String, String> {
        use serde_json::json;
        use std::io::{Cursor, Write};
        use std::sync::atomic::Ordering;
        let g = self.graph.as_ref().ok_or("未载入模型")?;
        let selected = &self.sub_editor.selected;
        if selected.is_empty() {
            return Err("请先选择成员".into());
        }
        let rules = self.assignment_rules();
        let batch = self.batch_qty;
        let mut jobs = Vec::new();
        for id in selected {
            let p = g.part_by_id(id).ok_or("成员已变化")?;
            let locked = g
                .units
                .iter()
                .any(|u| u.unit_id == p.unit_id && u.locked_indivisible);
            let special = self
                .phase4
                .specialty_assignments
                .get(id)
                .map(|s| s.process.clone());
            let mut choices = vec![];
            if study && !p.is_purchased() && p.metrics.printable_solid() && special.is_none() {
                choices.push(p.assigned_process);
                for &k in rules.pool {
                    if !locked && !choices.contains(&k) && rules.check(&[p], k).is_ok() {
                        choices.push(k)
                    }
                }
            }
            jobs.push((
                p.clone(),
                self.subsystems.path(id).to_owned(),
                special,
                self.mechanical_spec(id),
                choices,
            ));
        }
        let rev = self.engineering_fingerprint();
        let cost_breakdown = self.subsystem_cost_breakdown(selected).to_json();
        let force = self.fea_load_kg as f64 * 9.81;
        let target = self.advisor_goal.target_safety as f64;
        let version = self.subsystems.current();
        let total = jobs.len();
        let title = if study {
            "选区逐件静载与比价"
        } else {
            "选区 BOM 与模型"
        };
        let out = crate::paths::v2_cache_dir().join("subsystems");
        self.spawn_repair_job(title, total, move |epoch, cancel, done| {
            let run = || -> Result<String, String> {
                let mut rows = Vec::new();
                let mut zip = zip::ZipWriter::new(Cursor::new(Vec::new()));
                let mut write = |name: &str, data: &[u8]| -> Result<(), String> {
                    zip.start_file(name, zip::write::SimpleFileOptions::default())
                        .map_err(|e| e.to_string())?;
                    zip.write_all(data).map_err(|e| e.to_string())
                };
                let mut solved = 0usize;
                let mut models = 0usize;
                let mut subtotal = 0.0_f64;
                let mut missing = Vec::new();
                for (index, (p, path, special, spec, choices)) in jobs.iter().enumerate() {
                    if cancel.load(Ordering::Relaxed) {
                        return Err("已取消".into());
                    }
                    let id = &p.part_id;
                    let mut row = json!({
                        "id": id,
                        "name": p.display_name,
                        "path": path,
                        "base_process": p.assigned_process.wire_key(),
                        "specialty": special,
                        "unit_qty": 1,
                        "unit_cny": p.current_price.map(|c| c[0]),
                        "tooling_cny": p.current_price.map(|c| c[1]),
                    });
                    if let Some(price) = p.current_price {
                        subtotal += price[0];
                    } else {
                        missing.push(id);
                    }
                    if p.is_purchased() {
                        row["status"] = json!("外购");
                    } else if !p.metrics.printable_solid() {
                        row["status"] = json!("待修复，未导出实体");
                    } else {
                        let tris = spatial::triangles(p)?;
                        let file = format!("model_mm/{index:04}.stl");
                        write(
                            &file,
                            &solid_geometry::interop::export_stl_binary(&tris, id, 1.0)?,
                        )?;
                        models += 1;
                        row["mesh"] = json!(file);
                        row["status"] = json!("有效实体，待工艺复核");
                        if study && special.is_some() {
                            row["status"] = json!("专项工艺须独立验证");
                        }
                        if !choices.is_empty() {
                            let kinds: Vec<_> = choices.iter().copied().map(Into::into).collect();
                            let results = solid_moldflow::bvh_undercut::TriMeshMm::from_tris(
                                tris.iter().map(|t| t.map(|v| v.map(f64::from))).collect(),
                            )
                            .and_then(|mesh| {
                                solid_moldflow::structural_fea::compare_on_mesh(
                                    &mesh,
                                    std::path::Path::new(&p.meshbin_path),
                                    id,
                                    spec,
                                    force,
                                    target,
                                    &kinds,
                                    None,
                                )
                            });
                            match results {
                                Err(err) => row["analysis_error"] = json!(err),
                                Ok(reports) => {
                                    let mut best: Option<(f64, &str)> = None;
                                    let mut trials = Vec::new();
                                    for (&k, kind) in choices.iter().zip(kinds) {
                                        let Some(r) = reports.get(&kind) else {
                                            trials.push(json!({
                                                "process": k.wire_key(),
                                                "error": "无材料数据",
                                            }));
                                            continue;
                                        };
                                        let price = if k == p.assigned_process {
                                            p.current_price.map(|c| c[0])
                                        } else {
                                            Some(p.price_at(k, batch as f64, false).0)
                                        };
                                        let valid = r.pcg_residual.is_finite()
                                            && r.pcg_residual <= 1e-5
                                            && r.valid_strength(
                                                k.wire_key(),
                                                p.metrics.bbox_size_mm.map(f64::from),
                                                spec.boundary.fdm_orientation_deg,
                                            );
                                        if k == p.assigned_process && valid {
                                            solved += 1;
                                        }
                                        if valid && r.verdict == "PASS" {
                                            if let Some(cost) =
                                                price.filter(|x| x.is_finite() && *x > 0.0)
                                            {
                                                if best.is_none_or(|(b, _)| cost < b) {
                                                    best = Some((cost, k.wire_key()));
                                                }
                                            }
                                        }
                                        trials.push(json!({
                                            "process": k.wire_key(),
                                            "unit_cny": price,
                                            "verified": valid,
                                            "result": r,
                                        }));
                                    }
                                    row["trials"] = json!(trials);
                                    row["lowest_passing_price"] = json!(best);
                                }
                            }
                        }
                    }
                    rows.push(row);
                    done.fetch_add(1, Ordering::Relaxed);
                }
                let report = json!({
                    "revision": rev,
                    "version": version,
                    "batch": batch,
                    "load_n_per_member": force,
                    "target_fos": target,
                    "analysis": study,
                    "scope": "逐件静载，不含关节接触。仅供评审",
                    "known_unit_subtotal_cny": subtotal,
                    "cost_breakdown": cost_breakdown,
                    "unpriced": missing,
                    "members": rows,
                });
                write(
                    "BOM.json",
                    &serde_json::to_vec_pretty(&report).map_err(|e| e.to_string())?,
                )?;
                let data = zip.finish().map_err(|e| e.to_string())?.into_inner();
                std::fs::create_dir_all(&out).map_err(|e| e.to_string())?;
                let stamp = std::time::SystemTime::now()
                    .duration_since(std::time::UNIX_EPOCH)
                    .unwrap_or_default()
                    .as_nanos();
                let dest = out.join(format!("review-{stamp}.zip"));
                if cancel.load(Ordering::Relaxed) {
                    return Err("已取消".into());
                }
                std::fs::File::create_new(&dest)
                    .and_then(|mut f| f.write_all(&data))
                    .map_err(|e| e.to_string())?;
                let summary = if study {
                    format!(" · 当前工艺求解 {solved} 件")
                } else {
                    String::new()
                };
                Ok(format!(
                    "评审包 {total} 件 · 实体 {models} 件 · 待估 {} 件{summary} · {}",
                    missing.len(),
                    dest.display()
                ))
            };
            phase7::AsyncJobOutcome::Subsystem(epoch, rev.clone(), run())
        })?;
        self.last_dcad_summary = format!("{title} · {total} 件");
        Ok(self.last_dcad_summary.clone())
    }
}
