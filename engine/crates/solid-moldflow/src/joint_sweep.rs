//! A one-DOF inspection in the actual URDF coordinate frame. Each
//! descendant moves rigidly with its parent, all other joints are at zero.
//! Prove intervals by a bound on travel. An unresolved interval blocks
//! clearance even when every displayed pose happened to be clear.
use super::*;
use solid_domain::MotionJoint;
use std::collections::HashSet;

#[derive(Clone)]
struct Pose {
    coord: f64,
    gap: f64,
    pair: Option<[String; 2]>,
    hotspot: Option<[f64; 3]>,
    approximate: bool,
    penetrations: usize,
    unknown: usize,
}

impl Pose {
    fn new(coord: f64) -> Self {
        Self {
            coord,
            gap: f64::INFINITY,
            pair: None,
            hotspot: None,
            approximate: false,
            penetrations: 0,
            unknown: 0,
        }
    }
    fn record(&mut self, g: &AssemblyGraph, i: usize, j: usize, c: geometry::Contact) {
        if c.clearance < self.gap {
            self.gap = c.clearance;
            self.hotspot = Some(c.hotspot);
            self.approximate = c.approximate;
            self.pair = Some([g.parts[i].part_id.clone(), g.parts[j].part_id.clone()]);
        }
        self.penetrations += usize::from(c.clearance < -1e-7);
        self.unknown += usize::from(c.unresolved || (c.approximate && c.clearance >= 0.));
    }
    fn audit(&self, fixed: &Pose, i: usize, t: f64, phase: &str) -> ContactFrameAudit {
        let worst = if fixed.gap < self.gap { fixed } else { self };
        ContactFrameAudit {
            joint_coordinate: Some(self.coord),
            frame_index: i,
            phase: phase.into(),
            progress_ratio: t,
            min_clearance_mm: round3(worst.gap),
            pair: worst.pair.clone(),
            hotspot_mm: worst.hotspot,
            approximate: worst.approximate,
            worst_pair: worst
                .pair
                .as_ref()
                .map(|[a, b]| format!("{a} ↔ {b}"))
                .unwrap_or_default(),
            penetration_count: self.penetrations + fixed.penetrations,
            unresolved_pairs: self.unknown + fixed.unknown,
        }
    }
    fn blocked(&self) -> bool {
        self.unknown > 0 || self.gap <= 1e-7
    }
}

struct Sweep<'a> {
    g: &'a AssemblyGraph,
    meshes: &'a [TriMeshMm],
    bodies: Vec<geometry::Body<'a>>,
    joint: &'a MotionJoint,
    moving: Vec<bool>,
    speed: f64,
    extra: Vec<(f64, Pose)>,
    budget: usize,
}

impl<'a> Sweep<'a> {
    fn new(g: &'a AssemblyGraph, meshes: &'a [TriMeshMm], joint: &'a MotionJoint) -> Result<Self, String> {
        let ids = joint.members.iter().collect::<HashSet<_>>();
        let moving = g
            .parts
            .iter()
            .map(|p| ids.contains(&p.part_id))
            .collect::<Vec<_>>();
        if ids.is_empty() || ids.len() != moving.iter().filter(|b| **b).count() || ids.len() == g.parts.len()
        {
            return Err(
                "Joint has no fixed counterpart or its member list differs from the loaded assembly".into(),
            );
        }
        let mut speed = 0f64;
        let mut size = 0usize;
        for (i, m) in meshes.iter().enumerate() {
            if !moving[i] {
                continue;
            }
            size += m.tris.len();
            if joint.kind == "prismatic" {
                speed = 1.;
                continue;
            }
            for v in m.tris.iter().flatten() {
                let p: [f64; 3] = std::array::from_fn(|k| v[k] - joint.pivot_mm[k]);
                let axis = joint.axis;
                let projection = (0..3).map(|k| axis[k] * p[k]).sum::<f64>();
                let radius = (0..3)
                    .map(|k| (p[k] - axis[k] * projection).powi(2))
                    .sum::<f64>()
                    .sqrt();
                speed = speed.max(radius);
            }
        }
        Ok(Self {
            g,
            meshes,
            bodies: meshes.iter().map(geometry::Body::new).collect(),
            joint,
            moving,
            speed,
            extra: Vec::new(),
            budget: (3_000_000 / size.max(1)).clamp(10, 1024),
        })
    }

