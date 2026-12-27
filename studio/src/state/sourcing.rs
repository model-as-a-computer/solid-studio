//! A small solid can be made or bought. Procurement is an explicit
//! revision-bound choice, never an automatic consequence of its dimensions.
use super::*;

impl StudioState {
    pub fn purchase_spec(&self, id: &str) -> &str {
        self.engineering
            .purchases
            .get(id)
            .map_or("", String::as_str)
    }

    pub fn choose_sourcing(&mut self, spec: Option<&str>) -> Result<(), String> {
        if self.saving() || self.reviewing_prints() || self.adapting() || self.exporting_in_progress
        {
            return Err("请等待当前保存或复核完成".into());
        }
        let spec = spec.map(str::trim);
        if spec.is_some_and(|s| !solid_domain::procurement::valid_spec(s)) {
            return Err("请填写 3–120 字的采购型号或标准规格，不能使用公式前缀、竖线或换行".into());
        }
        let id = self.selected_part_id.clone();
        let mut graph = self.graph.clone().ok_or("请先载入模型")?;
        let p = graph.part_by_id(&id).ok_or("请先选择零件")?;
        let buy = spec.is_some();
        let change_role = buy != p.is_purchased();
        if !p.metrics.is_tiny_hardware || !p.metrics.printable_solid() {
            return Err("仅封闭的小型零件可确认标准件规格".into());
        }
        if !change_role
            && (spec.is_none()
                || (self.purchase_spec(&id) == spec.unwrap_or_default()
                    && p.decision_state == DecisionState::Committed))
        {
            return Err("当前选择未改变".into());
        }
        let unit = graph
            .units
            .iter()
            .find(|u| u.unit_id == p.unit_id)
            .ok_or("零件缺少制造单元")?;
        if change_role
            && (unit.locked_indivisible || self.advisor_goal.locked_part_ids.contains(&id))
        {
            return Err("请先解除工艺与整组锁定".into());
        }
        if buy
            && (self.engineering.plans.get(&id).is_some_and(|v| {
                v.allowance.is_some()
                    || !v.walls.is_empty()
                    || v.applied.as_ref().is_some_and(|a| a.recipe.changes_mesh())
            }) || self
                .datum_lock
                .pins
                .iter()
                .any(|pin| pin.part_id == id && pin.applied))
        {
            return Err("已改形的零件不能按原始标准件采购，请先撤销几何修改".into());
        }
        let group = p.unit_id.clone();
        let name = p.display_name.clone();
        let split = change_role && unit.part_ids.len() > 1;
        let target = if buy {
            ProcessKind::StandardHardware
        } else {
            let mut candidate = p.clone();
            candidate.assigned_process = ProcessKind::Fdm;
            let rules = self.assignment_rules();
            std::iter::once(ProcessKind::Fdm)
                .chain(rules.pool.iter().copied())
                .find(|&k| rules.check(&[&candidate], k).is_ok())
                .ok_or("工艺池中没有可用的自制工艺")?
        };
        let p = graph.part_by_id_mut(&id).ok_or("成员已更改")?;
        p.assigned_process = target;
        p.decision_state = if buy {
            DecisionState::Committed
        } else {
            DecisionState::Exploring
        };
        p.refresh_recommendation(self.batch_qty);
        p.refresh_colors();
        if change_role {
            let mut layout = groups::membership(&graph);
            let prior = layout
                .iter_mut()
                .find(|u| u.id == group)
                .ok_or("缺少原分组")?;
            if split {
                prior.parts.retain(|part| part != &id);
                let digest = crate::cad_loader::digest_bytes(id.as_bytes());
                layout.push(groups::Membership {
                    id: format!("member_{}", digest.chars().take(20).collect::<String>()),
                    name: crate::cad_loader::group_label(layout.len() + 1, &name),
                    parts: vec![id.clone()],
                });
            } else if prior.name == "外购件" {
                prior.name = crate::cad_loader::group_label(graph.units.len(), &name);
            }
            let mut units = groups::restore(&graph, &layout)?;
            for u in &mut units {
                u.locked_indivisible = graph
                    .units
                    .iter()
                    .any(|v| v.unit_id == u.unit_id && v.locked_indivisible);
            }
            groups::install(&mut graph, units);
        }
        graph.recompute_rollup();
        self.push_undo_snapshot();
        self.cancel_in_flight_slice();
        self.clear_fdm_preview();
        self.active_sla_stack = None;
        self.expanded_unit_id = graph.part_by_id(&id).ok_or("成员已更改")?.unit_id.clone();
        self.graph = Some(graph);
        if let Some(label) = spec {
            self.engineering.purchases.insert(id.clone(), label.into());
            self.engineering.boundaries.remove(&id);
            self.engineering.plans.remove(&id);
            self.invalidate_shape_inputs(&id);
        } else {
            self.engineering.purchases.remove(&id);
        }
        self.restore_controls();
        self.refresh_tco();
        self.brief.message = if let Some(label) = spec {
            format!("{name} · 已确认采购规格 {label} · 单价为估算")
        } else {
            format!("{name} · 已改为自制 {}，请复核后定型", target.short_tag())
        };
        self.push_receipt(self.brief.message.clone());
        Ok(())
    }
}
