//! Non-destructive URDF recovery. Only the URDF and declared assets enter
//! this pass. Results are candidates, never released manufacturing data.
use super::{
    motion_joints, parse_robot, read_cad_geometry, source_sha256, urdf_package, world_frames, Mat4,
};
use serde::{Deserialize, Serialize};
use solid_geometry::brep_step::interfaces::{self, AxialFit, Band, Hardware};
use solid_geometry::{dfm, interop, registration, repair, Triangle};
use std::{collections::BTreeMap, fs, path::Path};

mod completion;
pub use completion::{evaluate_masked, Search, Transfer};
mod split;
mod structures;
pub use structures::Structure;
#[cfg(test)]
mod tests;
mod xml;

type Faces = Vec<[[f64; 3]; 3]>;
pub const ROBOT: &str = "recovered.urdf";

#[derive(Serialize, Deserialize)]
pub struct Report {
    pub source_sha256: String,
    pub recovered_sha256: String,
    pub review_only: bool,
    pub input_visuals: usize,
    pub input_triangles: usize,
    pub closed_candidates: usize,
    pub contacts: Vec<Contact>,
    #[serde(default)]
    pub axial_pairs: Vec<AxialPair>,
    #[serde(default)]
    pub misaligned: Vec<AxialPair>,
    #[serde(default)]
    pub completion: Search,
    #[serde(default)]
    pub structures: Vec<Structure>,
    pub max_coordinate_error_mm: f64,
    pub parts: Vec<Part>,
    pub links: Vec<Link>,
    pub joints: Vec<Joint>,
    pub motion: solid_domain::MotionCatalog,
    pub assembly_guide: super::guide::Plan,
}

#[derive(Serialize, Deserialize)]
pub struct Link {
    pub name: String,
    pub world_from_link_m: [[f64; 4]; 4],
    pub rigid_root: String,
    pub rigid_members: Vec<String>,
}

#[derive(Serialize, Deserialize)]
pub struct Joint {
    pub name: String,
    pub kind: String,
    pub parent: String,
    pub child: String,
    pub parent_from_child_zero_m: [[f64; 4]; 4],
    pub axis_local: [f64; 3],
    pub limits_si: Option<(f64, f64)>,
    pub mimic: Option<Mimic>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Mimic {
    pub joint: String,
    pub multiplier: Option<f64>,
    pub offset: Option<f64>,
}

#[derive(Serialize, Deserialize)]
pub struct Contact {
    pub a: String,
    pub b: String,
    pub same_link: bool,
    pub joint: Option<String>,
    pub triangles_zero_based: (usize, usize),
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub seat: Option<solid_geometry::measure::SeatWitness>,
}

#[derive(Serialize, Deserialize)]
pub struct AxialPair {
    pub both_closed: bool,
    pub shaft: String,
    pub bore: String,
    pub shaft_wall: Band,
    pub bore_wall: Band,
    pub alignment: AxialFit,
    pub same_link: bool,
    pub joint: Option<String>,
}

#[derive(Serialize, Deserialize)]
pub struct Part {
    pub id: String,
    pub link: String,
    pub source_visual: String,
    pub visual_no: usize,
    pub component: usize,
    pub file: String,
    pub link_from_part_m: [[f64; 4]; 4],
    pub flipped_faces: usize,
    pub unresolved_patches: usize,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub patch_sizes: Vec<usize>,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub residual_sha256: String,
    pub self_contact: Option<(usize, usize)>,
    pub small_detail: bool,
    pub repair_proposal: Option<Proposal>,
    pub repair_rejection: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub patch_trials: Vec<PatchTrial>,
    pub max_coordinate_error_mm: f64,
    pub closed_candidate: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub hardware: Option<Hardware>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub walls: Vec<Band>,
    pub volume_mm3: Option<f64>,
    pub topology: repair::MeshDefectReport,
}

impl Report {
    /// Place a local hypothesis with the same (scale-baked) frame as its
    /// observed fragment before passing it to the independent STEP index.
    pub fn place_local_mm(&self, target: &str, mesh: &mut [[[f64; 3]; 3]]) -> Result<(), String> {
        let part = self
            .parts
            .iter()
            .find(|p| p.id == target)
            .ok_or("缺少目标成员")?;
        let frame = part.world_frame(&self.links)?;
        for p in mesh.iter_mut().flatten() {
            *p = frame
                .transform_point(p.map(|x| x * 0.001))
                .map(|x| x * 1000.);
        }
        Ok(())
    }