    fn unchanged(&self) -> Pose {
        let mut out = Pose::new(0.);
        for (i, a) in self.bodies.iter().enumerate() {
            for (j, b) in self.bodies.iter().enumerate().skip(i + 1) {
                if self.moving[i] == self.moving[j] {
                    let bound = geometry::lower_bound(a, b, [0.; 3], [0.; 3]);
                    if bound > 0. && bound > out.gap {
                        continue;
                    }
                    out.record(self.g, i, j, geometry::measure(a, b, [0.; 3], [0.; 3]));
                }
            }
        }
        out
    }

    fn sample(&self, coord: f64) -> Result<Pose, String> {
        let mut out = Pose::new(coord);
        for (i, mesh) in self.meshes.iter().enumerate() {
            if !self.moving[i] {
                continue;
            }
            let rotated;
            let model;
            let mut shift = [0.; 3];
            let a = if self.joint.kind == "prismatic" {
                shift = self.joint.axis.map(|x| x * coord);
                &self.bodies[i]
            } else if coord == 0. {
                &self.bodies[i]
            } else {
                rotated = TriMeshMm::from_tris(
                    mesh.tris
                        .iter()
                        .map(|tri| tri.map(|p| self.joint.transform(p, coord)))
                        .collect(),
                )?;
                model = geometry::Body::new(&rotated);
                &model
            };
            for (j, b) in self.bodies.iter().enumerate() {
                if self.moving[j] {
                    continue;
                }
                let bound = geometry::lower_bound(a, b, shift, [0.; 3]);
                if bound > 0. && bound > out.gap {
                    continue;
                }
                out.record(self.g, i, j, geometry::measure(a, b, shift, [0.; 3]));
            }
        }
        Ok(out)
    }

    fn interval(&mut self, a: &Pose, b: &Pose, t: f64, dt: f64) -> Result<Option<Hit>, String> {
        if a.blocked() {
            return Ok(Some(Hit::at(a, t)));
        }
        // Minimum separation is Lipschitz continuous before contact. The
        // sum of the endpoint clearances must be traversed to hit and leave.
        let bound = self.speed * (a.coord - b.coord).abs();
        if !b.blocked() && a.gap + b.gap > bound + 1e-7 {
            return Ok(None);
        }
        if bound < 1e-5 || self.extra.len() >= self.budget || dt < 1e-9 {
            return Ok(Some(if b.blocked() {
                Hit::at(b, t + dt)
            } else {
                Hit {
                    ratio: t,
                    pair: a.pair.clone(),
                    unresolved: true,
                }
            }));
        }
        let m = self.sample((a.coord + b.coord) * 0.5)?;
        self.extra.push((t + dt * 0.5, m.clone()));
        if let Some(hit) = self.interval(a, &m, t, dt * 0.5)? {
            return Ok(Some(hit));
        }
        self.interval(&m, b, t + dt * 0.5, dt * 0.5)
    }
}

struct Hit {
    ratio: f64,
    pair: Option<[String; 2]>,
    unresolved: bool,
}
impl Hit {
    fn at(p: &Pose, t: f64) -> Self {
        Self {
            ratio: t,
            pair: p.pair.clone(),
            unresolved: p.unknown > 0,
        }
    }
}

pub fn audit_joint(
    asm: &AssemblyGraph,
    source: &str,
    load: f64,
    n: usize,
    name: &str,
    measured: &drift::Measures,
) -> Result<AssemblyContactFitReport, String> {
    let meshes = load_assembly_meshes(asm)?;
    run(asm, source, load, n, name, measured, &meshes)
}

