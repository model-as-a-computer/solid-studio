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

    pub fn assign_member(
        &mut self,
        id: &str,
        process: ProcessKind,
        decision: DecisionState,
        whole: bool,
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
        if ids.is_empty()
            || ids.iter().any(|pid| {
                self.part_by_id(pid)
                    .is_none_or(|p| p.metrics.is_tiny_hardware != (process == ProcessKind::StandardHardware))
            })
        {
            return Err("禁止将外购件与自制件互换".into());
        }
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
        if p.metrics.is_tiny_hardware {
            return ProcessKind::StandardHardware;
        }
        match strategy {
            GlobalStrategy::ZeroMold if p.recommended_process == ProcessKind::Mold => ProcessKind::Fdm,
            GlobalStrategy::AllSteel if p.recommended_process != ProcessKind::Cnc => ProcessKind::Mold,
            _ => p.recommended_process,
        }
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
                if pinned.contains(id) || p.metrics.is_tiny_hardware {
                    *k = p.assigned_process;
                }
            }
        }
    }

    pub fn apply_plan(&mut self, plan: &[(String, ProcessKind)], pinned: &[String]) -> Result<(), String> {
        let by_id: HashMap<_, _> = plan.iter().map(|(id, k)| (id.as_str(), *k)).collect();
        if by_id.len() != self.parts.len() || plan.len() != self.parts.len() {
            return Err("工艺清单不完整".into());
        }
        for p in &self.parts {
            let k = *by_id.get(p.part_id.as_str()).ok_or("零件清单不匹配")?;
            if p.metrics.is_tiny_hardware != (k == ProcessKind::StandardHardware)
                || (pinned.contains(&p.part_id) && k != p.assigned_process)
            {
                return Err(format!("零件 {} 已受约束", p.display_name));
            }
        }
        for u in &self.units {
            if u.locked_indivisible
                && u.part_ids
                    .windows(2)
                    .any(|ids| by_id.get(ids[0].as_str()) != by_id.get(ids[1].as_str()))
            {
                return Err(format!("方案会拆分锁定单元 {}", u.display_name));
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
        let (piece, tool) = self.base_rates(process, combined);
        let count = solid_domain::mold_inputs::sets(self.mold_capacity, qty);
        solid_geometry::machining::quote(process == ProcessKind::Mold, piece, tool * count, qty)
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