    /// Reattach review annotations only. Never follow paths supplied by a manifest.
    pub fn read_for<'a>(
        robot: &Path,
        digest: &str,
        ids: impl Iterator<Item = &'a str>,
    ) -> Option<Self> {
        use std::io::Read;
        if robot.file_name()? != ROBOT || digest.is_empty() {
            return None;
        }
        let path = robot.parent()?.join("report.json");
        const MAX: u64 = 16 * 1024 * 1024;
        let meta = fs::symlink_metadata(&path).ok()?;
        if !meta.is_file() || meta.len() > MAX {
            return None;
        }
        let mut bytes = Vec::new();
        fs::File::open(path)
            .ok()?
            .take(MAX + 1)
            .read_to_end(&mut bytes)
            .ok()?;
        if bytes.len() as u64 != meta.len() {
            return None;
        }
        let report: Self = serde_json::from_slice(&bytes).ok()?;
        if !report.review_only
            || report.recovered_sha256 != digest
            || report.closed_candidates
                != report.parts.iter().filter(|p| p.closed_candidate).count()
            || report
                .parts
                .iter()
                .any(|p| p.small_detail && !p.closed_candidate)
        {
            return None;
        }
        let mut remaining = ids.collect::<std::collections::HashSet<_>>();
        if remaining.len() != report.parts.len()
            || !report.parts.iter().all(|p| remaining.remove(p.id.as_str()))
        {
            return None;
        }
        Some(report)
    }
}

impl Part {
    fn world_frame(&self, links: &[Link]) -> Result<Mat4, String> {
        let link = links
            .iter()
            .find(|l| l.name == self.link)
            .ok_or("缺少目标连杆")?;
        Ok(Mat4(link.world_from_link_m).mul(&Mat4(self.link_from_part_m)))
    }

    pub fn proposals(&self) -> usize {
        usize::from(self.repair_proposal.is_some())
            + self
                .patch_trials
                .iter()
                .filter(|t| t.proposal.is_some())
                .count()
    }

    pub fn status(&self) -> &'static str {
        if self.unresolved_patches > 0 {
            "残面"
        } else if self.self_contact.is_some() {
            "非邻面接触"
        } else if self.flipped_faces == self.topology.triangle_count {
            "内向壳待查"
        } else if !self.closed_candidate {
            "实体复检未通过"
        } else if self.small_detail {
            "微小闭壳"
        } else {
            "闭合候选"
        }
    }
}

#[derive(Serialize, Deserialize)]
pub struct Proposal {
    pub file: String,
    pub deviation: repair::SurfaceDeviation,
    pub triangles: usize,
}

#[derive(Serialize, Deserialize)]
pub struct PatchTrial {
    pub patch_no: usize,
    pub first_face_zero_based: usize,
    pub input_faces: usize,
    pub open_edges: usize,
    pub proposal: Option<Proposal>,
    pub rejection: Option<String>,
}

fn eligible(d: &repair::MeshDefectReport) -> bool {
    d.triangle_count >= 4 && (3..=12).contains(&d.open_edges) && d.non_manifold_edges == 0
}

/// Patch boundaries come from manifold adjacency before the unresolved
/// surfaces were bundled. Never sew across two such boundaries here.
fn try_patches(mesh: &[Triangle], sizes: &[usize], dest: &Path, index: usize) -> Vec<PatchTrial> {
    let mut trials = Vec::new();
    let mut end = 0usize;
    for (n, &input_faces) in sizes.iter().enumerate() {
        let start = end;
        end += input_faces;
        if input_faces < 4 {
            continue;
        }
        let patch = &mesh[start..end];
        let d = repair::diagnose_mesh(patch);
        if !eligible(&d) || d.shell_count != 1 {
            continue;
        }
        let patch_no = n + 1;
        let file = format!("proposals/body-{index:05}-patch-{patch_no:04}.stl");
        let (proposal, rejection) = match propose(patch, dest, file) {
            Ok(p) => (Some(p), None),
            Err(e) => (None, Some(e)),
        };
        trials.push(PatchTrial {
            patch_no,
            first_face_zero_based: start,
            input_faces,
            open_edges: d.open_edges,
            proposal,
            rejection,
        });
    }
    trials
}