pub(super) fn run(
    asm: &AssemblyGraph,
    source: &str,
    load: f64,
    n: usize,
    name: &str,
    measured: &drift::Measures,
    meshes: &[TriMeshMm],
) -> Result<AssemblyContactFitReport, String> {
    let start = std::time::Instant::now();
    if !load.is_finite() || load < 0. || !(8..=48).contains(&n) {
        return Err("Invalid load or frame count".into());
    }
    let catalog =
        solid_ingest::assembly::motion_joints(Path::new(&asm.source_path)).map_err(|e| e.to_string())?;
    let joint =
        catalog.available.iter().find(|j| j.name == name).ok_or_else(|| {
            format!("No independently movable joint with verified travel limits named {name}")
        })?;
    let mut sweep = Sweep::new(asm, meshes, joint)?;
    let unchanged = sweep.unchanged();
    let mut hit = unchanged.blocked().then(|| Hit::at(&unchanged, 0.));
    let mut frames = Vec::new();
    let mut prev = None;
    let mut min = unchanged.gap;
    let last = n + 1;
    for i in 0..=last {
        let t = i as f64 / last as f64;
        let point = sweep.sample(joint.coordinate(i, last))?;
        if hit.is_none() {
            if let Some(a) = prev.as_ref() {
                let step = 1. / last as f64;
                hit = sweep.interval(a, &point, (i - 1) as f64 * step, step)?;
            } else if point.blocked() {
                hit = Some(Hit::at(&point, t));
            }
        }
        min = min.min(point.gap);
        frames.push(point.audit(&unchanged, i, t, if i == 0 { "assembled" } else { "joint_sweep" }));
        prev = Some(point);
    }
    sweep.extra.sort_by(|a, b| a.0.total_cmp(&b.0));
    let intermediate_poses = sweep
        .extra
        .iter()
        .map(|(t, p)| {
            min = min.min(p.gap);
            p.audit(&unchanged, (t * last as f64).floor() as usize, *t, "refined")
        })
        .collect::<Vec<_>>();
    let penetration = frames
        .iter()
        .chain(&intermediate_poses)
        .any(|f| f.penetration_count > 0);
    let every_frame = frames
        .iter()
        .all(|f| f.penetration_count == 0 && f.unresolved_pairs == 0);
    let path_unresolved = hit.as_ref().is_some_and(|h| h.unresolved)
        || frames
            .iter()
            .chain(&intermediate_poses)
            .any(|f| f.unresolved_pairs > 0);
    let clear = hit.is_none() && every_frame && min > 0.;
    let drift = drift::screen(asm, measured);
    let text = if clear {
        "区间无接触"
    } else if penetration {
        "检测到穿透"
    } else if path_unresolved {
        "路径待复核"
    } else {
        "检测到接触"
    };
    let summary = format!(
        "{name} · {} 帧 · {} 次加密检查 · {text} · 采样间隙 {min:.3} mm",
        frames.len(),
        sweep.extra.len()
    );
    Ok(AssemblyContactFitReport {
        manufactured: None,
        unmodeled_members: Vec::new(),
        motion_model: format!("urdf_{}", joint.kind),
        joint: Some(joint.clone()),
        intermediate_checks: sweep.extra.len(),
        intermediate_poses,
        joints: catalog.clone(),
        path_unresolved,
        translations_mm: Default::default(),
        continuous_path_clear: clear,
        first_contact_ratio: hit.as_ref().map(|h| h.ratio),
        first_contact_pair: hit.and_then(|h| h.pair),
        assembly_name: asm.assembly_name.clone(),
        source_path: source.into(),
        frame_count: frames.len(),
        min_clearance_mm: round3(min),
        every_frame_zero_penetration: every_frame,
        snap_windows: Vec::new(),
        snap_issues: Vec::new(),
        snap_fits: Vec::new(),
        mean_insertion_force_n: 0.,
        snap_comfort_pass: false,
        load_kg: load,
        coupled_tip_drift_mm: drift.value,
        drift_model: drift.scope.into(),
        drift_members: drift.path,
        missing_member_studies: drift.missing,
        member_displacements_mm: measured.clone(),
        tip_drift_limit_mm: 0.5,
        tip_drift_pass: drift.value.is_some_and(|v| v <= 0.5),
        frames,
        summary_zh: summary,
        solve_time_ms: start.elapsed().as_millis() as u64,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn full_travel_checks_thin_obstructions_between_frames() {
        let root = std::env::temp_dir().join(format!("joint-sweep-{}", std::process::id()));
        std::fs::create_dir_all(&root).unwrap();
        let path = root.join("travel.urdf");
        for (kind, axis, limit, origin, clear) in [
            (
                "revolute",
                "0 0 1",
                "1.5707963267948966",
                "0.06363961 0.06363961 0",
                false,
            ),
            ("revolute", "0 0 1", "1.5707963267948966", "0.073 0.073 0", true),
            ("prismatic", "0 1 0", "0.1", "0.08 0.05 0", false),
            ("prismatic", "0 1 0", "0.1", "0.12 0.05 0", true),
            ("continuous", "0 0 1", "0", "0.120 0 0", true),
        ] {
            std::fs::write(&path,format!("<robot name='sweep'>
            <link name='pin'><visual><origin xyz='{origin}'/><geometry><box size='0.0004 0.0004 0.012'/></geometry></visual></link>
            <link name='arm'><visual><origin xyz='0.05 0 0'/><geometry><box size='0.1 0.001 0.012'/></geometry></visual></link>
            <joint name='J1' type='{kind}'><parent link='pin'/><child link='arm'/>
            <axis xyz='{axis}'/><limit lower='0' upper='{limit}'/></joint></robot>")).unwrap();
            let g = solid_ingest::assembly::load_universal_assembly(&path, 200, &root, None)
                .unwrap()
                .assembly;
            let result = audit_joint(&g, "test", 1., 24, "J1", &Default::default()).unwrap();
            assert_eq!(result.frames.len(), 26);
            assert_eq!(result.frames[0].joint_coordinate, Some(0.));
            assert!(result.every_frame_zero_penetration, "{kind} {origin}");
            assert_eq!(result.continuous_path_clear, clear, "{kind} {origin} {result:?}");
            if !clear {
                assert!(result.intermediate_checks > 0);
                assert!(result
                    .intermediate_poses
                    .iter()
                    .any(|p| p.penetration_count > 0 && p.hotspot_mm.is_some()));
                assert!(result.min_clearance_mm < 0. && result.frames_match());
                let depth = if kind == "revolute" {
                    0.5 + 0.2 * 2f64.sqrt()
                } else {
                    0.7
                };
                assert!(
                    (result.min_clearance_mm + depth).abs() < 0.001,
                    "{kind} {}",
                    result.min_clearance_mm
                );
                let w = result
                    .intermediate_poses
                    .iter()
                    .find(|p| p.min_clearance_mm == result.min_clearance_mm)
                    .unwrap();
                assert!(!w.approximate && (w.progress_ratio - 0.5).abs() < 1e-6);
                if kind == "revolute" {
                    let [x, y, z] = w.hotspot_mm.unwrap();
                    assert!((x - 63.64).abs() < 0.21 && (y - 63.64).abs() < 0.21 && z.abs() < 6.);
                }
                assert!(
                    (0.48..0.5).contains(&result.first_contact_ratio.unwrap()),
                    "{result:?}"
                );
                assert_eq!(result.first_contact_pair, Some(["arm".into(), "pin".into()]));
            }
            assert!(audit_joint(&g, "test", 1., 24, "bad", &Default::default()).is_err());
        }
        std::fs::remove_dir_all(root).unwrap();
    }
}
