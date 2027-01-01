//! Cost-independent constraints on assignment and approval. Browsing a process is read-only.
use super::*;
use solid_moldflow::{member, sla_slicer};

#[derive(Clone, Copy)]
pub struct AssignmentRules<'a> {
    pub pool: &'a [ProcessKind],
    pub pinned: &'a [String],
}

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
    Pinned,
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
            Self::Hardware => "当前已选外购",
            Self::Pinned => "已锁定当前工艺",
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
    pub(crate) blocked: [Option<Unavailable>; 5],
    sla: [bool; 3],
}

impl ProcessAvailability {
    pub(crate) fn none(reason: Unavailable) -> Self {
        Self {
            blocked: [Some(reason); 5],
            sla: [false; 3],
        }
    }

    pub(crate) fn single(p: &PartNode, pool: &[ProcessKind]) -> Self {
        Self::check_geometry(p, pool, false)
    }

    fn check_geometry(p: &PartNode, pool: &[ProcessKind], preview: bool) -> Self {
        let m = &p.metrics;
        if p.is_purchased() {
            return Self::none(Unavailable::Hardware);
        }
        let size = m.bbox_size_mm.map(f64::from);
        if (!preview && !m.printable_solid()) || size.iter().any(|v| !v.is_finite() || *v <= 0.) {
            return Self::none(Unavailable::Mesh);
        }
        // An older graph has no measured poses. The rotated bounding box
        // is a conservative upper bound until the member is reloaded.
        let sla = m.sla_fits.unwrap_or_else(|| {
            let corners = (0..8).map(|n| {
                std::array::from_fn(|i| {
                    if n & (1 << i) != 0 {
                        size[i] * 0.5
                    } else {
                        -size[i] * 0.5
                    }
                })
            });
            sla_slicer::supported_poses(corners, [0.; 3])
        });
        let blocked = ROUTES.map(|route| {
            let kind = route.to_process_kind();
            if !pool.contains(&kind) {
                return Some(Unavailable::Pool);
            }
            if (!preview || m.printable_solid()) && p.quote_for(kind).is_none() {
                return Some(Unavailable::Missing);
            }
            member::size_limit(m.bbox_size_mm, kind.into(), sla).map(|_| Unavailable::Size)
        });
        Self { blocked, sla }
    }

    pub(crate) fn apply_pin(&mut self, assigned: ProcessKind) {
        for (slot, route) in self.blocked.iter_mut().zip(ROUTES) {
            if route.to_process_kind() != assigned {
                slot.get_or_insert(Unavailable::Pinned);
            }
        }
    }

    pub(crate) fn include_member(&mut self, other: &Self) {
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
        if matches!(route, AdaptProcess::SheetMetal | AdaptProcess::VacuumCast) {
            return self.blocked[0].filter(|r| {
                matches!(
                    r,
                    Unavailable::Selection | Unavailable::Hardware | Unavailable::Mesh
                )
            });
        }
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

    #[cfg(test)]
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

impl AssignmentRules<'_> {
    pub fn check(&self, members: &[&PartNode], k: ProcessKind) -> Result<(), String> {
        self.check_routes(members, k, false)
    }

    // Preview skips only missing solid/quote checks on unresolved geometry.
    // Preserve the intersection of supported poses for indivisible units.
    pub(crate) fn check_routes(&self, members: &[&PartNode], k: ProcessKind, preview: bool) -> Result<(), String> {
        let first = *members.first().ok_or("没有选择制造成员")?;
        let mut routes = ProcessAvailability::check_geometry(first, self.pool, preview);
        for &p in members {
            if self.pinned.contains(&p.part_id) && k != p.assigned_process {
                return Err(format!("{} · 已锁定工艺", p.display_name));
            }
            if p.is_purchased() != (k == ProcessKind::StandardHardware) {
                return Err(format!("{} · 外购与自制需要单独确认", p.display_name));
            }
            if p.part_id != first.part_id {
                let peer = ProcessAvailability::check_geometry(p, self.pool, preview);
                if k != ProcessKind::StandardHardware {
                    if let Some(reason) = peer.reason(AdaptProcess::from_process_kind(k)) {
                        return Err(format!(
                            "{} ({}) · {} · {}",
                            p.display_name,
                            p.part_id,
                            k.short_tag(),
                            reason.reason()
                        ));
                    }
                }
                routes.include_member(&peer);
            }
        }
        if k != ProcessKind::StandardHardware {
            if let Some(reason) = routes.reason(AdaptProcess::from_process_kind(k)) {
                return Err(format!(
                    "{} · {} · {}",
                    first.display_name,
                    k.short_tag(),
                    reason.reason()
                ));
            }
        }
        Ok(())
    }
}
