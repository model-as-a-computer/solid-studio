//! Parse visual definitions and joints, then place link geometry in assembly coordinates.
use super::{
    get_attr, member_id, parse_stl_triangles, read_cad_geometry, source_sha256, IngestError, Mat4,
    RawPartMesh, Result,
};
use std::collections::{BTreeMap, HashMap};
use std::path::{Path, PathBuf};
use xml::{reader::XmlEvent as Event, EventReader as Reader};

pub mod criteria;
pub mod guide;
mod joints;
mod paths;
mod primitives;
pub mod recovery;
pub mod urdf_package;

pub use joints::motion_joints;
pub(crate) use paths::archived_absolute;
pub use paths::resolve_urdf_mesh_local;
use primitives::make_sphere_triangles;
pub use primitives::{make_box_triangles, make_cylinder_triangles};

#[derive(Debug, Clone)]
struct UrdfVisualSpec {
    origin_xyz: [f64; 3],
    origin_rpy: [f64; 3],
    mesh_filename: Option<String>,
    mesh_scale: [f64; 3],
    box_size: Option<[f64; 3]>,
    cyl_size: Option<(f64, f64)>,
    sphere_r: Option<f64>,
    material_name: Option<String>,
    inline_rgba: Option<[f32; 4]>,
}

impl Default for UrdfVisualSpec {
    fn default() -> Self {
        Self {
            origin_xyz: [0.0; 3],
            origin_rpy: [0.0; 3],
            mesh_filename: None,
            mesh_scale: [1.0, 1.0, 1.0],
            box_size: None,
            cyl_size: None,
            sphere_r: None,
            material_name: None,
            inline_rgba: None,
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
struct UrdfJointSpec {
    name: String,
    kind: String,
    axis: [f64; 3],
    limits: Option<(f64, f64)>,
    mimic: Option<recovery::Mimic>,
    parent: String,
    child: String,
    origin_xyz: [f64; 3],
    origin_rpy: [f64; 3],
}

struct Robot {
    robot_name: String,
    materials: HashMap<String, [f32; 4]>,
    link_order: Vec<String>,
    link_visuals: HashMap<String, Vec<UrdfVisualSpec>>,
    joints: Vec<UrdfJointSpec>,
}

fn parse_robot(urdf_path: &Path) -> Result<Robot> {
    let xml = std::fs::read_to_string(urdf_path).map_err(|e| IngestError::Io {
        path: urdf_path.display().to_string(),
        source: e,
    })?;

    let mut robot_name = String::new();
    let mut materials: HashMap<String, [f32; 4]> = HashMap::new();
    let mut link_order: Vec<String> = Vec::new();
    let mut link_visuals: HashMap<String, Vec<UrdfVisualSpec>> = HashMap::new();
    let mut joints: Vec<UrdfJointSpec> = Vec::new();

    let mut cur_top_mat: Option<String> = None;
    let mut cur_link: Option<String> = None;
    let mut in_visual = false;
    let mut cur_visual = UrdfVisualSpec::default();
    let mut cur_joint: Option<UrdfJointSpec> = None;

    let mut reader = Reader::from_str(&xml);
    loop {
        match reader.next() {
            Ok(Event::StartElement {
                name,
                attributes: ref e,
                ..
            }) => {
                let tag = name.local_name;
                match tag.as_str() {
                    "robot" => {
                        if let Some(n) = get_attr(e, "name") {
                            robot_name = n;
                        }
                    }
                    "material" => {
                        let mname = get_attr(e, "name");
                        if in_visual {
                            cur_visual.material_name = mname;
                        } else if cur_link.is_none() && cur_joint.is_none() {
                            cur_top_mat = mname;
                        }
                    }
                    "color" => {
                        if let Some(rgba_str) = get_attr(e, "rgba") {
                            let rgba = parse_rgba(&rgba_str);
                            if in_visual {
                                cur_visual.inline_rgba = Some(rgba);
                            } else if let Some(ref m) = cur_top_mat {
                                materials.insert(m.clone(), rgba);
                            }
                        }
                    }
                    "link" => {
                        if let Some(n) = get_attr(e, "name") {
                            if n.is_empty() || link_visuals.contains_key(&n) {
                                return Err(IngestError::MissingAsset(format!(
                                    "Duplicate or empty URDF link {n}"
                                )));
                            }
                            link_order.push(n.clone());
                            link_visuals.entry(n.clone()).or_default();
                            cur_link = Some(n);
                        }
                    }
                    "visual" if cur_link.is_some() => {
                        in_visual = true;
                        cur_visual = UrdfVisualSpec::default();
                    }
                    "joint" => {
                        cur_joint = Some(UrdfJointSpec {
                            name: get_attr(e, "name").unwrap_or_default(),
                            kind: get_attr(e, "type").unwrap_or_default(),
                            axis: [1., 0., 0.],
                            limits: None,
                            mimic: None,
                            parent: String::new(),
                            child: String::new(),
                            origin_xyz: [0.0; 3],
                            origin_rpy: [0.0; 3],
                        });
                    }
                    "axis" if cur_joint.is_some() => {
                        if let Some(xyz) = get_attr(e, "xyz") {
                            cur_joint.as_mut().unwrap().axis = parse_vec3(&xyz)?;
                        }
                    }
                    "limit" if cur_joint.is_some() => {
                        let number = |key: &str| {
                            get_attr(e, key)
                                .and_then(|v| v.parse::<f64>().ok())
                                .filter(|v| v.is_finite())
                        };
                        cur_joint.as_mut().unwrap().limits = number("lower").zip(number("upper"));
                    }
                    "mimic" if cur_joint.is_some() => {
                        let number = |key: &str, default: f64| {
                            get_attr(e, key)
                                .map_or(Some(default), |x| x.parse().ok())
                                .filter(|x| x.is_finite())
                        };
                        cur_joint.as_mut().unwrap().mimic = Some(recovery::Mimic {
                            joint: get_attr(e, "joint").unwrap_or_default(),
                            multiplier: number("multiplier", 1.),
                            offset: number("offset", 0.),
                        });
                    }
                    "origin" => {
                        let xyz = get_attr(e, "xyz")
                            .as_deref()
                            .map(parse_vec3)
                            .transpose()?
                            .unwrap_or([0.; 3]);
                        let rpy = get_attr(e, "rpy")
                            .as_deref()
                            .map(parse_vec3)
                            .transpose()?
                            .unwrap_or([0.; 3]);
                        if in_visual {
                            cur_visual.origin_xyz = xyz;
                            cur_visual.origin_rpy = rpy;
                        } else if let Some(ref mut j) = cur_joint {
                            j.origin_xyz = xyz;
                            j.origin_rpy = rpy;
                        }
                    }
                    "parent" => {
                        if let (Some(ref mut j), Some(l)) = (&mut cur_joint, get_attr(e, "link")) {
                            j.parent = l;
                        }
                    }
                    "child" => {
                        if let (Some(ref mut j), Some(l)) = (&mut cur_joint, get_attr(e, "link")) {
                            j.child = l;
                        }
                    }
                    "mesh" if in_visual => {
                        cur_visual.mesh_filename = get_attr(e, "filename");
                        if let Some(sc) = get_attr(e, "scale") {
                            cur_visual.mesh_scale = parse_vec3(&sc)?;
                        }
                    }
                    "box" if in_visual => {
                        if let Some(sz) = get_attr(e, "size") {
                            let dims = parse_vec3(&sz)?;
                            if dims.iter().any(|x| *x <= 0.) {
                                return Err(IngestError::MissingAsset("Invalid URDF box".into()));
                            }
                            cur_visual.box_size = Some(dims);
                        }
                    }
                    "cylinder" if in_visual => {
                        let r = positive_dimension(e, "radius")?;
                        let l = positive_dimension(e, "length")?;
                        cur_visual.cyl_size = Some((r, l));
                    }
                    "sphere" if in_visual => {
                        let r = positive_dimension(e, "radius")?;
                        cur_visual.sphere_r = Some(r);
                    }
                    _ => {}
                }
            }
            Ok(Event::EndElement { name }) => {
                let tag = name.local_name;
                match tag.as_str() {
                    "material" if !in_visual => cur_top_mat = None,
                    "visual" => {
                        if in_visual {
                            if let Some(ref lname) = cur_link {
                                if [
                                    cur_visual.mesh_filename.is_some(),
                                    cur_visual.box_size.is_some(),
                                    cur_visual.cyl_size.is_some(),
                                    cur_visual.sphere_r.is_some(),
                                ]
                                .iter()
                                .filter(|v| **v)
                                .count()
                                    != 1
                                {
                                    return Err(IngestError::MissingAsset(format!(
                                        "Expected one geometry in a visual for {lname}"
                                    )));
                                }
                                link_visuals
                                    .entry(lname.clone())
                                    .or_default()
                                    .push(cur_visual.clone());
                            }
                            in_visual = false;
                        }
                    }
                    "link" => {
                        cur_link = None;
                        in_visual = false;
                    }
                    "joint" => {
                        if let Some(j) = cur_joint.take() {
                            if j.parent.is_empty() || j.child.is_empty() {
                                return Err(IngestError::MissingAsset(
                                    "URDF joint needs parent and child links".into(),
                                ));
                            }
                            joints.push(j);
                        }
                    }
                    _ => {}
                }
            }
            Ok(Event::EndDocument) => break,
            Err(e) => {
                return Err(IngestError::Xml {
                    path: urdf_path.display().to_string(),
                    message: e.to_string(),
                });
            }
            _ => {}
        }
    }

    if cur_link.is_some() || in_visual || cur_joint.is_some() || link_order.is_empty() {
        return Err(IngestError::MissingAsset(
            "Incomplete URDF description".into(),
        ));
    }
    Ok(Robot {
        robot_name,
        materials,
        link_order,
        link_visuals,
        joints,
    })
}

fn world_frames(
    link_order: &[String],
    link_visuals: &HashMap<String, Vec<UrdfVisualSpec>>,
    joints: &[UrdfJointSpec],
) -> Result<(HashMap<String, String>, HashMap<String, Mat4>)> {
    // Build parent-child FK tree.
    let mut parent_of: HashMap<String, String> = HashMap::new();
    let mut children_of: HashMap<String, Vec<&UrdfJointSpec>> = HashMap::new();
    for j in joints {
        if !link_visuals.contains_key(&j.parent)
            || !link_visuals.contains_key(&j.child)
            || parent_of
                .insert(j.child.clone(), j.parent.clone())
                .is_some()
        {
            return Err(IngestError::MissingAsset(format!(
                "Invalid URDF joint {} -> {}",
                j.parent, j.child
            )));
        }
        children_of.entry(j.parent.clone()).or_default().push(j);
    }

    let mut world_tf: HashMap<String, Mat4> = HashMap::new();
    let mut stack: Vec<(String, Mat4)> = Vec::new();
    for link in link_order {
        if !parent_of.contains_key(link) {
            stack.push((link.clone(), Mat4::identity()));
        }
    }
    while let Some((link, tf)) = stack.pop() {
        world_tf.insert(link.clone(), tf);
        if let Some(ch) = children_of.get(&link) {
            for j in ch {
                let jtf = Mat4::from_xyz_rpy(j.origin_xyz, j.origin_rpy);
                stack.push((j.child.clone(), tf.mul(&jtf)));
            }
        }
    }

    if world_tf.len() != link_order.len() {
        return Err(IngestError::MissingAsset(
            "Cyclic or unresolved URDF joint".into(),
        ));
    }
    Ok((parent_of, world_tf))
}

pub(super) fn load_urdf_assembly(urdf_path: &Path) -> Result<(String, Vec<RawPartMesh>)> {
    let Robot {
        robot_name,
        materials,
        link_order,
        link_visuals,
        joints,
    } = parse_robot(urdf_path)?;
    let base_dir = urdf_path.parent().unwrap_or_else(|| Path::new("."));
    let (parent_of, world_tf) = world_frames(&link_order, &link_visuals, &joints)?;
    // URDF dimensions and origins are metres. Apply the declared mesh scale
    // before FK and convert world coordinates to millimetres exactly once.
    let mut raw_parts: Vec<RawPartMesh> = Vec::new();
    let mut missing_meshes: Vec<String> = Vec::new();

    for link in &link_order {
        let ltf = world_tf.get(link).copied().unwrap_or_else(Mat4::identity);
        let visuals = match link_visuals.get(link) {
            Some(v) if !v.is_empty() => v,
            _ => continue,
        };
        for (vi, vis) in visuals.iter().enumerate() {
            let vtf = ltf.mul(&Mat4::from_xyz_rpy(vis.origin_xyz, vis.origin_rpy));
            let rgba = vis
                .inline_rgba
                .or_else(|| {
                    vis.material_name
                        .as_ref()
                        .and_then(|m| materials.get(m).copied())
                })
                .unwrap_or([0.74, 0.77, 0.82, 1.0]);

            let (mut tris, src_path) = if let Some(ref fname) = vis.mesh_filename {
                let Some(resolved) = resolve_urdf_mesh_local(base_dir, fname) else {
                    missing_meshes.push(format!("link '{}' -> '{}'", link, fname));
                    continue;
                };
                if !resolved
                    .extension()
                    .is_some_and(|s| s.eq_ignore_ascii_case("stl"))
                {
                    return Err(IngestError::MissingAsset(format!(
                        "Unsupported mesh for link {link}: {fname} (STL required)"
                    )));
                }
                let bytes = std::fs::read(&resolved).map_err(|e| IngestError::Io {
                    path: resolved.display().to_string(),
                    source: e,
                })?;
                let mut t = parse_stl_triangles(&bytes)?;
                if vis.mesh_scale.iter().any(|x| !x.is_finite() || *x == 0.) {
                    return Err(IngestError::MissingAsset(format!(
                        "Invalid mesh scale for {link}"
                    )));
                }
                if vis.mesh_scale.iter().product::<f64>() < 0. {
                    for tri in &mut t {
                        tri.swap(1, 2);
                    }
                }
                for tri in &mut t {
                    for p in tri.iter_mut() {
                        p[0] *= vis.mesh_scale[0];
                        p[1] *= vis.mesh_scale[1];
                        p[2] *= vis.mesh_scale[2];
                    }
                }
                (t, resolved.display().to_string())
            } else if let Some(sz) = vis.box_size {
                (make_box_triangles(sz), urdf_path.display().to_string())
            } else if let Some((r, l)) = vis.cyl_size {
                (
                    make_cylinder_triangles(r, l, 20),
                    urdf_path.display().to_string(),
                )
            } else if let Some(r) = vis.sphere_r {
                (make_sphere_triangles(r), urdf_path.display().to_string())
            } else {
                return Err(IngestError::MissingAsset(format!(
                    "Invalid visual geometry on link {link}"
                )));
            };

            if tris.is_empty() {
                return Err(IngestError::MissingAsset(format!(
                    "Empty visual on link {link}"
                )));
            }
            for tri in &mut tris {
                for p in tri.iter_mut() {
                    *p = vtf.transform_point(*p).map(|x| x * 1000.);
                }
            }

            let part_id = if visuals.len() == 1 {
                link.clone()
            } else {
                format!("{}_v{}", link, vi + 1)
            };
            raw_parts.push(RawPartMesh {
                part_id: part_id.clone(),
                display_name: part_id,
                parent_id: parent_of.get(link).cloned(),
                source_mesh_path: src_path,
                rgba_material: rgba,
                triangles_mm: tris,
            });
        }
    }

    // P0-03: Fail loudly if ANY visual mesh referenced by the URDF is missing!
    if !missing_meshes.is_empty() {
        return Err(IngestError::MissingAsset(format!(
            "E_URDF_MISSING_MESH: URDF {} references {} missing visual mesh(es): {}",
            urdf_path.display(),
            missing_meshes.len(),
            missing_meshes.join(", ")
        )));
    }

    Ok((robot_name, raw_parts))
}

/// Resolve every visual reference locally. Keep the URDF URI in the
/// fingerprint so relocating the same complete package preserves its identity.
pub fn visual_files(path: &Path) -> Result<Vec<(String, PathBuf)>> {
    let robot = parse_robot(path)?;
    let dir = path.parent().unwrap_or_else(|| Path::new("."));
    let mut files = BTreeMap::new();
    if robot.link_visuals.values().all(|items| items.is_empty()) {
        return Err(IngestError::MissingAsset("No URDF visuals".into()));
    }
    for link in robot.link_order {
        for v in &robot.link_visuals[&link] {
            if let Some(name) = &v.mesh_filename {
                let file = resolve_urdf_mesh_local(dir, name)
                    .filter(|f| f.extension().is_some_and(|s| s.eq_ignore_ascii_case("stl")))
                    .ok_or_else(|| {
                        IngestError::MissingAsset(format!("E_URDF_MISSING_MESH: {link} -> {name}"))
                    })?;
                files.insert(name.clone(), file);
            }
        }
    }
    Ok(files.into_iter().collect())
}

/// File closure for portable projects. Collision proxies and texture
/// images affect the handoff even though they are not billable parts.
pub fn referenced_files(path: &Path) -> Result<Vec<(String, PathBuf)>> {
    let mut files: BTreeMap<_, _> = visual_files(path)?.into_iter().collect();
    let dir = path.parent().unwrap_or_else(|| Path::new("."));
    let xml = std::fs::read_to_string(path).map_err(|source| IngestError::Io {
        path: path.display().to_string(),
        source,
    })?;
    for e in Reader::from_str(&xml) {
        let Event::StartElement {
            name, attributes, ..
        } = e.map_err(|source| IngestError::Xml {
            path: path.display().to_string(),
            message: source.to_string(),
        })?
        else {
            continue;
        };
        let role = name.local_name.as_str();
        if !matches!(role, "mesh" | "texture") {
            continue;
        }
        let Some(uri) = get_attr(&attributes, "filename") else {
            if role == "texture" {
                continue;
            }
            return Err(IngestError::MissingAsset("Mesh without filename".into()));
        };
        if files.contains_key(&uri) {
            continue;
        }
        let file = resolve_urdf_mesh_local(dir, &uri).ok_or_else(|| {
            IngestError::MissingAsset(format!("E_URDF_MISSING_ASSET: {role} → {uri}"))
        })?;
        let ext = file
            .extension()
            .unwrap_or_default()
            .to_string_lossy()
            .to_ascii_lowercase();
        if !matches!(
            (role, ext.as_str()),
            ("mesh", "stl") | ("texture", "png" | "jpg" | "jpeg")
        ) {
            return Err(IngestError::MissingAsset(format!(
                "Unsupported URDF {role}: {uri}"
            )));
        }
        files.insert(uri, file);
    }
    Ok(files.into_iter().collect())
}

pub fn has_local_visuals(urdf: &Path) -> bool {
    referenced_files(urdf).is_ok()
}

fn parse_vec3(s: &str) -> Result<[f64; 3]> {
    let values = s
        .split_whitespace()
        .map(|s| s.parse::<f64>())
        .collect::<std::result::Result<Vec<_>, _>>();
    let values =
        values.map_err(|_| IngestError::MissingAsset(format!("Invalid URDF vector {s}")))?;
    if values.len() != 3 || values.iter().any(|v| !v.is_finite()) {
        return Err(IngestError::MissingAsset(format!(
            "Invalid URDF vector {s}"
        )));
    }
    Ok([values[0], values[1], values[2]])
}

fn positive_dimension(e: &[xml::attribute::OwnedAttribute], name: &str) -> Result<f64> {
    get_attr(e, name)
        .and_then(|s| s.parse::<f64>().ok())
        .filter(|x| x.is_finite() && *x > 0.)
        .ok_or_else(|| IngestError::MissingAsset(format!("Missing or invalid URDF {name}")))
}

fn parse_rgba(s: &str) -> [f32; 4] {
    let vals: Vec<f32> = s
        .split_whitespace()
        .filter_map(|x| x.parse::<f32>().ok())
        .collect();
    match vals.len() {
        4.. => [vals[0], vals[1], vals[2], vals[3]],
        3 => [vals[0], vals[1], vals[2], 1.0],
        _ => [0.75, 0.78, 0.84, 1.0],
    }
}

// Match the exact ID allocation of read_geometry_with_units, including
// collisions, translated names, and multiple visual elements per link.
fn visual_members(
    order: &[String],
    links: &HashMap<String, Vec<UrdfVisualSpec>>,
) -> HashMap<String, Vec<String>> {
    let mut ids = std::collections::HashSet::new();
    let mut out = HashMap::new();
    for link in order {
        let n = links[link].len();
        let names = (1..=n)
            .map(|i| {
                let raw = if n == 1 {
                    link.clone()
                } else {
                    format!("{link}_v{i}")
                };
                member_id(&raw, ids.len() + 1, &mut ids)
            })
            .collect();
        out.insert(link.clone(), names);
    }
    out
}
