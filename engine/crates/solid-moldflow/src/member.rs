//! A single material / load audit for allocation, optimization and delivery.
//! Each non-purchased member is checked against the specified static demand.
//! This is not an assembly contact or multi-body load distribution solve.
use crate::{
    mechanics::{Programs, Spec},
    structural_fea::compare_processes,
};
use serde_json::{json, Value};
use solid_domain::{AssemblyGraph, FeaLoadReport, PartNode, ProcessKind};
use std::{collections::BTreeMap, path::Path};

pub const MANUFACTURED: [ProcessKind; 5] = [
    ProcessKind::Fdm,
    ProcessKind::SlsMjf,
    ProcessKind::Sla,
    ProcessKind::Cnc,
    ProcessKind::Mold,
];
pub type Results = BTreeMap<ProcessKind, FeaLoadReport>;

// Allocation quotes the unchanged part with the default Ø6 setup.
// A different cutter or an R3 redesign needs an explicit Adapt operation.
// Cache exclusions per member for all points on both frontiers.
fn cnc_check(p: &PartNode) -> Result<(), String> {
    use solid_geometry::{
        dfm::{self, Method, Recipe},
        mill_access,
    };
    let mesh = solid_ingest::indexed_mesh::read_part_mm(p)?
        .into_iter()
        .map(|t| t.map(|p| p.map(|x| x as f32)))
        .collect::<Vec<_>>();
    let method = Method::FiveAxis;
    let (_, m) = dfm::manufacture(&mesh, Recipe::cnc(method))?;
    let narrow = m
        .cnc_features
        .as_ref()
        .ok_or("缺少机加特征报告")?
        .undersize(3.);
    if narrow > 0 {
        return Err(format!("Ø6 刀具 · {narrow} 处需小刀或清根"));
    }
    if !m.accessible() {
        return Err(format!("{} 面刀轴不可达", m.inaccessible_faces.len()));
    }
    let check = mill_access::survey(&mesh, method, 6.)?;
    if !check.passed() {
        return Err(check.description());
    }
    Ok(())
}

pub struct Study {
    cnc_blocks: BTreeMap<String, String>,
    sla_poses: BTreeMap<String, [bool; 3]>,
    pub rows: BTreeMap<String, Results>,
    pub errors: BTreeMap<String, String>,
    pub force: f64,
    pub target: f64,
}
impl Study {
    pub fn run(
        g: &AssemblyGraph,
        inputs: Option<&Programs>,
        force: f64,
        target: f64,
        all: bool,
    ) -> Result<Self, String> {
        if !(0.05..=50_000.).contains(&force) || !(1.0..=10.).contains(&target) {
            return Err("Invalid load or safety factor".into());
        }
        let mut rows = BTreeMap::new();
        let mut errors = BTreeMap::new();
        let default = Spec::default();
        let bodies = g.parts.iter().filter(|p| !p.is_purchased());
        if inputs.is_some_and(|map| {
            map.len() != bodies.clone().count()
                || bodies.clone().any(|p| !map.contains_key(&p.part_id))
        }) {
            return Err("Mechanical settings must match each manufactured part exactly".into());
        }
        for p in bodies {
            let spec = inputs.and_then(|m| m.get(&p.part_id)).unwrap_or(&default);
            let choices = if all {
                &MANUFACTURED[..]
            } else {
                std::slice::from_ref(&p.assigned_process)
            };
            let path = Path::new(&p.meshbin_path);
            let report = if p.metrics.is_watertight {
                compare_processes(path, &p.part_id, spec, force, target, choices)
            } else {
                Err("实体不封闭或法向不一致".into())
            };
            match report {
                Err(e) => {
                    errors.insert(p.part_id.clone(), e);
                }
                Ok(result) if result.is_empty() => {
                    errors.insert(p.part_id.clone(), "材料或工艺缺少力学参数".into());
                }
                Ok(result) => {
                    rows.insert(p.part_id.clone(), result);
                }
            }
        }
        let mut cnc_blocks = BTreeMap::new();
        if all {
            for p in g.parts.iter().filter(|p| !p.is_purchased()) {
                if let Err(e) = cnc_check(p) {
                    cnc_blocks.insert(p.part_id.clone(), e);
                }
            }
        }
        // A locked group has to share a single tilt. A union of
        // individually fitting presets would advertise impossible groups.
        let mut sla_poses: BTreeMap<_, _> = g
            .parts
            .iter()
            .filter(|p| !p.is_purchased() && (all || p.assigned_process == ProcessKind::Sla))
            .map(|p| (p.part_id.clone(), sla_fits(p)))
            .collect();
        for u in g.units.iter().filter(|u| u.locked_indivisible) {
            let mut common = [true; 3];
            for id in &u.part_ids {
                let fits = sla_poses.get(id).copied().unwrap_or([false; 3]);
                for i in 0..3 {
                    common[i] &= fits[i];
                }
            }
            for id in &u.part_ids {
                if let Some(fits) = sla_poses.get_mut(id) {
                    *fits = common;
                }
            }
        }
        Ok(Self {
            cnc_blocks,
            sla_poses,
            rows,
            errors,
            force,
            target,
        })
    }
    pub fn process_limit(&self, p: &PartNode, k: ProcessKind) -> Option<&str> {
        if k == ProcessKind::Cnc {
            return self.cnc_blocks.get(&p.part_id).map(String::as_str);
        }
        if k == ProcessKind::Sla {
            if let Some(poses) = self.sla_poses.get(&p.part_id) {
                return (!poses.contains(&true)).then_some(SLA_SIZE);
            }
        }
        build_limit(p, k)
    }
    pub fn get(&self, p: &PartNode, k: ProcessKind) -> Option<&FeaLoadReport> {
        self.rows.get(&p.part_id)?.get(&k)
    }
    pub fn status(&self, g: &AssemblyGraph) -> Value {
        let mut members = json!({});
        let mut pending = self.errors.clone();
        let mut risks = vec![];
        for p in &g.parts {
            if p.is_purchased() {
                continue;
            }
            let k = p.assigned_process;
            let Some(r) = self.get(p, k) else {
                pending
                    .entry(p.part_id.clone())
                    .or_insert_with(|| "缺少当前材料的结果".into());
                continue;
            };
            if r.verdict != "PASS" {
                risks.push(p.part_id.clone());
            }
            members[&p.part_id] = json!({"process":k.as_str(),"result":r});
        }
        let complete = pending.is_empty() && !self.rows.is_empty();
        json!({"load_n":self.force,"target_fos":self.target,"members":members,"errors":pending,
            "risks":risks,"complete":complete,"passed":complete && risks.is_empty(),
            "scope":"independent_member_static_load"})
    }
}

