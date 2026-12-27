//! The five tabs are stable navigation. A missing route cannot accept input,
//! while a failed or unapproved trial may still be opened for adjustment.
use super::*;
use solid_moldflow::{powder, sla_slicer::raster};

pub(crate) const ROUTES: [AdaptProcess; 5] = [
    AdaptProcess::Fdm,
    AdaptProcess::Mold,
    AdaptProcess::Cnc,
    AdaptProcess::Sla,
    AdaptProcess::Sls,
];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Unavailable {
    Selection,
    Hardware,
    Mesh,
    Pool,
    Missing,
    Size,
    Group,
}

impl Unavailable {
    pub fn reason(self) -> &'static str {
        match self {
            Self::Selection => "请先选择零件",
            Self::Hardware => "外购标准件，不参与自制分配",
            Self::Mesh => "请先修复实体网格",
            Self::Pool => "未纳入已确认的工艺池",
            Self::Missing => "当前零件没有该工艺选项",
            Self::Size => "超出设备成形范围",
            Self::Group => "组内有不适用的零件",
        }
    }
}

#[derive(Debug)]
pub(crate) struct ProcessAvailability {
    blocked: [Option<Unavailable>; 5],
    sla: [bool; 3],
}

impl ProcessAvailability {
    fn none(reason: Unavailable) -> Self {
        Self {
            blocked: [Some(reason); 5],
            sla: [false; 3],
        }
    }

    fn single(p: &PartNode, intent: &brief::Intent) -> Self {
        let m = &p.metrics;
        if m.is_tiny_hardware || p.assigned_process == ProcessKind::StandardHardware {
            return Self::none(Unavailable::Hardware);
        }
        let size = m.bbox_size_mm.map(f64::from);
        if !m.printable_solid() || size.iter().any(|v| !v.is_finite() || *v <= 0.) {
            return Self::none(Unavailable::Mesh);
        }
        let longest = size.into_iter().fold(0., f64::max);
        // A legacy graph has no tilted measurements. Do not infer the tilted
        // envelope from an axis-aligned box. Only rule out impossible spans.
        let sla = m.sla_fits.unwrap_or_else(|| {
            let bed = [raster::BED_X, raster::BED_Y, raster::HEIGHT];
            let possible = longest <= bed.into_iter().map(|v| v * v).sum::<f64>().sqrt() + 1e-4;
            SlaVariant::ALL.map(|variant| match variant {
                SlaVariant::Flat0Solid => size.into_iter().zip(bed).all(|(s, b)| s <= b + 1e-4),
                _ => possible,
            })
        });
        let blocked = ROUTES.map(|route| {
            let kind = route.to_process_kind();
            if !intent.allows(kind) {
                return Some(Unavailable::Pool);
            }
            if p.quote_for(kind).is_none() {
                return Some(Unavailable::Missing);
            }
            let oversized = match route {
                // Supported FDM orientations only permute the three spans.
                AdaptProcess::Fdm => longest > solid_fab::BUILD_EDGE_MM,
                AdaptProcess::Sls => longest > powder::BED - 2. * powder::GAP + 1e-7,
                AdaptProcess::Sla => !sla.contains(&true),
                AdaptProcess::Cnc | AdaptProcess::Mold => false,
            };
            oversized.then_some(Unavailable::Size)
        });
        Self { blocked, sla }
    }

    fn include_member(&mut self, other: &Self) {
        for (blocked, member) in self.blocked.iter_mut().zip(other.blocked) {
            if blocked.is_none() && member.is_some() {
                *blocked = Some(Unavailable::Group);
            }
        }
        for (fits, member) in self.sla.iter_mut().zip(other.sla) {
            *fits &= member;
        }
        if !self.sla.contains(&true) {
            self.blocked[Self::index(AdaptProcess::Sla)].get_or_insert(Unavailable::Group);
        }
    }

    fn index(route: AdaptProcess) -> usize {
        ROUTES
            .iter()
            .position(|&p| p == route)
            .expect("all Adapt processes have a tab")
    }

    pub fn reason(&self, route: AdaptProcess) -> Option<Unavailable> {
        self.blocked[Self::index(route)]
    }

    pub fn allows(&self, route: AdaptProcess) -> bool {
        self.reason(route).is_none()
    }

    pub fn allows_sla(&self, variant: SlaVariant) -> bool {
        self.allows(AdaptProcess::Sla)
            && SlaVariant::ALL
                .into_iter()
                .zip(self.sla)
                .any(|(v, fits)| v == variant && fits)
    }

    pub fn hint(&self) -> String {
        let mut groups: Vec<(Unavailable, Vec<&str>)> = vec![];
        for (route, reason) in ROUTES.into_iter().zip(self.blocked) {
            let Some(reason) = reason else { continue };
            let label = route.to_process_kind().short_tag();
            match groups.iter_mut().find(|(key, _)| *key == reason) {
                Some((_, labels)) => labels.push(label),
                None => groups.push((reason, vec![label])),
            }
        }
        groups
            .into_iter()
            .map(|(reason, labels)| {
                let prefix = if labels.len() == ROUTES.len() {
                    "暂无可用工艺".to_owned()
                } else {
                    labels.join(" / ")
                };
                format!("{prefix} · {}", reason.reason())
            })
            .collect::<Vec<_>>()
            .join("\n")
    }
}

