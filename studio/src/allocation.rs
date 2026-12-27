//! Pricing and process assignment operate on the same member IDs as the
//! allocation cards, optimizer and package. A locked unit has one process.
use super::*;

impl AssemblyGraph {
    pub fn mixed(&self, u: &ManufacturingUnit) -> bool {
        u.part_ids.iter().any(|id| {
            self.part_by_id(id)
                .is_none_or(|p| p.assigned_process != u.process)
        })
    }

    // A parameter edit may invalidate an existing decision. It cannot
    // change a different member's process, even in whole-unit view.
    pub(crate) fn reopen_members(&mut self, id: &str, k: ProcessKind, whole: bool) {
        let Some(part) = self.part_by_id(id) else {
            return;
        };
        let uid = part.unit_id.clone();
        let joint = whole
            || self
                .units
                .iter()
                .any(|u| u.unit_id == uid && u.locked_indivisible);
        for p in &mut self.parts {
            if (p.part_id == id || (joint && p.unit_id == uid)) && p.assigned_process == k {
                p.decision_state = DecisionState::Exploring;
                p.refresh_colors();
            }
        }
    }

    pub fn assign_member(
        &mut self,
        id: &str,
        process: ProcessKind,
        decision: DecisionState,
        whole: bool,
        rules: AssignmentRules,
    ) -> Result<usize, String> {
        let part = self.part_by_id(id).ok_or("未选中零件")?;
        let unit = self
            .units
            .iter()
            .find(|u| u.unit_id == part.unit_id)
            .ok_or("零件缺少制造单元")?;
        let ids = if whole || unit.locked_indivisible {
            unit.part_ids.clone()
        } else {
            vec![id.into()]
        };
        let members = ids
            .iter()
            .map(|pid| self.part_by_id(pid).ok_or("制造单元成员缺失"))
            .collect::<Result<Vec<_>, _>>()?;
        rules.check(&members, process)?;
        for p in &mut self.parts {
            if ids.contains(&p.part_id) {
                p.assigned_process = process;
                p.decision_state = decision;
                p.refresh_colors();
            }
        }
        self.recompute_rollup();
        Ok(ids.len())
    }

    pub fn strategy_assignment(&self, p: &PartNode, strategy: GlobalStrategy) -> ProcessKind {
        if p.is_purchased() {
            return ProcessKind::StandardHardware;
        }
        match strategy {
            GlobalStrategy::ZeroMold if p.recommended_process == ProcessKind::Mold => {
                ProcessKind::Fdm
            }
            GlobalStrategy::AllSteel if p.recommended_process != ProcessKind::Cnc => {
                ProcessKind::Mold
            }
            _ => p.recommended_process,
        }
    }

    /// Use one feasible plan for both the cost curves and the action.
    /// Keep pinned members fixed. For an unavailable recommendation, choose
    /// the least expensive eligible alternative for the entire locked unit.
    pub fn strategy_plan(
        &self,
        strategy: GlobalStrategy,
        rules: AssignmentRules,
    ) -> Result<Vec<(String, ProcessKind)>, String> {
        if self.parts.is_empty() {
            return Err("没有可分配的零件".into());
        }
        let mut plan = self
            .parts
            .iter()
            .map(|p| (p.part_id.clone(), self.strategy_assignment(p, strategy)))
            .collect::<Vec<_>>();
        self.atomic_plan(&mut plan, rules.pinned);
        let mut groups = std::collections::BTreeMap::new();
        for (i, p) in self.parts.iter().enumerate() {
            let locked = self
                .units
                .iter()
                .any(|u| u.unit_id == p.unit_id && u.locked_indivisible);
            groups
                .entry((locked, if locked { &p.unit_id } else { &p.part_id }))
                .or_insert_with(Vec::new)
                .push(i);
        }
        for ((locked, _), indices) in groups {
            let members = indices.iter().map(|&i| &self.parts[i]).collect::<Vec<_>>();
            let preferred = plan[indices[0]].1;
            let fixed = members.iter().any(|p| rules.pinned.contains(&p.part_id));
            let allowed = |k| {
                (fixed || strategy != GlobalStrategy::ZeroMold || k != ProcessKind::Mold)
                    && rules.check(&members, k).is_ok()
            };
            if allowed(preferred) {
                continue;
            }
            let cost = |k| {
                members
                    .iter()
                    .map(|p| {
                        p.price_at(k, self.batch_qty as f64, locked && members.len() > 1)
                            .0
                    })
                    .sum::<f64>()
            };
            let next = rules
                .pool
                .iter()
                .copied()
                .filter(|&k| allowed(k))
                .min_by(|&a, &b| cost(a).total_cmp(&cost(b)))
                .ok_or_else(|| format!("{} · 当前约束下没有可用工艺", members[0].display_name))?;
            for i in indices {
                plan[i].1 = next;
            }
        }
        Ok(plan)
    }

