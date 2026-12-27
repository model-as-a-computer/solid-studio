//! Source-bound acceptance for articulated assemblies. A profile is data
//! supplied with the design, never inferred from part names. Measurements
//! on the imported URDF are separate from claims about external hardware.
use super::{motion_joints, parse_robot, urdf_package::Report, world_frames};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use solid_domain::{fit_evidence::FitEvidence, MotionJoint, ProcessKind};
use std::{
    collections::{BTreeMap, HashSet},
    fs,
    path::Path,
};

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct Profile {
    pub schema: u32,
    pub version: u32,
    pub name: String,
    pub source_sha256: String,
    #[serde(default)]
    pub mount: Option<Mount>,
    #[serde(default)]
    pub protected_links: Vec<String>,
    #[serde(default)]
    pub arms: Vec<Arm>,
    #[serde(default)]
    pub full_extension: Option<Load>,
    #[serde(default)]
    pub purchases: Vec<Purchase>,
    #[serde(default)]
    pub required_reviews: Vec<String>,
}
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct Mount {
    pub pivots: [String; 2],
    pub span_mm: u32,
    pub tolerance_um: u32,
}
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct Arm {
    pub joints: Vec<String>,
    pub tool: String,
    pub min_travel_deg: u32,
    pub reference: String,
    #[serde(default)]
    pub min_reach_um: Option<u32>,
}
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct Load {
    pub min_payload_g: u32,
    pub max_deflection_um: u32,
}
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct Purchase {
    pub spec: String,
    pub quantity: u32,
    pub members: Vec<String>,
}

