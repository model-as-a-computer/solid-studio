//! Portable robot handoff. Joint frames remain in metres and meshes use a
//! directory local to the URDF. Keep the designer's collision and inertia
//! models intact. A visual edit on such a link needs an explicit review.
use super::{get_attr, motion_joints, parse_robot, read_cad_geometry, referenced_files, world_frames, Mat4};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::fs;
use std::path::Path;
use xml::{attribute::OwnedAttribute, name::OwnedName, reader::XmlEvent as Event, EventReader, EventWriter};

type Faces = Vec<[[f64; 3]; 3]>;

#[derive(Debug, Serialize, Deserialize)]
pub struct Member {
    pub id: String,
    pub link: String,
    pub visual: usize,
    pub asset: Option<String>,
    pub revised: bool,
    pub triangles: usize,
    pub max_vertex_error_mm: f64,
}

#[derive(Debug, Serialize, Deserialize)]
pub struct Report {
    pub urdf: String,
    pub links: usize,
    pub joints: usize,
    pub collision_shapes: usize,
    pub inertial_links: usize,
    pub assets: BTreeMap<String, String>,
    pub parts: Vec<Member>,
    pub collision_review: Vec<String>,
    pub inertia_review: Vec<String>,
    pub joint_positions_mm: BTreeMap<String, [f64; 3]>,
    pub motion: solid_domain::MotionCatalog,
}

fn sha(path: &Path) -> Result<String, String> {
    crate::sha256_file(path)
        .map(|(_, id)| id)
        .map_err(|e| e.to_string())
}

pub(super) fn to_local(frame: Mat4, triangles: &mut Faces) {
    // R is an orthonormal rotation. The emitted, unscaled STL is mm.
    for p in triangles.iter_mut().flatten() {
        let offset = [0, 1, 2].map(|k| p[k] - 1000. * frame.0[k][3]);
        *p = std::array::from_fn(|k| (0..3).map(|i| frame.0[i][k] * offset[i]).sum());
    }
}

pub(super) fn max_error(a: &Faces, b: &Faces) -> Result<f64, String> {
    if a.is_empty() || a.len() != b.len() {
        return Err("URDF triangle count changed".into());
    }
    let mut peak = 0f64;
    for (s, t) in a.iter().flatten().flatten().zip(b.iter().flatten().flatten()) {
        let d = (s - t).abs();
        if !d.is_finite() || d > 0.0001 + 2. * f32::EPSILON as f64 * s.abs() {
            return Err(format!("URDF vertex moved by {d} mm"));
        }
        peak = peak.max(d);
    }
    Ok(peak)
}

#[derive(Default)]
pub(super) struct AssetStore {
    locations: HashMap<String, String>,
    files: BTreeMap<String, String>,
}
impl AssetStore {
    pub(super) fn reference(&mut self, source: &Path, uri: &str, dest: &Path) -> Result<String, String> {
        if let Some(name) = self.locations.get(uri) {
            return Ok(name.clone());
        }
        let digest = sha(source)?;
        let ext = source
            .extension()
            .unwrap_or_default()
            .to_string_lossy()
            .to_ascii_lowercase();
        let file = format!("assets/{}.{}", &digest[..24], ext);
        let path = dest.join(&file);
        if !self.files.contains_key(&file) {
            let data = fs::read(source).map_err(|e| e.to_string())?;
            match ext.as_str() {
                "stl" => {
                    let mesh = super::parse_stl_triangles(&data).map_err(|e| e.to_string())?;
                    if mesh.is_empty() || mesh.iter().flatten().flatten().any(|x| !x.is_finite()) {
                        return Err(format!("Invalid mesh {uri}"));
                    }
                }
                "jpg" | "jpeg" if data.starts_with(&[0xff, 0xd8, 0xff]) => {}
                "png" if data.starts_with(b"\x89PNG\r\n\x1a\n") => {}
                _ => return Err(format!("Unsupported or malformed URDF asset {uri}")),
            }
            fs::write(&path, data).map_err(|e| e.to_string())?;
            self.files.insert(file.clone(), digest.clone());
        }
        if sha(&path)? != digest {
            return Err("URDF asset digest changed".into());
        }
        self.locations.insert(uri.to_owned(), file.clone());
        Ok(file)
    }
}