// Small, isolated openings only. A separate proposal never replaces the
// measured partition or contributes to closed counts or registration.
fn propose(mesh: &[Triangle], dest: &Path, file: String) -> Result<Proposal, String> {
    let result = repair::repair_mesh(
        mesh,
        repair::RepairOptions {
            strategy: repair::RepairStrategy::Precision,
            max_hole_edges: 12,
            ..Default::default()
        },
    )?;
    let data = interop::export_stl_binary(&result.triangles, "Studio review | precision | mm", 1.)?;
    let stored = as_mesh(&crate::assembly::parse_stl_triangles(&data).map_err(err)?);
    let topology = repair::diagnose_mesh(&stored);
    if topology.shell_count != 1
        || checked_volume(&stored, &topology).is_none()
        || solid_geometry::measure::SurfaceIndex::new(&stored)?
            .non_incident_contact()
            .is_some()
    {
        return Err("精密修复未通过独立实体检查".into());
    }
    let deviation = repair::verify_surface_deviation(mesh, &stored, repair::DEFAULT_PRECISION_MM)?;
    fs::create_dir_all(dest.join("proposals")).map_err(err)?;
    fs::write(dest.join(&file), data).map_err(err)?;
    Ok(Proposal {
        file,
        deviation,
        triangles: stored.len(),
    })
}

fn as_mesh(mesh: &Faces) -> Vec<Triangle> {
    mesh.iter()
        .map(|t| t.map(|p| p.map(|v| v as f32)))
        .collect()
}

fn err(e: impl std::fmt::Display) -> String {
    e.to_string()
}