#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum Verdict {
    Passed,
    Failed,
    Unverified,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct Check {
    pub kind: String,
    pub target: String,
    pub status: Verdict,
    pub evidence: Value,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct Record {
    pub revision: Option<String>,
    pub profile: Profile,
    pub profile_sha256: String,
    pub checks: Vec<Check>,
    pub passed: bool,
    pub failed: usize,
    pub unverified: usize,
}

fn label(s: &str) -> bool {
    !s.trim().is_empty() && s.len() <= 300 && !s.chars().any(char::is_control)
}
fn distinct(ids: &[String]) -> bool {
    let mut seen = HashSet::new();
    ids.iter().all(|s| label(s) && seen.insert(s))
}
fn distance(p: [f64; 3], q: [f64; 3]) -> f64 {
    (0..3).map(|k| (p[k] - q[k]).powi(2)).sum::<f64>().sqrt()
}
fn mm(x: f64) -> f64 {
    (x * 1e6).round() / 1e6
}

pub fn is_robot(path: &Path) -> bool {
    path.is_file()
        && path
            .extension()
            .is_some_and(|e| e.eq_ignore_ascii_case("urdf") || e.eq_ignore_ascii_case("xml"))
}

impl Profile {
    pub fn read(path: &Path, source: &Path, sha: &str) -> Result<Self, String> {
        let read = || -> Result<Self, String> {
            if fs::metadata(path).map_err(|e| e.to_string())?.len() > 1024 * 1024 {
                return Err("验收配置过大".into());
            }
            let bytes = fs::read(path).map_err(|e| e.to_string())?;
            let profile: Self = serde_json::from_slice(&bytes).map_err(|e| e.to_string())?;
            profile.validate(source, sha)?;
            Ok(profile)
        };
        read().map_err(|e| format!("{} · {e}", path.display()))
    }

    /// Prefer a local design brief to the launcher's reference catalogue.
    /// A saved project instead restores its exact embedded profile.
    pub fn discover(source: &Path, sha: &str) -> Result<Option<Self>, String> {
        if !is_robot(source) {
            return Ok(None);
        }
        let sidecar = source.with_extension("criteria.json");
        if sidecar.try_exists().map_err(|e| e.to_string())? {
            return Self::read(&sidecar, source, sha).map(Some);
        }
        if let Some(folder) = std::env::var_os("SOLID_CRITERIA_DIR") {
            let profile = Path::new(&folder).join(format!("{sha}.json"));
            if profile.try_exists().map_err(|e| e.to_string())? {
                return Self::read(&profile, source, sha).map(Some);
            }
        }
        Ok(None)
    }
    pub fn digest(&self) -> String {
        format!(
            "{:x}",
            Sha256::digest(serde_json::to_vec(self).expect("integer criteria"))
        )
    }
    pub fn validate(&self, source: &Path, sha: &str) -> Result<(), String> {
        if !is_robot(source)
            || self.schema != 1
            || self.version == 0
            || !label(&self.name)
            || self.source_sha256 != sha
            || sha.len() != 64
            || !sha.bytes().all(|c| c.is_ascii_hexdigit())
        {
            return Err("验收版本或源模型摘要不匹配".into());
        }
        let robot = parse_robot(source).map_err(|e| e.to_string())?;
        let joints = robot
            .joints
            .iter()
            .map(|j| (j.name.as_str(), j))
            .collect::<BTreeMap<_, _>>();
        if joints.len() != robot.joints.len() || joints.contains_key("") {
            return Err("验收关节名称无效".into());
        }
        if self.mount.is_none()
            && self.protected_links.is_empty()
            && self.arms.is_empty()
            && self.purchases.is_empty()
            && self.required_reviews.is_empty()
        {
            return Err("验收条件为空".into());
        }
        if let Some(m) = &self.mount {
            if m.span_mm == 0
                || m.tolerance_um as u64 >= m.span_mm as u64 * 1000
                || !distinct(&m.pivots)
                || m.pivots.iter().any(|p| !joints.contains_key(p.as_str()))
            {
                return Err("安装位置或尺寸无效".into());
            }
        }
        if !distinct(&self.protected_links)
            || self
                .protected_links
                .iter()
                .any(|id| robot.link_visuals.get(id).is_none_or(Vec::is_empty))
        {
            return Err("保护范围含未知外观件".into());
        }
        let mut seen = HashSet::new();
        for arm in &self.arms {
            if arm.joints.is_empty()
                || arm.joints.len() > 32
                || !distinct(&arm.joints)
                || !label(&arm.reference)
                || arm.min_reach_um == Some(0)
                || !(1..=360).contains(&arm.min_travel_deg)
                || !seen.insert(arm.tool.as_str())
            {
                return Err("运动链验收参数无效".into());
            }
            // Require a serial chain in base-to-tip order. Fixed joints
            // between declared moving joints do not add a degree of freedom.
            let mut joint = *joints.get(arm.tool.as_str()).ok_or("未知工具关节")?;
            if joint.kind != "fixed" {
                return Err("工具坐标系需固定至末端".into());
            }
            let mut remaining = robot.joints.len();
            for name in arm.joints.iter().rev() {
                loop {
                    remaining = remaining.checked_sub(1).ok_or("运动链存在环")?;
                    joint = robot
                        .joints
                        .iter()
                        .find(|j| j.child == joint.parent)
                        .ok_or("运动链不连续")?;
                    if joint.kind != "fixed" {
                        break;
                    }
                }
                if joint.name != *name || !matches!(joint.kind.as_str(), "revolute" | "continuous") {
                    return Err(format!("运动链关节或顺序不符 · {name}"));
                }
            }
        }
        if self
            .full_extension
            .as_ref()
            .is_some_and(|l| self.arms.is_empty() || l.min_payload_g == 0 || l.max_deflection_um == 0)
        {
            return Err("满伸展载荷或挠度条件无效".into());
        }
        let mut parts = HashSet::new();
        for (link, v) in &robot.link_visuals {
            for i in 1..=v.len() {
                parts.insert(if v.len() == 1 {
                    link.clone()
                } else {
                    format!("{link}_v{i}")
                });
            }
        }
        let mut bound = HashSet::new();
        let mut specs = HashSet::new();
        for p in &self.purchases {
            if !label(&p.spec)
                || !specs.insert(&p.spec)
                || p.quantity == 0
                || p.members
                    .iter()
                    .any(|id| !parts.contains(id) || !bound.insert(id))
            {
                return Err(format!("采购规格、数量或部件引用无效 · {}", p.spec));
            }
        }
        if !distinct(&self.required_reviews) {
            return Err("重复或无效的外部验收条件".into());
        }
        Ok(())
    }
}

/// Product of rotations about space-fixed joint lines, applied distal to
/// proximal. Every candidate stays within the URDF stops. A feasible
/// kinematic example and the sum of link lengths bracket radial reach.
/// Neither number establishes clearance or an exact global maximum.
fn tip(joints: &[&MotionJoint], tool: [f64; 3], q: &[f64]) -> [f64; 3] {
    joints
        .iter()
        .zip(q)
        .rev()
        .fold(tool, |p, (j, &a)| j.transform(p, a))
}

fn reach(joints: &[&MotionJoint], tool: [f64; 3]) -> (Vec<f64>, [f64; 3], f64, f64) {
    let base = joints[0].pivot_mm;
    let upper = distance(joints.last().unwrap().pivot_mm, tool)
        + joints
            .windows(2)
            .map(|v| distance(v[0].pivot_mm, v[1].pivot_mm))
            .sum::<f64>();
    let length = |q: &[f64]| distance(base, tip(joints, tool, q));
    let mut best = vec![0.; joints.len()];
    // With all other axes fixed, squared radius is a sinusoid in
    // this joint. Evaluate its stationary maximum and the endpoints.
    for seed in 0..9 {
        let mut q = best.clone();
        if seed > 0 {
            for (i, j) in joints.iter().enumerate() {
                q[i] = j.lower + ((seed * (2 * i + 3)) % 11) as f64 / 10. * (j.upper - j.lower);
            }
        }
        for _ in 0..48 {
            let prev = length(&q);
            for (i, j) in joints.iter().enumerate().rev() {
                let start = q[i];
                let mut score = |a: f64| {
                    q[i] = a;
                    length(&q).powi(2)
                };
                let x = score(0.) - score(std::f64::consts::PI);
                let y = score(std::f64::consts::FRAC_PI_2) - score(-std::f64::consts::FRAC_PI_2);
                let phase = y.atan2(x);
                let first =
                    phase + std::f64::consts::TAU * ((j.lower - phase) / std::f64::consts::TAU).ceil();
                let mut value = start;
                let mut peak = score(value);
                for a in [j.lower, j.upper, first] {
                    if !(j.lower..=j.upper).contains(&a) {
                        continue;
                    }
                    let trial = score(a);
                    if trial > peak + 1e-9 {
                        peak = trial;
                        value = a;
                    }
                }
                q[i] = value;
            }
            if length(&q) - prev < 1e-8 {
                break;
            }
        }
        if length(&q) > length(&best) {
            best = q;
        }
    }
    // Round toward the validated zero configuration so that a pose at a
    // hard stop remains inside the bounds when replayed from the file.
    for a in &mut best {
        *a = (*a * 1e9).trunc() / 1e9;
    }
    let at = tip(joints, tool, &best);
    (best, at, distance(base, at), upper)
}

fn truth(ok: bool) -> Verdict {
    if ok {
        Verdict::Passed
    } else {
        Verdict::Failed
    }
}

impl Profile {
    /// All thresholds come from the saved, source-bound profile. Deliberately
    /// carry external or missing evidence forward as unverified.
    pub fn evaluate(&self, source: &Path, report: &Report, fit: &FitEvidence) -> Result<Record, String> {
        use Verdict::{Failed, Passed, Unverified};
        self.validate(source, &fit.source_sha256)?;
        let robot = parse_robot(source).map_err(|e| e.to_string())?;
        let (_, frames) =
            world_frames(&robot.link_order, &robot.link_visuals, &robot.joints).map_err(|e| e.to_string())?;
        let motion = motion_joints(source).map_err(|e| e.to_string())?;
        let positions = robot
            .joints
            .iter()
            .map(|j| {
                (
                    j.name.clone(),
                    frames[&j.child].transform_point([0.; 3]).map(|x| x * 1000.),
                )
            })
            .collect::<BTreeMap<_, _>>();
        if positions.len() != report.joint_positions_mm.len()
            || positions.iter().any(|(id, p)| {
                report
                    .joint_positions_mm
                    .get(id)
                    .is_none_or(|q| distance(*q, *p) > 1e-6)
            })
        {
            return Err("验收报告的关节中心与源模型不符".into());
        }
        let mut checks = Vec::new();
        let mut check = |kind: &str, target: &str, status: Verdict, evidence: Value| {
            checks.push(Check {
                kind: kind.into(),
                target: target.into(),
                status,
                evidence,
            })
        };
        if let Some(m) = &self.mount {
            let points = m.pivots.each_ref().map(|k| positions[k]);
            let span = distance(points[0], points[1]);
            check(
                "mount",
                "pivot_span",
                truth((span - m.span_mm as f64).abs() * 1000. <= m.tolerance_um as f64 + 1e-7),
                json!({"pivots":m.pivots,"required_mm":m.span_mm,"measured_mm":mm(span),
                "tolerance_um":m.tolerance_um,"positions_mm":points.map(|v|v.map(mm))}),
            );
        }
        for link in &self.protected_links {
            let mut compared = 0;
            let mut changed = Vec::new();
            for p in report.parts.iter().filter(|p| p.link == *link) {
                compared += 1;
                if p.revised {
                    changed.push(&p.id)
                }
            }
            let count = robot.link_visuals[link].len();
            let status = if count != compared {
                Unverified
            } else {
                truth(changed.is_empty())
            };
            check(
                "preserve_visual",
                link,
                status,
                json!({"baseline_visuals":count,
                "issued_visuals":compared,"changed":changed,"precision":"source CAD in f32 mm"}),
            );
        }
        for arm in &self.arms {
            let mut path = Vec::new();
            for name in &arm.joints {
                let Some(j) = motion.available.iter().find(|j| j.name == *name) else {
                    check(
                        "joint_sweep",
                        name,
                        Unverified,
                        json!({"required_deg":arm.min_travel_deg,"reason":"unresolved"}),
                    );
                    continue;
                };
                path.push(j);
                let actual = (j.upper - j.lower).to_degrees();
                let study = fit
                    .joint_tests
                    .iter()
                    .find(|s| s.joint.as_ref().is_some_and(|p| p.name == *name));
                let covered = study.filter(|s| {
                    s.joint.as_ref().is_some_and(|p| {
                        p.kind == j.kind
                            && p.child == j.child
                            && p.parent == j.parent
                            && p.members == j.members
                            && (p.lower - j.lower).abs() < 1e-8
                            && (p.upper - j.upper).abs() < 1e-8
                            && distance(p.axis, j.axis) < 1e-8
                            && distance(p.pivot_mm, j.pivot_mm) < 1e-6
                    }) && s.frame_count == 26
                        && s.frames_match()
                });
                let pass = covered.map(|s| s.both_paths_pass());
                let status = if actual + 1e-6 < arm.min_travel_deg as f64 || pass == Some(false) {
                    Failed
                } else if pass.is_none() || fit.untested.contains(name) {
                    Unverified
                } else {
                    Passed
                };
                check(
                    "joint_sweep",
                    name,
                    status,
                    json!({"required_deg":arm.min_travel_deg,"available_deg":mm(actual),
                    "nominal_and_deformed_clear":pass,"tested_poses":covered.map_or(0,|s|s.frame_count+s.intermediate_checks)}),
                );
            }
            if path.len() == arm.joints.len() {
                let start = positions[&arm.tool];
                let (q, at, example, upper) = reach(&path, start);
                let status = match arm.min_reach_um {
                    Some(required) if example * 1000. >= required as f64 => Passed,
                    Some(required) if upper * 1000. < required as f64 => Failed,
                    _ => Unverified,
                };
                check(
                    "kinematic_reach",
                    &arm.tool,
                    status,
                    json!({"reference":arm.reference,
                    "required_um":arm.min_reach_um,"base":arm.joints[0],"tool":arm.tool,"axes":arm.joints,
                    "zero_tool_mm":start.map(mm),"example_rad":q,
                    "example_tool_mm":at.map(mm),"example_radius_mm":mm(example),"upper_bound_mm":mm(upper),
                    "scope":"Pivot to tool in free space. Joint limits enforced. Collision and load excluded."}),
                );
            } else {
                check(
                    "kinematic_reach",
                    &arm.tool,
                    Unverified,
                    json!({"reference":arm.reference,"reason":"unresolved chain"}),
                );
            }
            if let Some(l) = &self.full_extension {
                // The generic disassembly drift at the model's rest pose and
                // the individual-member static fixture are different tests.
                check(
                    "loaded_extension",
                    &arm.tool,
                    Unverified,
                    json!({"required_g":l.min_payload_g,
                    "max_deflection_um":l.max_deflection_um,"generic_study_g":mm(fit.disassembly.load_kg*1000.),
                    "measured_loaded_deflection_mm":null,"reason":"No coupled full-extension load case"}),
                );
            }
        }
        for p in &self.purchases {
            let actual = p
                .members
                .iter()
                .filter(|id| {
                    fit.members
                        .get(id.as_str())
                        .is_some_and(|k| k == ProcessKind::StandardHardware.as_str())
                })
                .count();
            let status = if p.members.is_empty() {
                Unverified
            } else {
                truth(actual == p.members.len() && actual == p.quantity as usize)
            };
            check(
                "purchase",
                &p.spec,
                status,
                json!({"required":p.quantity,"assigned":actual,"members":p.members}),
            );
        }
        for item in &self.required_reviews {
            check(
                "external",
                item,
                Unverified,
                json!({"reason":"External review required"}),
            );
        }
        let failed = checks.iter().filter(|c| c.status == Failed).count();
        let unverified = checks.iter().filter(|c| c.status == Unverified).count();
        let passed = !checks.is_empty() && failed + unverified == 0;
        Ok(Record {
            revision: fit.revision.clone(),
            profile: self.clone(),
            profile_sha256: self.digest(),
            checks,
            passed,
            failed,
            unverified,
        })
    }
}