impl StudioState {
    fn unit_availability(
        &self,
        unit: &ManufacturingUnit,
        active: &PartNode,
    ) -> ProcessAvailability {
        let Some(g) = &self.graph else {
            return ProcessAvailability::none(Unavailable::Selection);
        };
        let mut available = ProcessAvailability::single(active, &self.brief.intent);
        let mut members = 0;
        for p in g.parts.iter().filter(|p| p.unit_id == unit.unit_id) {
            members += 1;
            if p.part_id != active.part_id {
                available.include_member(&ProcessAvailability::single(p, &self.brief.intent));
            }
        }
        if members == 0 || members != unit.part_ids.len() {
            return ProcessAvailability::none(Unavailable::Group);
        }
        available
    }

    /// Allocate cycles a whole unit. Never offer a route the same selection
    /// could not open in Adapt, and don't cycle back to the same assignment.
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
        ProcessAvailability::single(active, &self.brief.intent)
    }

    /// Guard queued actions as well as pointer/keyboard events. Opening a
    /// saved or explicitly requested diagnostic view is still permitted.
    pub(crate) fn select_process_tab(&mut self, route: AdaptProcess) -> bool {
        if self.top_stage != TopStage::Adapt
            || self.adapt_sub_tab != AdaptSubTab::ProcessSim
            || !self.process_availability().allows(route)
        {
            return false;
        }
        self.enter_adapt_process(route, None);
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
        assert!(ProcessAvailability::single(&p, &intent).hint().is_empty());
        p.options.retain(|q| q.process != ProcessKind::Cnc);
        intent.pool.retain(|k| *k != ProcessKind::Mold);
        let a = ProcessAvailability::single(&p, &intent);
        assert_eq!(a.reason(AdaptProcess::Cnc), Some(Unavailable::Missing));
        assert_eq!(a.reason(AdaptProcess::Mold), Some(Unavailable::Pool));
        assert!(a.allows(AdaptProcess::Fdm) && a.allows(AdaptProcess::Sla));
        assert!(a.hint().contains("CNC") && a.hint().contains("注塑"));
        p.metrics.is_tiny_hardware = true;
        assert_eq!(
            ProcessAvailability::single(&p, &intent).blocked,
            [Some(Unavailable::Hardware); 5]
        );
        p.metrics.is_tiny_hardware = false;
        for volume in [0., -1., f64::NAN, f64::INFINITY] {
            p.metrics.volume_cm3 = volume;
            assert_eq!(
                ProcessAvailability::single(&p, &intent).blocked,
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
            let routes = ProcessAvailability::single(&p, &brief::Intent::default());
            assert_eq!(routes.allows(AdaptProcess::Fdm), fdm);
            assert_eq!(routes.allows(AdaptProcess::Sls), powder);
            assert!(!routes.allows_sla(SlaVariant::Flat0Solid));
            assert!(
                routes.allows(AdaptProcess::Sla),
                "do not guess unknown rotated spans"
            );
        }
        p.metrics.bbox_size_mm = [617., 33., 8.];
        let routes = ProcessAvailability::single(&p, &brief::Intent::default());
        assert!(!routes.allows(AdaptProcess::Sla));
        assert!(routes.allows(AdaptProcess::Cnc) && routes.allows(AdaptProcess::Mold));
    }

    #[test]
    fn selection_reenables_tabs_and_disabled_actions_preserve_identity() {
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
        for id in ["open", "missing"] {
            st.selected_part_id = id.into();
            for route in ROUTES {
                assert!(!st.select_process_tab(route));
                assert_eq!(
                    (&st.selected_part_id[..], st.adapt_process),
                    (id, AdaptProcess::Fdm)
                );
            }
        }
        st.selected_part_id = "valid".into();
        assert!(st.process_availability().hint().is_empty());
        st.brief.draft_pool = Some(vec![ProcessKind::SlsMjf]);
        assert!(st.process_availability().allows(AdaptProcess::Fdm));
        st.adapt_scope = AdaptScopeMode::IndivisibleUnit;
        assert!(!st.select_process_tab(AdaptProcess::Cnc));
        st.adapt_scope = AdaptScopeMode::SinglePart;
        st.graph.as_mut().unwrap().units[0].locked_indivisible = true;
        assert!(st.process_availability().hint().contains("组内"));
        assert!(st
            .next_unit_process(&st.graph.as_ref().unwrap().units[0])
            .is_none());
        st.selected_part_id = "open".into();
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
        let mut options = ProcessAvailability::single(&a, &brief::Intent::default());
        let other = ProcessAvailability::single(&b, &brief::Intent::default());
        assert!(options.allows(AdaptProcess::Sla) && other.allows(AdaptProcess::Sla));
        options.include_member(&other);
        assert_eq!(options.reason(AdaptProcess::Sla), Some(Unavailable::Group));
        assert!(options.allows(AdaptProcess::Fdm));
    }
}