/// Reserve a fresh package. A failed or interrupted job cannot be mistaken
/// for a completed run. The manifest is published last.
pub fn recover(source: &Path, dest: &Path) -> Result<Report, String> {
    if !source
        .extension()
        .is_some_and(|e| e.eq_ignore_ascii_case("urdf") || e.eq_ignore_ascii_case("xml"))
    {
        return Err("请选择 URDF 装配".into());
    }
    let digest = source_sha256(source).map_err(err)?;
    let model = parse_robot(source).map_err(err)?;
    let (_, frames) =
        world_frames(&model.link_order, &model.link_visuals, &model.joints).map_err(err)?;
    let mut names = std::collections::HashSet::new();
    if model
        .joints
        .iter()
        .any(|j| j.name.is_empty() || !names.insert(&j.name))
    {
        return Err("URDF 关节名称缺失或重复".into());
    }
    let dependencies: BTreeMap<_, _> = model.joints.iter().map(|j| (&j.name, &j.mimic)).collect();
    for joint in &model.joints {
        let mut seen = std::collections::HashSet::new();
        let mut current = &joint.mimic;
        while let Some(m) = current {
            if m.multiplier.is_none() || m.offset.is_none() || !seen.insert(&m.joint) {
                return Err(format!("Invalid URDF mimic chain for {}", joint.name));
            }
            current = dependencies
                .get(&m.joint)
                .ok_or("Unresolved URDF mimic joint")?;
        }
    }
    let (_, _, input) = read_cad_geometry(source, dest).map_err(err)?;
    if input.is_empty() {
        return Err("URDF 缺少可恢复的几何".into());
    }
    if let Some(parent) = dest.parent() {
        fs::create_dir_all(parent).map_err(err)?;
    }
    fs::create_dir(dest).map_err(err)?;
    fs::create_dir(dest.join("assets")).map_err(err)?;
    let input_visuals = input.len();
    let input_triangles = input.iter().map(|p| p.triangles_mm.len()).sum::<usize>();
    let mut input = input.into_iter();
    let mut parts = Vec::new();
    let mut originals = Vec::new();
    let mut visual_no = 0;
    for link in &model.link_order {
        for visual in &model.link_visuals[link] {
            visual_no += 1;
            let raw = input.next().ok_or("Missing visual")?;
            let local = Mat4::from_xyz_rpy(visual.origin_xyz, visual.origin_rpy);
            let frame = frames[link].mul(&local);
            for (i, piece) in split::split(raw.triangles_mm).into_iter().enumerate() {
                let mut component = piece.faces;
                let flipped_faces = crate::winding::orient_single_shell(&mut component);
                let file = format!("assets/body-{:05}.stl", parts.len() + 1);
                let mut body = component.clone();
                urdf_package::to_local(frame, &mut body);
                let mesh = as_mesh(&body);
                solid_geometry::bounds(&mesh)?;
                let topology = repair::diagnose_mesh(&mesh);
                let unresolved_patches = piece.patch_sizes.len();
                let index = parts.len() + 1;
                let patch_trials = if unresolved_patches > 1 {
                    try_patches(&mesh, &piece.patch_sizes, dest, index)
                } else {
                    Vec::new()
                };
                let (repair_proposal, repair_rejection) =
                    if unresolved_patches == 1 && eligible(&topology) {
                        match propose(&mesh, dest, format!("proposals/body-{index:05}.stl")) {
                            Ok(proposal) => (Some(proposal), None),
                            Err(reason) => (None, Some(reason)),
                        }
                    } else {
                        (None, None)
                    };
                let volume_mm3 = checked_volume(&mesh, &topology);
                let data =
                    interop::export_stl_binary(&mesh, "Solid Studio | URDF review | mm", 1.)?;
                fs::write(dest.join(&file), data).map_err(err)?;
                originals.push(component);
                parts.push(Part {
                    id: String::new(),
                    link: link.clone(),
                    source_visual: raw.part_id.clone(),
                    visual_no,
                    self_contact: None,
                    small_detail: false,
                    component: i + 1,
                    file,
                    link_from_part_m: local.0,
                    flipped_faces,
                    unresolved_patches,
                    patch_sizes: piece.patch_sizes,
                    residual_sha256: String::new(),
                    patch_trials,
                    max_coordinate_error_mm: 0.,
                    closed_candidate: false,
                    hardware: None,
                    walls: Vec::new(),
                    volume_mm3,
                    topology,
                    repair_proposal,
                    repair_rejection,
                });
            }
        }
    }
    if input.next().is_some() || originals.iter().map(Vec::len).sum::<usize>() != input_triangles {
        return Err("Unaccounted source facets".into());
    }
    xml::write(source, dest, &parts)?;
    let path = dest.join(ROBOT);
    let check = parse_robot(&path).map_err(err)?;
    if check.link_order != model.link_order || check.joints != model.joints {
        return Err("URDF joint graph changed".into());
    }
    let (_, _, reread) = read_cad_geometry(&path, dest).map_err(err)?;
    if reread.len() != parts.len() {
        return Err("URDF member count changed".into());
    }
    let mut max_coordinate_error_mm = 0f64;
    let mut by_visual = BTreeMap::<String, Vec<String>>::new();
    let mut by_link = BTreeMap::<String, Vec<String>>::new();
    let mut solids = Vec::new();
    let mut residuals = Vec::new();
    for ((part, original), loaded) in parts.iter_mut().zip(originals).zip(reread) {
        part.id = loaded.part_id.clone();
        part.max_coordinate_error_mm = round_trip_error(&original, &loaded.triangles_mm)
            .map_err(|e| format!("{} · {} · {e}", part.source_visual, part.id))?;
        max_coordinate_error_mm = max_coordinate_error_mm.max(part.max_coordinate_error_mm);
        let world = as_mesh(&loaded.triangles_mm);
        // Unattached inward shells may be voids inside a damaged outer
        // skin. Never promote a complete reversal to a separate solid.
        part.closed_candidate = part.unresolved_patches == 0
            && part.flipped_faces < part.topology.triangle_count
            && part.volume_mm3.is_some()
            && loaded.import_metrics().is_watertight
            && checked_volume(&world, &repair::diagnose_mesh(&world)).is_some();
        if part.closed_candidate {
            part.self_contact =
                solid_geometry::measure::SurfaceIndex::new(&world)?.non_incident_contact();
            part.closed_candidate = part.self_contact.is_none();
        }
        if part.flipped_faces < part.topology.triangle_count {
            part.walls = interfaces::measure_walls(&world, part.closed_candidate);
        }
        if !part.closed_candidate {
            part.volume_mm3 = None;
            if part.unresolved_patches != 0 || part.self_contact.is_some() {
                part.residual_sha256 = crate::indexed_mesh::mesh_digest(&loaded.triangles_mm);
            }
            if part.unresolved_patches != 0 {
                residuals.push((part.id.clone(), world));
            }
        } else {
            // A reporting filter only. Geometry and membership are unchanged.
            part.small_detail = part.volume_mm3.is_some_and(|v| v < 1.);
            part.hardware = interfaces::hardware(&world, part.volume_mm3.unwrap(), &part.walls);
            solids.push((
                part.id.clone(),
                part.link.clone(),
                solid_geometry::bounds(&world)?,
                world,
            ));
        }
        by_visual
            .entry(part.source_visual.clone())
            .or_default()
            .push(part.id.clone());
        by_link
            .entry(part.link.clone())
            .or_default()
            .push(part.id.clone());
    }
    let mut expected = motion_joints(source).map_err(err)?;
    for j in &mut expected.available {
        j.members = j
            .members
            .iter()
            .flat_map(|m| by_visual[m].iter().cloned())
            .collect();
    }
    let motion = motion_joints(&path).map_err(err)?;
    if motion != expected || digest != source_sha256(source).map_err(err)? {
        return Err("URDF source or moving members changed during recovery".into());
    }
    let assembly_guide = super::guide::Plan::read(&path, parts.iter().map(|p| p.id.clone()))?;
    let fixed: BTreeMap<_, _> = model
        .joints
        .iter()
        .filter(|j| j.kind == "fixed")
        .map(|j| (&j.child, &j.parent))
        .collect();
    let links: Vec<_> = model
        .link_order
        .iter()
        .map(|name| Link {
            rigid_root: {
                let mut parent = name;
                while let Some(next) = fixed.get(parent) {
                    parent = *next;
                }
                parent.clone()
            },
            name: name.clone(),
            world_from_link_m: frames[name].0,
            rigid_members: by_link.remove(name).unwrap_or_default(),
        })
        .collect();
    let joints: Vec<_> = model
        .joints
        .into_iter()
        .map(|j| Joint {
            name: j.name,
            kind: j.kind,
            parent: j.parent,
            child: j.child,
            axis_local: j.axis,
            parent_from_child_zero_m: Mat4::from_xyz_rpy(j.origin_xyz, j.origin_rpy).0,
            limits_si: j.limits,
            mimic: j.mimic,
        })
        .collect();
    let mut contacts = Vec::new();
    let (axial_pairs, misaligned) = infer_axial(&parts, &joints);
    let structures = structures::inspect(
        &parts,
        &links,
        &joints,
        &solids,
        &residuals,
        &axial_pairs,
        dest,
    )?;
    let completion = completion::search(
        &parts,
        &links,
        &joints,
        &solids,
        &residuals,
        &axial_pairs,
        dest,
    )?;
    for (i, (a, left, (lo, hi), mesh)) in solids.iter().enumerate() {
        let tree = solid_geometry::measure::SurfaceIndex::new(mesh)?;
        for (b, right, (min, max), other) in &solids[i + 1..] {
            if (0..3).any(|k| hi[k] + 1e-7 < min[k] || max[k] + 1e-7 < lo[k]) {
                continue;
            }
            let joint = joints.iter().find(|j| {
                (&j.parent == left && &j.child == right) || (&j.parent == right && &j.child == left)
            });
            if let Some(pair) = tree.contact(other) {
                contacts.push(Contact {
                    a: a.clone(),
                    b: b.clone(),
                    same_link: left == right,
                    joint: joint.map(|j| j.name.clone()),
                    triangles_zero_based: pair,
                    seat: tree.opposed_seat(other),
                });
            }
        }
    }
    if digest != source_sha256(source).map_err(err)? {
        return Err("Source changed before report publication".into());
    }
    let report = Report {
        source_sha256: digest,
        recovered_sha256: source_sha256(&path).map_err(err)?,
        review_only: true,
        input_visuals,
        input_triangles,
        max_coordinate_error_mm,
        closed_candidates: parts.iter().filter(|p| p.closed_candidate).count(),
        parts,
        links,
        joints,
        motion,
        contacts,
        axial_pairs,
        misaligned,
        completion,
        structures,
        assembly_guide,
    };
    fs::write(
        dest.join("report.partial"),
        serde_json::to_vec_pretty(&report).map_err(err)?,
    )
    .map_err(err)?;
    fs::rename(dest.join("report.partial"), dest.join("report.json")).map_err(err)?;
    Ok(report)
}