    /// Normalise recommendations as units *before* scoring. A constrained
    /// member keeps its whole group on the original process.
    pub fn atomic_plan(&self, assignments: &mut [(String, ProcessKind)], pinned: &[String]) {
        for u in &self.units {
            if !u.locked_indivisible {
                continue;
            }
            let mut group = assignments.iter().filter(|(id, _)| u.part_ids.contains(id));
            let Some((_, first)) = group.next() else {
                continue;
            };
            let same = group.all(|(_, proc)| proc == first);
            let original = self
                .part_by_id(&u.part_ids[0])
                .map_or(u.process, |p| p.assigned_process);
            let chosen = if u.part_ids.iter().any(|id| pinned.contains(id)) {
                original
            } else if same {
                *first
            } else if assignments
                .iter()
                .any(|(id, k)| u.part_ids.contains(id) && *k == ProcessKind::Cnc)
            {
                ProcessKind::Cnc
            } else {
                original
            };
            for (id, k) in assignments.iter_mut() {
                if u.part_ids.contains(id) {
                    *k = chosen;
                }
            }
        }
        for (id, k) in assignments {
            if let Some(p) = self.part_by_id(id) {
                if pinned.contains(id) || p.is_purchased() {
                    *k = p.assigned_process;
                }
            }
        }
    }

    pub fn apply_plan(
        &mut self,
        plan: &[(String, ProcessKind)],
        rules: AssignmentRules,
    ) -> Result<(), String> {
        let by_id: HashMap<_, _> = plan.iter().map(|(id, k)| (id.as_str(), *k)).collect();
        if by_id.len() != self.parts.len() || plan.len() != self.parts.len() {
            return Err("工艺清单不完整".into());
        }
        for p in &self.parts {
            let k = *by_id.get(p.part_id.as_str()).ok_or("零件清单不匹配")?;
            rules.check(&[p], k)?;
        }
        for u in &self.units {
            if u.locked_indivisible
                && u.part_ids
                    .windows(2)
                    .any(|ids| by_id.get(ids[0].as_str()) != by_id.get(ids[1].as_str()))
            {
                return Err(format!("方案会拆分锁定单元 {}", u.display_name));
            }
            if u.locked_indivisible {
                let members = u
                    .part_ids
                    .iter()
                    .map(|pid| self.part_by_id(pid).ok_or("制造单元成员缺失"))
                    .collect::<Result<Vec<_>, _>>()?;
                let first = members.first().ok_or("制造单元为空")?;
                rules.check(&members, by_id[first.part_id.as_str()])?;
            }
        }
        for p in &mut self.parts {
            let proc = by_id[p.part_id.as_str()];
            if proc != p.assigned_process {
                p.assigned_process = proc;
                p.decision_state = DecisionState::Exploring;
            }
        }
        self.recompute_rollup();
        Ok(())
    }
}

impl PartNode {
    /// Return the batch-amortised piece cost and upfront tooling separately.
    pub fn price_at(&self, process: ProcessKind, qty: f64, combined: bool) -> (f64, f64) {
        if !self.metrics.printable_solid() {
            // Arithmetic contributes nothing to a known-member subtotal.
            // The UI and receipt never present that subtotal as a complete price.
            return (0., 0.);
        }
        self.planning_price(process, qty, combined)
    }
    pub(crate) fn planning_price(&self, process: ProcessKind, qty: f64, combined: bool) -> (f64, f64) {
        let (piece, tool) = self.base_rates(process, combined);
        solid_domain::pricing::quote(process == ProcessKind::Mold, piece, tool, self.mold_capacity, qty)
    }
    pub fn base_rates(&self, process: ProcessKind, combined: bool) -> (f64, f64) {
        if process == ProcessKind::Mold {
            let [piece, runner] = self
                .fill_quote
                .unwrap_or_else(|| [MoldStageState::default().budget_piece(self), 0.]);
            let tool = solid_domain::mold_inputs::combined_tool(
                self.quote_for(process).map_or(0., |q| q.tooling_cost_cny),
                runner,
                combined,
            );
            return (piece, tool);
        }
        (self.quote_for(process).map_or(0., |q| q.unit_cost_cny), 0.)
    }
}