const SLA_SIZE: &str = "超出 SLA 成形范围，未找到适用的共同摆放角度";

fn sla_fits(p: &PartNode) -> [bool; 3] {
    poses(p, true).unwrap_or([false; 3])
}

fn poses(p: &PartNode, check_sla: bool) -> Result<[bool; 3], String> {
    let tris = solid_ingest::indexed_mesh::read_part_mm(p)?;
    if !check_sla {
        return Ok([false; 3]);
    }
    let m = &p.metrics;
    let center =
        std::array::from_fn(|i| (f64::from(m.bbox_min_mm[i]) + f64::from(m.bbox_max_mm[i])) * 0.5);
    Ok(crate::sla_slicer::supported_poses(
        tris.iter().flatten().copied(),
        center,
    ))
}

/// A single pass validates the same source meshes for all requested trials.
/// An assignment requests just one route. A study requests all five.
pub fn assignment_blocks(
    parts: &[&PartNode],
    kinds: &[ProcessKind],
) -> BTreeMap<ProcessKind, String> {
    let mut blocks = BTreeMap::new();
    if parts.is_empty() {
        return kinds
            .iter()
            .map(|&k| (k, "No members to assign".to_owned()))
            .collect();
    }
    let mut common = [true; 3];
    for p in parts {
        let m = &p.metrics;
        let checked = if m.printable_solid() {
            poses(p, kinds.contains(&ProcessKind::Sla))
        } else {
            Err("expected a closed solid".into())
        };
        let fits = match checked {
            Ok(fits) => fits,
            Err(error) => {
                for &k in kinds {
                    blocks
                        .entry(k)
                        .or_insert_with(|| format!("{}: {error}", p.part_id));
                }
                break;
            }
        };
        for (can, pose) in common.iter_mut().zip(fits) {
            *can &= pose;
        }
        for &kind in kinds {
            if blocks.contains_key(&kind) {
                continue;
            }
            let issue =
                if kind == ProcessKind::StandardHardware && !m.is_tiny_hardware {
                    Some("not a purchase candidate")
                } else if !p.options.iter().any(|q| {
                    q.process == kind && q.unit_cost_cny.is_finite() && q.unit_cost_cny > 0.
                }) {
                    Some("no price for this process")
                } else {
                    size_limit(m.bbox_size_mm, kind, common)
                };
            if let Some(reason) = issue {
                blocks.insert(kind, format!("{}: {reason}", p.part_id));
            }
        }
        if blocks.len() == kinds.len() {
            break;
        }
    }
    blocks
}

/// Validate the exact members of a proposed process change before editing
/// the graph. Every locked SLA member must fit in the same orientation.
pub fn check_assignment(parts: &[&PartNode], kind: ProcessKind) -> Result<(), String> {
    match assignment_blocks(parts, &[kind]).remove(&kind) {
        Some(reason) => Err(reason),
        None => Ok(()),
    }
}

pub fn build_limit(p: &PartNode, k: ProcessKind) -> Option<&'static str> {
    let poses = if k == ProcessKind::Sla {
        sla_fits(p)
    } else {
        [false; 3]
    };
    size_limit(p.metrics.bbox_size_mm, k, poses)
}

/// Full-scale bed and common-pose checks used by the desktop, CLI and MCP.
/// A successful size check says nothing about strength, venting or tool access.
pub fn size_limit(size: [f32; 3], k: ProcessKind, sla_poses: [bool; 3]) -> Option<&'static str> {
    match k {
        ProcessKind::Sla if !sla_poses.contains(&true) => Some(SLA_SIZE),
        ProcessKind::Fdm
            if size
                .iter()
                .any(|&v| f64::from(v) > solid_geometry::printing::FDM_EDGE_MM) =>
        {
            Some("超出 FDM 成形范围")
        }
        ProcessKind::SlsMjf
            if size
                .iter()
                .any(|v| f64::from(*v) > crate::powder::BED - 2. * crate::powder::GAP + 1e-7) =>
        {
            Some("超出粉箱净尺寸")
        }
        _ => None,
    }
}
