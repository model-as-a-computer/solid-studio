//! Save membership independently from price-ranked rows and initial advice.
//! One member belongs to exactly one unit, including after a split or undo.
use super::*;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub(super) struct Membership {
    pub id: String,
    pub name: String,
    pub parts: Vec<String>,
}

pub(super) fn membership(g: &AssemblyGraph) -> Vec<Membership> {
    g.units
        .iter()
        .map(|u| Membership {
            id: u.unit_id.clone(),
            name: u.display_name.clone(),
            parts: u.part_ids.clone(),
        })
        .collect()
}

fn valid_label(s: &str) -> bool {
    !s.is_empty()
        && s.chars().count() <= 64
        && s == s.trim()
        && !s.chars().any(char::is_control)
        && !s.starts_with(['=', '+', '-', '@'])
}

/// Recover only the exact old generated spelling. The original serialized
/// bytes still participate in revision verification before installation.
fn restored_label(g: &AssemblyGraph, m: &Membership) -> Option<String> {
    if valid_label(&m.name) { return Some(m.name.clone()); }
    if !matches!(m.id.as_str(),"unit_mold"|"unit_cnc"|"unit_fdm"|"unit_sla"|"unit_sls") { return None; }
    let first = &g.part_by_id(m.parts.first()?)?.display_name;
    let old = first.chars().take(13).collect::<String>();
    let number = (1..=5).find(|i|m.name == format!("组 {i} · {old}"))?;
    Some(crate::cad_loader::group_label(number,first))
}

pub(super) fn validate_save(g:&AssemblyGraph, saved:&[Membership]) -> Result<(), String> {
    if saved.is_empty() || saved.iter().any(|m|!valid_label(&m.name)) {
        return Err("制造单元名称无效，请更正后再保存".into());
    }
    restore(g,saved).map(|_|())
}

pub(super) fn restore(g: &AssemblyGraph, saved: &[Membership]) -> Result<Vec<ManufacturingUnit>, String> {
    if saved.is_empty() {
        return Ok(g.units.clone());
    }
    let mut units = Vec::with_capacity(saved.len());
    let mut unit_ids = BTreeSet::new();
    let mut part_ids = BTreeSet::new();
    for m in saved {
        if m.id.is_empty()
            || !m
                .id
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-'))
            || !unit_ids.insert(m.id.as_str())
            || m.parts.is_empty()
        {
            return Err("制造单元标识、名称或成员无效".into());
        }
        let mut hardware = None;
        for id in &m.parts {
            let p = g.part_by_id(id).ok_or("编组中存在未知零件")?;
            if !part_ids.insert(id.as_str()) {
                return Err(format!("零件 {id} 重复编组"));
            }
            if hardware
                .replace(p.is_purchased())
                .is_some_and(|v| v != p.is_purchased())
            {
                return Err("外购标准件与自制件须分开编组".into());
            }
        }
        units.push(ManufacturingUnit {
            unit_id: m.id.clone(),
            display_name: restored_label(g,m).ok_or("制造单元名称无效")?,
            part_ids: m.parts.clone(),
            ..Default::default()
        });
    }
    if part_ids.len() != g.parts.len() {
        return Err("制造单元未覆盖全部零件".into());
    }
    Ok(units)
}

pub(super) fn install(g: &mut AssemblyGraph, units: Vec<ManufacturingUnit>) {
    let owners = units
        .iter()
        .flat_map(|u| u.part_ids.iter().map(|p| (p, &u.unit_id)))
        .collect::<BTreeMap<_, _>>();
    for p in &mut g.parts {
        p.unit_id = owners[&p.part_id].clone()
    }
    g.units = units;
}

impl StudioState {
    /// In multi-select mode the active part can be outside the highlighted set.
    /// Only use a manufacturing unit when every selected ID belongs to it.
    pub(crate) fn selection_unit(&self) -> Option<&ManufacturingUnit> {
        let ids = &self.sub_editor.selected;
        let g = self.graph.as_ref()?;
        let owner = &g.part_by_id(ids.first()?)?.unit_id;
        g.units.iter().find(|u| {
            u.unit_id == *owner && u.part_ids.iter().filter(|id| ids.contains(*id)).count() == ids.len()
        })
    }

    pub(crate) fn select_manufacturing_unit(&mut self, uid: &str) {
        let Some(g) = &self.graph else { return };
        let Some(unit) = g.units.iter().find(|u| u.unit_id == uid) else { return };
        self.sub_editor.selected = unit.part_ids.iter().cloned().collect();
        self.sub_editor.reset_selection_feedback();
        self.select_unit(uid);
        self.zoom_to(0, "");
    }

    pub(crate) fn import_lock_target(&self) -> Option<&ManufacturingUnit> {
        let g = self.graph.as_ref()?;
        let u = if self.subsystem_selecting() {
            self.selection_unit().filter(|u| u.part_ids.len() == self.sub_editor.selected.len())?
        } else {
            g.units.iter().find(|u| u.unit_id == self.expanded_unit_id)?
        };
        (u.locked_indivisible || (!g.mixed(u)
            && u.part_ids.windows(2).all(|p| self.sls.grade(&p[0]) == self.sls.grade(&p[1]))))
            .then_some(u)
    }