/// One side must be a verified closed candidate. Complete local surfaces
/// on unresolved parts remain explicitly provisional. Components of a
/// single residual bundle have no known identities and are never paired.
fn infer_axial(parts: &[Part], joints: &[Joint]) -> (Vec<AxialPair>, Vec<AxialPair>) {
    let mut pairs = Vec::new();
    let mut misaligned = Vec::new();
    let mut bores: Vec<_> = parts
        .iter()
        .flat_map(|p| p.walls.iter().filter(|b| b.bore).map(move |b| (p, b)))
        .collect();
    bores.sort_by(|a, b| a.1.diameter_mm.total_cmp(&b.1.diameter_mm));
    for shaft in parts {
        for x in shaft.walls.iter().filter(|x| !x.bore) {
            let start = bores.partition_point(|(_, b)| b.diameter_mm < x.diameter_mm - 0.15);
            for &(bore, y) in &bores[start..] {
                if y.diameter_mm > x.diameter_mm + 0.6 {
                    break;
                }
                if shaft.id == bore.id || (!shaft.closed_candidate && !bore.closed_candidate) {
                    continue;
                }
                let (out, alignment) = if let Some(a) = interfaces::axial_fit(x, y) {
                    (&mut pairs, a)
                } else if shaft.closed_candidate && bore.closed_candidate {
                    let Some(a) = interfaces::misalignment(x, y) else {
                        continue;
                    };
                    (&mut misaligned, a)
                } else {
                    continue;
                };
                let joint = joints.iter().find(|j| {
                    (j.parent == shaft.link && j.child == bore.link)
                        || (j.child == shaft.link && j.parent == bore.link)
                });
                out.push(AxialPair {
                    both_closed: shaft.closed_candidate && bore.closed_candidate,
                    shaft: shaft.id.clone(),
                    bore: bore.id.clone(),
                    shaft_wall: x.clone(),
                    bore_wall: y.clone(),
                    alignment,
                    same_link: shaft.link == bore.link,
                    joint: joint.map(|j| j.name.clone()),
                });
            }
        }
    }
    (pairs, misaligned)
}

fn round_trip_error(source: &Faces, output: &Faces) -> Result<f64, String> {
    // The importer may swap vertices 1 and 2 to fix winding. Match only
    // within the same facet, never to a nearest point on a different face.
    let mut ordered = output.clone();
    for (a, b) in source.iter().zip(&mut ordered) {
        let error = |i: usize| {
            (0..3)
                .map(|k| (a[1][k] - b[i][k]).abs())
                .fold(0f64, f64::max)
        };
        if error(2) < error(1) {
            b.swap(1, 2);
        }
    }
    urdf_package::max_error(source, &ordered)
}

fn checked_volume(mesh: &[Triangle], d: &repair::MeshDefectReport) -> Option<f64> {
    if !d.is_watertight
        || d.duplicate_triangles > 0
        || d.degenerate_triangles > 0
        || registration::inspect(mesh).ok()?.defects()
    {
        return None;
    }
    dfm::volume_mm3(mesh).ok()
}
