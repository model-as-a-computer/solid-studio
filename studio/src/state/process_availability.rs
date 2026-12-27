//! Every selected component can be studied. These restrictions govern
//! assigning a process or approving a trial, including through shortcuts.
use super::*;
#[cfg(test)]
use crate::model::eligibility::ROUTES;
use crate::model::eligibility::{AssignmentRules, ProcessAvailability, Unavailable};

impl StudioState {
    pub(super) fn assignment_rules(&self) -> AssignmentRules<'_> {
        AssignmentRules {
            pool: &self.brief.intent.pool,
            pinned: &self.advisor_goal.locked_part_ids,
        }
    }

    /// Open exactly the requested member, even if it needs repair or is
    /// currently purchased. Navigation must never assign it to a new route.
    pub(crate) fn open_part_process(&mut self, id: &str, route: Option<AdaptProcess>) -> bool {
        let Some(p) = self.graph.as_ref().and_then(|g| g.part_by_id(id)) else {
            return false;
        };
        let purchased = p.is_purchased();
        let route = route.unwrap_or_else(|| AdaptProcess::from_process_kind(p.assigned_process));
        self.adapt_scope = AdaptScopeMode::SinglePart;
        self.enter_adapt_process(route, Some(id));
        self.compare_processes = purchased;
        true
    }

    pub(super) fn member_availability(&self, p: &PartNode) -> ProcessAvailability {
        let mut options = ProcessAvailability::single(p, &self.brief.intent.pool);
        if self.advisor_goal.locked_part_ids.contains(&p.part_id) {
            options.apply_pin(p.assigned_process);
        }
        options
    }

    fn unit_availability(
        &self,
        unit: &ManufacturingUnit,
        active: &PartNode,
    ) -> ProcessAvailability {
        let Some(g) = &self.graph else {
            return ProcessAvailability::none(Unavailable::Selection);
        };
        let mut available = self.member_availability(active);
        let mut members = 0;
        for p in g.parts.iter().filter(|p| p.unit_id == unit.unit_id) {
            members += 1;
            if p.part_id != active.part_id {
                available.include_member(&self.member_availability(p));
            }
        }
        if members == 0 || members != unit.part_ids.len() {
            return ProcessAvailability::none(Unavailable::Group);
        }
        available
    }

    /// Allocate changes the whole unit. Skip ineligible or unchanged assignments.
    pub(crate) fn next_unit_process(&self, unit: &ManufacturingUnit) -> Option<ProcessKind> {
        if unit.process == ProcessKind::StandardHardware {
            return None;
        }
        let p = self.graph.as_ref()?.part_by_id(unit.part_ids.first()?)?;
        let routes = self.unit_availability(unit, p);
        let mut candidate = unit.process.next_cycle();
        while candidate != unit.process {
            if routes.allows(AdaptProcess::from_process_kind(candidate)) {
                return Some(candidate);
            }
            candidate = candidate.next_cycle();
        }
        None
    }

    /// Inspection is useful even when the manufacturing action is blocked.
    /// Keep the confirmation path's independent, full key check at commit.
    pub(crate) fn process_review_enabled(&self) -> bool {
        if self.reviewing_prints() || self.adapting() {
            return false;
        }
        if let Some(notice) = self.preview_notice() {
            return !notice.busy;
        }
        // On an explicitly opened failed job this button inspects the mesh
        // or retries the existing request. Neither action confirms a route.
        if self.adapt_process == AdaptProcess::Fdm
            && matches!(
                self.fdm_preview(),
                FdmPreview::Blocked(_) | FdmPreview::Failed(_)
            )
        {
            return true;
        }
        let routes = self.process_availability();
        if !routes.allows(self.adapt_process) {
            return false;
        }
        match self.adapt_process {
            AdaptProcess::Sla => {
                routes.allows_sla(self.sla.variant)
                    && !self.sla_slicing_in_progress
                    && self.active_sla_stack.as_ref().is_some_and(|st| {
                        st.part_id == self.selected_part_id && st.suction_cups_active == 0
                    })
            }
            AdaptProcess::Sls => self.powder_ready(),
            AdaptProcess::Mold if self.mold.sub_mode == MoldSubMode::Moldflow => {
                self.flow_selected()
            }
            AdaptProcess::Fdm => !self.slicing_in_progress(),
            _ => true,
        }
    }

    pub(crate) fn process_availability(&self) -> ProcessAvailability {
        self.graph
            .as_ref()
            .and_then(|g| g.part_by_id(&self.selected_part_id))
            .map(|p| self.availability_for(p))
            .unwrap_or_else(|| ProcessAvailability::none(Unavailable::Selection))
    }

    pub(super) fn availability_for(&self, active: &PartNode) -> ProcessAvailability {
        if let Some(unit) = self
            .graph
            .as_ref()
            .and_then(|g| g.units.iter().find(|u| u.unit_id == active.unit_id))
        {
            if unit.locked_indivisible || self.adapt_scope == AdaptScopeMode::IndivisibleUnit {
                return self.unit_availability(unit, active);
            }
        }
        self.member_availability(active)
    }

    /// Route selection opens a study for a precise ID. A stale selection
    /// cannot silently fall back to the first part in the assembly.
    pub(crate) fn select_process_tab(&mut self, route: AdaptProcess) -> bool {
        if self.top_stage != TopStage::Adapt
            || self.adapt_sub_tab != AdaptSubTab::ProcessSim
            || self
                .graph
                .as_ref()
                .and_then(|g| g.part_by_id(&self.selected_part_id))
                .is_none()
        {
            return false;
        }
        let compare = self.compare_processes;
        self.enter_adapt_process(route, None);
        self.compare_processes = compare;
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{PartGeometryMetrics, ProcessOptionQuote};

    fn part(name: &str) -> PartNode {
        PartNode {
            part_id: name.into(),
            unit_id: "group".into(),
            metrics: PartGeometryMetrics {
                bbox_size_mm: [70., 32., 5.],
                volume_cm3: 11.2,
                is_watertight: true,
                sla_fits: Some([true; 3]),
                ..Default::default()
            },
            options: ROUTES
                .into_iter()
                .map(|p| ProcessOptionQuote {
                    process: p.to_process_kind(),
                    ..Default::default()
                })
                .collect(),
            ..Default::default()
        }
    }

    #[test]
    fn missing_route_and_confirmed_pool_are_independent_of_cost() {
        let mut p = part("sheet");
        let mut intent = brief::Intent::default();
        assert!(ProcessAvailability::single(&p, &intent.pool)
            .hint()
            .is_empty());
        p.options.retain(|q| q.process != ProcessKind::Cnc);
        intent.pool.retain(|k| *k != ProcessKind::Mold);
        let a = ProcessAvailability::single(&p, &intent.pool);
        assert_eq!(a.reason(AdaptProcess::Cnc), Some(Unavailable::Missing));
        assert_eq!(a.reason(AdaptProcess::Mold), Some(Unavailable::Pool));
        assert!(a.allows(AdaptProcess::Fdm) && a.allows(AdaptProcess::Sla));
        assert!(a.hint().contains("CNC") && a.hint().contains("注塑"));
        p.metrics.is_tiny_hardware = true;
        assert!(ProcessAvailability::single(&p, &intent.pool).allows(AdaptProcess::Fdm));
        p.assigned_process = ProcessKind::StandardHardware;
        assert_eq!(
            ProcessAvailability::single(&p, &intent.pool).blocked,
            [Some(Unavailable::Hardware); 5]
        );
        p.metrics.is_tiny_hardware = false;
        p.assigned_process = ProcessKind::Fdm;
        for volume in [0., -1., f64::NAN, f64::INFINITY] {
            p.metrics.volume_cm3 = volume;
            assert_eq!(
                ProcessAvailability::single(&p, &intent.pool).blocked,
                [Some(Unavailable::Mesh); 5]
            );
        }
    }

    #[test]
    fn full_scale_profiles_and_legacy_graph_have_conservative_limits() {
        use makepad_micro_serde::{DeJson, SerJson};
        let mut p = part("beam");
        let mut old: serde_json::Value = serde_json::from_str(&p.metrics.serialize_json()).unwrap();
        old.as_object_mut().unwrap().remove("sla_fits");
        p.metrics = PartGeometryMetrics::deserialize_json(&old.to_string()).unwrap();
        assert!(p.metrics.sla_fits.is_none());
        for (x, fdm, powder) in [
            (256., true, true),
            (256.5, false, true),
            (340., false, true),
            (340.2, false, false),
        ] {
            p.metrics.bbox_size_mm[0] = x;
            let routes = ProcessAvailability::single(&p, &brief::Intent::default().pool);
            assert_eq!(routes.allows(AdaptProcess::Fdm), fdm);
            assert_eq!(routes.allows(AdaptProcess::Sls), powder);
            assert!(!routes.allows_sla(SlaVariant::Flat0Solid));
            assert!(
                !routes.allows(AdaptProcess::Sla),
                "no bounding-box pose fits"
            );
        }
        p.metrics.bbox_size_mm = [617., 33., 8.];
        let routes = ProcessAvailability::single(&p, &brief::Intent::default().pool);
        assert!(!routes.allows(AdaptProcess::Sla));
        assert!(routes.allows(AdaptProcess::Cnc) && routes.allows(AdaptProcess::Mold));
    }

    #[test]
    fn study_opens_every_route_for_existing_members_and_never_redirects_missing_ids() {
        let mut st = StudioState::new();
        st.top_stage = TopStage::Adapt;
        st.adapt_sub_tab = AdaptSubTab::ProcessSim;
        st.adapt_process = AdaptProcess::Fdm;
        let mut open = part("open");
        open.metrics.is_watertight = false;
        st.graph = Some(AssemblyGraph {
            parts: vec![open, part("valid")],
            units: vec![ManufacturingUnit {
                unit_id: "group".into(),
                part_ids: vec!["open".into(), "valid".into()],
                ..Default::default()
            }],
            ..Default::default()
        });
        st.selected_part_id = "missing".into();
        for route in ROUTES {
            assert!(!st.select_process_tab(route));
            assert_eq!(st.selected_part_id, "missing");
            assert_eq!(st.adapt_process, AdaptProcess::Fdm);
        }
        st.selected_part_id = "open".into();
        for route in ROUTES {
            assert!(st.select_process_tab(route));
            assert_eq!(st.selected_part_id, "open");
            assert_eq!(st.adapt_process, route);
            assert_eq!(
                st.process_availability().reason(route),
                Some(Unavailable::Mesh)
            );
            st.commit_active_node();
            assert!(!st.reviewing_prints() && !st.adapting());
            assert_ne!(
                st.study_member().unwrap().decision_state,
                DecisionState::Committed
            );
        }
        st.selected_part_id = "valid".into();
        assert!(st.process_availability().hint().is_empty());
        st.brief.draft_pool = Some(vec![ProcessKind::SlsMjf]);
        assert!(st.process_availability().allows(AdaptProcess::Fdm));
        st.adapt_scope = AdaptScopeMode::IndivisibleUnit;
        assert!(st.select_process_tab(AdaptProcess::Cnc));
        assert!(st.tooling_study_only());
        assert!(!st.process_availability().allows(AdaptProcess::Cnc));
        st.commit_active_node();
        assert!(!st.adapting());
        st.adapt_scope = AdaptScopeMode::SinglePart;
        st.graph.as_mut().unwrap().units[0].locked_indivisible = true;
        assert!(st.process_availability().hint().contains("组内"));
        assert!(st
            .next_unit_process(&st.graph.as_ref().unwrap().units[0])
            .is_none());
        st.selected_part_id = "open".into();
        assert!(st.select_process_tab(AdaptProcess::Fdm));
        assert!(
            st.fdm_alternative().is_none(),
            "alternate would still be locked"
        );
        st.graph.as_mut().unwrap().units[0].locked_indivisible = false;
        assert_eq!(st.fdm_alternative().unwrap().part_id, "valid");
        st.selected_part_id = "valid".into();
        assert!(st.process_availability().hint().is_empty());
    }

    #[test]
    fn group_requires_one_shared_sla_pose() {
        let mut a = part("a");
        let mut b = part("b");
        a.metrics.sla_fits = Some([true, false, false]);
        b.metrics.sla_fits = Some([false, true, true]);
        let mut options = ProcessAvailability::single(&a, &brief::Intent::default().pool);
        let other = ProcessAvailability::single(&b, &brief::Intent::default().pool);
        assert!(options.allows(AdaptProcess::Sla) && other.allows(AdaptProcess::Sla));
        options.include_member(&other);
        assert_eq!(options.reason(AdaptProcess::Sla), Some(Unavailable::Group));
        assert!(options.allows(AdaptProcess::Fdm));
    }
}