    pub(crate) fn group_seed(&self) -> BTreeSet<String> {
        if self.subsystem_selecting() {
            self.sub_editor.selected.clone()
        } else {
            BTreeSet::from([self.selected_part_id.clone()])
        }
    }

    pub(crate) fn check_group_selection(
        &self,
        selected: &BTreeSet<String>,
        lock: bool,
        split: bool,
    ) -> Result<Vec<&PartNode>, String> {
        let g = self.graph.as_ref().ok_or("请先载入装配体")?;
        if self.saving() || self.adapting() || self.reviewing_prints() || self.phase7.job_active {
            return Err("保存或工艺校核中，请稍后再编组".into());
        }
        let members = g
            .parts
            .iter()
            .filter(|p| selected.contains(&p.part_id))
            .collect::<Vec<_>>();
        if selected.len() != members.len() || members.is_empty() {
            return Err("请选择当前装配中的零件".into());
        }
        if !split && members.len() < 2 {
            return Err("至少选择两个零件后编组".into());
        }
        for u in &g.units {
            if u.locked_indivisible && u.part_ids.iter().any(|p| selected.contains(p)) {
                return Err(format!("请先解锁「{}」", u.display_name));
            }
        }
        let first = members[0];
        if !split && members.iter().any(|p| p.is_purchased() != first.is_purchased()) {
            return Err("外购标准件与自制件须分开编组".into());
        }
        if !split
            && lock
            && members.iter().any(|p| {
                p.assigned_process != first.assigned_process
                    || p.assigned_process == ProcessKind::SlsMjf
                        && self.sls.grade(&p.part_id) != self.sls.grade(&first.part_id)
            })
        {
            return Err("所选工艺或粉材不同，请先选「允许拆分」并统一工艺".into());
        }
        Ok(members)
    }

    /// The list is in graph order. Visible rows and pagination never
    /// determine identity. Selecting mixed processes requires an explicit
    /// unlocked group so no assignment is silently overwritten.
    pub fn regroup(
        &mut self,
        selected: &BTreeSet<String>,
        name: &str,
        lock: bool,
        split: bool,
    ) -> Result<(), String> {
        let members = self.check_group_selection(selected, lock, split)?;
        if !split && !name.is_empty() && (!valid_label(name) || name.chars().count() > 24) {
            return Err("组名最多 24 字，请勿使用公式前缀或换行".into());
        }
        let g = self.graph.as_ref().unwrap();
        let mut layout = membership(g);
        for u in &mut layout {
            u.parts.retain(|p| !selected.contains(p));
        }
        layout.retain(|u| !u.parts.is_empty());
        let old_count = layout.len();
        let mut add = |parts: Vec<String>, label: String| {
            let digest =
                crate::cad_loader::digest_bytes(&serde_json::to_vec(&parts).expect("text member IDs"));
            let id = format!("group_{}", solid_domain::prefix(&digest, 20));
            let name = if label.is_empty() {
                format!("制造组 · {}", solid_domain::prefix(&digest, 6))
            } else {
                label
            };
            layout.push(Membership { id, name, parts })
        };
        if split {
            for p in &members {
                add(
                    vec![p.part_id.clone()],
                    format!("单件 · {}", p.part_id.chars().filter(|c|!c.is_control()).take(32).collect::<String>()).trim().to_owned(),
                );
            }
        } else {
            add(
                members.iter().map(|p| p.part_id.clone()).collect(),
                name.to_string(),
            );
        }
        let mut units = restore(g, &layout)?;
        for (i, u) in units.iter_mut().enumerate() {
            u.locked_indivisible = if i >= old_count {
                lock && !split
            } else {
                g.units
                    .iter()
                    .any(|old| old.unit_id == u.unit_id && old.locked_indivisible)
            };
        }
        if layout == membership(g) && !lock {
            return Err("编组未改变".into());
        }
        let message = if split {
            format!("已拆分 {} 件 · 可单独选工艺", members.len())
        } else {
            format!(
                "{} · {} 件 · {}",
                units[old_count].display_name,
                members.len(),
                if lock { "整体锁定" } else { "允许拆分" }
            )
        };
        self.push_undo_snapshot();
        let g = self.graph.as_mut().unwrap();
        install(g, units);
        for p in &mut g.parts {
            if selected.contains(&p.part_id) && p.decision_state == DecisionState::Committed {
                p.decision_state = DecisionState::Exploring;
            }
        }
        self.expanded_unit_id = g
            .part_by_id(&self.selected_part_id)
            .map(|p| p.unit_id.clone())
            .unwrap_or_default();
        self.refresh_tco();
        self.push_receipt(message);
        Ok(())
    }
}