/// The caller supplies the current world-space member mesh. Diffing against
/// the normalized source preserves original STL bytes, origins and declared
/// scale whenever only materials, settings or procurement changed.
pub fn export(
    source: &Path,
    dest: &Path,
    filename: &str,
    load: impl Fn(&str) -> Result<Faces, String>,
    write: impl Fn(&[[[f64; 3]; 3]], &Path) -> Result<(), String>,
) -> Result<Report, String> {
    if !filename.ends_with(".urdf") || Path::new(filename).components().count() != 1 {
        return Err("Invalid URDF name".into());
    }
    let source_digest = super::source_sha256(source).map_err(|e| e.to_string())?;
    let model = parse_robot(source).map_err(|e| e.to_string())?;
    let (_, frames) =
        world_frames(&model.link_order, &model.link_visuals, &model.joints).map_err(|e| e.to_string())?;
    let joint_positions_mm = model
        .joints
        .iter()
        .map(|j| {
            (
                j.name.clone(),
                frames[&j.child].transform_point([0.; 3]).map(|x| x * 1000.),
            )
        })
        .collect::<BTreeMap<_, _>>();
    if model.joints.len() != joint_positions_mm.len() || joint_positions_mm.contains_key("") {
        return Err("Every URDF joint needs a distinct name".into());
    }
    fs::create_dir_all(dest.join("assets")).map_err(|e| e.to_string())?;
    let mut assets = AssetStore::default();
    let uris: HashMap<_, _> = referenced_files(source)
        .map_err(|e| e.to_string())?
        .into_iter()
        .collect();
    let (_, _, input) = read_cad_geometry(source, dest).map_err(|e| e.to_string())?;
    let mut members = Vec::with_capacity(input.len());
    let mut input = input.into_iter();
    for link in &model.link_order {
        for (i, visual) in model.link_visuals[link].iter().enumerate() {
            let original = input.next().ok_or("URDF visual order changed")?;
            let mut mesh = load(&original.part_id)?;
            let revised = mesh.len() != original.triangles_mm.len()
                || mesh
                    .iter()
                    .flatten()
                    .flatten()
                    .zip(original.triangles_mm.iter().flatten().flatten())
                    .any(|(&x, &y)| x as f32 != y as f32);
            let asset = if revised {
                let transform = frames[link].mul(&Mat4::from_xyz_rpy(visual.origin_xyz, visual.origin_rpy));
                to_local(transform, &mut mesh);
                let file = format!("assets/visual-{:04}.stl", members.len() + 1);
                let path = dest.join(&file);
                write(&mesh, &path)?;
                assets.files.insert(file.clone(), sha(&path)?);
                Some(file)
            } else {
                None
            };
            members.push(Member {
                id: original.part_id,
                link: link.clone(),
                visual: i + 1,
                asset,
                revised,
                triangles: mesh.len(),
                max_vertex_error_mm: 0.,
            });
        }
    }
    if input.next().is_some() {
        return Err("Unmapped URDF member".into());
    }
    let mut collision = BTreeSet::new();
    let mut inertia = BTreeSet::new();
    let mut shapes = 0;
    let mut link = String::new();
    let mut cur = None;
    let mut next = 0;
    let mut substitute = false;
    let mut output = Vec::new();
    {
        let mut writer = EventWriter::new(&mut output);
        let raw = fs::read_to_string(source).map_err(|e| e.to_string())?;
        for event in EventReader::from_str(&raw) {
            let mut e = event.map_err(|e| e.to_string())?;
            match &mut e {
                Event::StartElement { name, attributes, .. } => {
                    let tag = name.local_name.clone();
                    match tag.as_str() {
                        "link" => link = get_attr(attributes, "name").ok_or("Missing link name")?,
                        "collision" => {
                            shapes += 1;
                            collision.insert(link.clone());
                        }
                        "inertial" => {
                            inertia.insert(link.clone());
                        }
                        "visual" => {
                            if members.get(next).is_none_or(|m| m.link != link) {
                                return Err("Unmatched visual link".into());
                            }
                            cur = Some(next);
                            next += 1;
                        }
                        "mesh" | "box" | "sphere" | "cylinder" if cur.is_some_and(|i| members[i].revised) => {
                            let path = members[cur.unwrap()]
                                .asset
                                .as_deref()
                                .ok_or("Missing updated asset")?;
                            name.local_name = "mesh".into();
                            *attributes = vec![
                                OwnedAttribute::new(OwnedName::local("filename"), path),
                                OwnedAttribute::new(OwnedName::local("scale"), "0.001 0.001 0.001"),
                            ];
                            substitute = true;
                        }
                        "mesh" | "texture" => {
                            if let Some(attr) =
                                attributes.iter_mut().find(|a| a.name.local_name == "filename")
                            {
                                let file = uris.get(&attr.value).ok_or("Unresolved URDF asset")?;
                                attr.value = assets.reference(file, &attr.value, dest)?;
                                if tag == "mesh" {
                                    if let Some(index) = cur {
                                        members[index].asset = Some(attr.value.clone())
                                    }
                                }
                            }
                        }
                        _ => {}
                    }
                }
                Event::EndElement { name } => match name.local_name.as_str() {
                    "visual" => cur = None,
                    "link" => link.clear(),
                    "mesh" | "box" | "sphere" | "cylinder" if substitute => {
                        name.local_name = "mesh".into();
                        substitute = false;
                    }
                    _ => {}
                },
                _ => {}
            }
            if let Some(w) = e.as_writer_event() {
                writer.write(w).map_err(|e| e.to_string())?
            }
        }
    }
    let file = dest.join(filename);
    fs::write(&file, output).map_err(|e| e.to_string())?;
    let motion = motion_joints(source).map_err(|e| e.to_string())?;
    let reread = parse_robot(&file).map_err(|e| e.to_string())?;
    if reread.link_order != model.link_order
        || reread.joints != model.joints
        || motion != motion_joints(&file).map_err(|e| e.to_string())?
        || next != members.len()
        || source_digest != super::source_sha256(source).map_err(|e| e.to_string())?
    {
        return Err("URDF topology, joint motion or original input changed".into());
    }
    let refs = referenced_files(&file).map_err(|e| e.to_string())?;
    if refs.len() != assets.files.len()
        || refs
            .iter()
            .any(|(uri, path)| path != &dest.join(uri) || sha(path).ok().as_ref() != assets.files.get(uri))
    {
        return Err("URDF asset inventory changed".into());
    }
    let (_, _, reloaded) = read_cad_geometry(&file, dest).map_err(|e| e.to_string())?;
    if reloaded.len() != members.len() {
        return Err("URDF member count changed".into());
    }
    for (m, p) in members.iter_mut().zip(reloaded) {
        if m.id != p.part_id {
            return Err("URDF member identity changed".into());
        }
        m.max_vertex_error_mm = max_error(&load(&m.id)?, &p.triangles_mm)?;
    }
    let changed = members
        .iter()
        .filter(|m| m.revised)
        .map(|m| m.link.clone())
        .collect::<BTreeSet<_>>();
    Ok(Report {
        urdf: filename.into(),
        links: model.link_order.len(),
        joints: model.joints.len(),
        collision_shapes: shapes,
        inertial_links: inertia.len(),
        assets: assets.files,
        collision_review: changed.intersection(&collision).cloned().collect(),
        inertia_review: changed.intersection(&inertia).cloned().collect(),
        parts: members,
        joint_positions_mm,
        motion,
    })
}
