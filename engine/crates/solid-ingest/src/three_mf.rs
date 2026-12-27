//! Resolve the 3MF build graph. Geometry in resources is a definition, so an
//! unplaced object contributes no parts and two build items give two parts.
use super::{get_attr, Mat4, RawPartMesh};
use crate::{IngestError, Result};
use std::{collections::HashMap, io::Read, path::Path};
use xml::{attribute::OwnedAttribute, reader::XmlEvent as Event, EventReader as Reader};

const MAX_MODEL_BYTES: u64 = 128 * 1024 * 1024;
const MAX_ARCHIVE_BYTES: u64 = 256 * 1024 * 1024;
const MAX_INSTANCES: usize = 100_000;
const MAX_DEPTH: usize = 64;
const MAX_TRIANGLES: usize = 12_000_000;

fn bounded_xml(reader: impl Read, limit: u64) -> Result<String> {
    let mut data = String::new();
    reader
        .take(limit + 1)
        .read_to_string(&mut data)
        .map_err(invalid)?;
    if data.len() as u64 > limit {
        return Err(invalid("expanded XML exceeds the byte limit"));
    }
    if data.contains("<!DOCTYPE") {
        return Err(invalid("document types are not supported"));
    }
    Ok(data)
}

type Id = (String, u32);
struct Instance {
    id: Id,
    placement: Mat4,
}
#[derive(Default)]
struct Object {
    name: String,
    base_ref: Option<(u32, usize)>,
    face_properties: bool,
    vertices: Vec<[f64; 3]>,
    triangles: Vec<[usize; 3]>,
    components: Vec<Instance>,
}
#[derive(Default)]
struct Model {
    objects: HashMap<Id, Object>,
    base_materials: HashMap<Id, Vec<(String, String)>>,
    model_count: usize,
    explicit_mm: bool,
    build: Vec<Instance>,
}

fn invalid(msg: impl std::fmt::Display) -> IngestError {
    IngestError::MissingAsset(format!("Invalid 3MF: {msg}"))
}

fn number<T: std::str::FromStr>(e: &[OwnedAttribute], attr: &str) -> Result<T> {
    get_attr(e, attr)
        .and_then(|v| v.parse().ok())
        .ok_or_else(|| invalid(format!("missing or invalid {attr}")))
}

fn member(dir: &str, link: &str) -> Result<String> {
    if link.contains(':') || link.contains('\\') {
        return Err(invalid("external reference"));
    }
    let mut parts = if link.starts_with('/') || dir.is_empty() {
        vec![]
    } else {
        dir.split('/').collect::<Vec<_>>()
    };
    for s in link.split('/') {
        match s {
            "" | "." => (),
            ".." => {
                parts.pop().ok_or_else(|| invalid("model path"))?;
            }
            _ => parts.push(s),
        }
    }
    Ok(parts.join("/"))
}

fn determinant(mat: &Mat4) -> f64 {
    let [a, b, c, _] = mat.0;
    a[0] * (b[1] * c[2] - b[2] * c[1]) - a[1] * (b[0] * c[2] - b[2] * c[0])
        + a[2] * (b[0] * c[1] - b[1] * c[0])
}

fn instance(e: &[OwnedAttribute], file: &str, scale: f64) -> Result<Instance> {
    let mut placement = Mat4::identity();
    if let Some(s) = get_attr(e, "transform") {
        let a = s
            .split_whitespace()
            .map(|v| v.parse::<f64>().map_err(invalid))
            .collect::<Result<Vec<_>>>()?;
        if a.len() != 12 || a.iter().any(|x| !x.is_finite()) {
            return Err(invalid("object transform"));
        }
        // 3MF lists a row-vector affine 4x3. Mat4 uses column vectors.
        for i in 0..3 {
            placement.0[i] = [a[i], a[3 + i], a[6 + i], a[9 + i] * scale];
        }
        if determinant(&placement) == 0. {
            return Err(invalid("singular placement"));
        }
    }
    let mut model = file.to_owned();
    if let Some(value) = get_attr(e, "path") {
        let dir = file.rsplit_once('/').map(|(d, _)| d).unwrap_or("");
        model = member(dir, &value)?;
    }
    Ok(Instance {
        id: (model, number(e, "objectid")?),
        placement,
    })
}

fn parse_model(xml: &str, file: &str, root: bool, m: &mut Model) -> Result<()> {
    let mut reader = Reader::from_str(xml);
    let mut scale = 1.0;
    let mut current: Option<(u32, Object)> = None;
    let mut build = false;
    let mut material_id = None;
    loop {
        match reader.next().map_err(invalid)? {
            Event::StartElement {
                name,
                attributes: ref e,
                ..
            } => match name.local_name.as_bytes() {
                b"model" => {
                    m.model_count += 1;
                    m.explicit_mm = get_attr(e, "unit").as_deref() == Some("millimeter")
                        && name.namespace.as_deref()
                            == Some("http://schemas.microsoft.com/3dmanufacturing/core/2015/02");
                    scale = match get_attr(e, "unit")
                        .unwrap_or("millimeter".into())
                        .to_ascii_lowercase()
                        .as_str()
                    {
                        "micron" => 0.001,
                        "millimeter" => 1.,
                        "centimeter" => 10.,
                        "inch" => 25.4,
                        "foot" => 304.8,
                        "meter" => 1000.,
                        _ => return Err(invalid("unrecognized length unit")),
                    }
                }
                b"basematerials" => {
                    let id = number::<u32>(e, "id")?;
                    if material_id.is_some()
                        || m.base_materials
                            .insert((file.to_owned(), id), vec![])
                            .is_some()
                    {
                        return Err(invalid("duplicate base material resource"));
                    }
                    material_id = Some(id);
                }
                b"base" if material_id.is_some() => {
                    let group = m
                        .base_materials
                        .get_mut(&(file.to_owned(), material_id.unwrap()))
                        .ok_or_else(|| invalid("missing base group"))?;
                    group.push((
                        get_attr(e, "name").unwrap_or_default(),
                        get_attr(e, "displaycolor").unwrap_or_default(),
                    ));
                }
                b"object" => {
                    if current.is_some() {
                        return Err(invalid("nested object"));
                    }
                    let id = number(e, "id")?;
                    let name = get_attr(e, "name").unwrap_or_else(|| format!("Object {id}"));
                    if name.len() > 1024 || m.objects.len() >= MAX_INSTANCES {
                        return Err(invalid("excessive object resource"));
                    }
                    current = Some((
                        id,
                        Object {
                            name,
                            base_ref: get_attr(e, "pid")
                                .and_then(|v| v.parse().ok())
                                .zip(get_attr(e, "pindex").and_then(|v| v.parse().ok())),
                            ..Default::default()
                        },
                    ));
                }
                b"vertex" => {
                    let o = &mut current.as_mut().ok_or_else(|| invalid("unbound vertex"))?.1;
                    let xyz = [number::<f64>(e, "x")?, number(e, "y")?, number(e, "z")?];
                    if !xyz.iter().all(|v| v.is_finite()) {
                        return Err(invalid("nonfinite vertex"));
                    }
                    o.vertices.push(xyz.map(|x| x * scale));
                }
                b"triangle" => {
                    let o = &mut current
                        .as_mut()
                        .ok_or_else(|| invalid("unbound triangle"))?
                        .1;
                    let tri = [number(e, "v1")?, number(e, "v2")?, number(e, "v3")?];
                    if tri.iter().any(|i| *i >= o.vertices.len()) {
                        return Err(invalid("triangle index out of bounds"));
                    }
                    o.face_properties |= e
                        .iter()
                        .any(|a| matches!(a.name.local_name.as_str(), "pid" | "p1" | "p2" | "p3"));
                    o.triangles.push(tri);
                }
                b"component" => {
                    let o = &mut current
                        .as_mut()
                        .ok_or_else(|| invalid("unbound component"))?
                        .1;
                    if o.components.len() >= MAX_INSTANCES {
                        return Err(invalid("too many components"));
                    }
                    o.components.push(instance(e, file, scale)?);
                }
                b"build" => build = true,
                b"item" if root && build => {
                    if !matches!(
                        get_attr(e, "printable").as_deref(),
                        Some("0") | Some("false")
                    ) {
                        if m.build.len() >= MAX_INSTANCES {
                            return Err(invalid("too many placements"));
                        }
                        m.build.push(instance(e, file, scale)?);
                    }
                }
                _ => (),
            },
            Event::EndElement { name } => match name.local_name.as_bytes() {
                b"object" => {
                    let (id, o) = current.take().ok_or_else(|| invalid("unmatched object"))?;
                    if !o.triangles.is_empty() && !o.components.is_empty() {
                        return Err(invalid("mixed mesh and assembly"));
                    }
                    if m.objects.insert((file.to_owned(), id), o).is_some() {
                        return Err(invalid("duplicate object ID"));
                    }
                }
                b"basematerials" => material_id = None,
                b"build" => build = false,
                _ => (),
            },
            Event::EndDocument => break,
            _ => (),
        }
    }
    if current.is_some() || build {
        return Err(invalid("incomplete document"));
    }
    Ok(())
}

/// Preflight the expansion before allocating any world-space mesh. Memoizing
/// resource costs keeps repeated subassemblies linear in the input graph.
fn check_build(m: &Model) -> Result<()> {
    #[derive(Clone, Copy, Default)]
    struct Cost {
        nodes: usize,
        triangles: usize,
        depth: usize,
    }
    impl Cost {
        fn add(&mut self, child: Cost) -> Result<()> {
            self.nodes = self.nodes.saturating_add(child.nodes);
            self.triangles = self.triangles.saturating_add(child.triangles);
            self.depth = self.depth.max(child.depth + 1);
            if self.nodes > MAX_INSTANCES
                || self.triangles > MAX_TRIANGLES
                || self.depth > MAX_DEPTH
            {
                return Err(invalid(
                    "expanded build exceeds the instance, triangle or nesting limit",
                ));
            }
            Ok(())
        }
    }
    fn cost(
        m: &Model,
        id: &Id,
        memo: &mut HashMap<Id, Option<Cost>>,
        depth: usize,
    ) -> Result<Cost> {
        if depth >= MAX_DEPTH {
            return Err(invalid("component graph is too deep"));
        }
        if let Some(found) = memo.get(id) {
            return found.ok_or_else(|| invalid("cyclic component graph"));
        }
        let object = m
            .objects
            .get(id)
            .ok_or_else(|| invalid("unresolved component"))?;
        memo.insert(id.clone(), None);
        let mut c = Cost {
            nodes: 1,
            triangles: object.triangles.len(),
            depth: 0,
        };
        for child in &object.components {
            c.add(cost(m, &child.id, memo, depth + 1)?)?;
        }
        memo.insert(id.clone(), Some(c));
        Ok(c)
    }
    let mut memo = HashMap::new();
    let mut total = Cost::default();
    for item in &m.build {
        total.add(cost(m, &item.id, &mut memo, 0)?)?;
    }
    Ok(())
}

fn expand(m: &Model, path: &Path) -> Result<Vec<RawPartMesh>> {
    check_build(m)?;
    let mut out = Vec::new();
    let mut active = std::collections::HashSet::new();
    let mut stack = Vec::new();
    for (i, item) in m.build.iter().enumerate().rev() {
        stack.push((
            item,
            Mat4::identity(),
            format!("item_{}", i + 1),
            None,
            false,
        ))
    }
    let mut count = 0usize;
    while let Some((item, world, label, parent, leaving)) = stack.pop() {
        if leaving {
            active.remove(&item.id);
            continue;
        }
        if !active.insert(&item.id) {
            return Err(invalid("cyclic component graph"));
        }
        let o = m
            .objects
            .get(&item.id)
            .ok_or_else(|| invalid(format!("unresolved object {} in {}", item.id.1, item.id.0)))?;
        let world = world.mul(&item.placement);
        let id = format!("{label}_obj_{}", item.id.1);
        if !o.components.is_empty() {
            stack.push((item, world, String::new(), None, true));
            for (i, child) in o.components.iter().enumerate().rev() {
                stack.push((
                    child,
                    world,
                    format!("{label}_{}", i + 1),
                    Some(id.clone()),
                    false,
                ));
            }
        } else {
            if o.triangles.is_empty() {
                return Err(invalid("build item has no mesh"));
            }
            count = count
                .checked_add(o.triangles.len())
                .ok_or_else(|| invalid("triangle count overflow"))?;
            if count > MAX_TRIANGLES {
                return Err(invalid("expanded build exceeds 12 million triangles"));
            }
            let mirrored = determinant(&world) < 0.;
            let triangles_mm = o
                .triangles
                .iter()
                .map(|t| {
                    let mut tri = t.map(|i| world.transform_point(o.vertices[i]));
                    if mirrored {
                        tri.swap(1, 2);
                    }
                    tri
                })
                .collect();
            out.push(RawPartMesh {
                part_id: id,
                display_name: o.name.clone(),
                parent_id: parent,
                source_mesh_path: path.to_string_lossy().into_owned(),
                rgba_material: [0.76, 0.79, 0.84, 1.],
                triangles_mm,
            });
            active.remove(&item.id);
        }
    }
    if out.is_empty() {
        return Err(invalid(
            "no printable build items (machine-only archives cannot be imported as CAD)",
        ));
    }
    Ok(out)
}

pub(super) fn load_3mf_assembly(path: &Path, _stem: &str) -> Result<Vec<RawPartMesh>> {
    expand(&load_model(path)?, path)
}

fn load_model(path: &Path) -> Result<Model> {
    let file = std::fs::File::open(path).map_err(|source| IngestError::Io {
        path: path.display().to_string(),
        source,
    })?;
    let mut zip = zip::ZipArchive::new(file).map_err(invalid)?;
    if zip.len() > 8192 {
        return Err(invalid("too many archive entries"));
    }
    let mut remaining = MAX_ARCHIVE_BYTES;
    let mut root = "3D/3dmodel.model".to_owned();
    if let Ok(mut rels) = zip.by_name("_rels/.rels") {
        let xml = bounded_xml(&mut rels, 1 << 20)?;
        remaining -= xml.len() as u64;
        let mut reader = Reader::from_str(&xml);
        loop {
            match reader.next().map_err(invalid)? {
                Event::StartElement {
                    name,
                    attributes: ref e,
                    ..
                } if name.local_name == "Relationship" => {
                    if get_attr(e, "Type").is_some_and(|t| t.ends_with("/3dmodel")) {
                        root = member(
                            "",
                            &get_attr(e, "Target").ok_or_else(|| invalid("missing root model"))?,
                        )?;
                        break;
                    }
                }
                Event::EndDocument => break,
                _ => (),
            }
        }
    }
    let files = zip
        .file_names()
        .filter(|s| s.to_ascii_lowercase().ends_with(".model"))
        .map(str::to_owned)
        .collect::<Vec<_>>();
    if !files.contains(&root) {
        if files.len() == 1 && root == "3D/3dmodel.model" {
            root = files[0].clone();
        } else {
            return Err(invalid(format!("missing {root}")));
        }
    }
    let mut model = Model::default();
    for name in files {
        if name.len() > 1024 {
            return Err(invalid("oversized model path"));
        }
        let entry = zip.by_name(&name).map_err(invalid)?;
        let xml = bounded_xml(entry, remaining.min(MAX_MODEL_BYTES))?;
        remaining -= xml.len() as u64;
        parse_model(&xml, &name, name == root, &mut model)?;
    }
    Ok(model)
}

/// Explicit homogeneous object material and translation from a powder
/// build. Check this subset strictly without excluding more general models
/// (nested components, texture maps, rotations) from ordinary CAD import.
pub struct PowderObject {
    pub mesh: RawPartMesh,
    pub untransformed_mm: Vec<[[f64; 3]; 3]>,
    pub base_name: String,
    pub translation_mm: [f64; 3],
}

pub fn read_powder_objects(path: &Path) -> Result<Vec<PowderObject>> {
    let model = load_model(path)?;
    if model.model_count != 1
        || !model.explicit_mm
        || model.build.len() != model.objects.len()
        || model.base_materials.len() != 1
        || model.base_materials.values().any(|v| v.len() != 1)
    {
        return Err(invalid(
            "expected a single material, one millimetre model and all objects placed",
        ));
    }
    let mut placed = std::collections::HashSet::new();
    let mut details = vec![];
    for item in &model.build {
        let o = model
            .objects
            .get(&item.id)
            .ok_or_else(|| invalid("missing placed object"))?;
        if !placed.insert(item.id.clone()) || !o.components.is_empty() || o.face_properties {
            return Err(invalid(
                "expected one placement and one material per powder object",
            ));
        }
        let (pid, n) = o
            .base_ref
            .ok_or_else(|| invalid("missing object material"))?;
        let key = (item.id.0.clone(), pid);
        if model.objects.contains_key(&key) || pid == 0 || item.id.1 == 0 {
            return Err(invalid("invalid resource ID"));
        }
        let (grade, color) = model
            .base_materials
            .get(&key)
            .and_then(|v| v.get(n))
            .ok_or_else(|| invalid("unbound object material"))?;
        if grade.is_empty()
            || !color.starts_with('#')
            || !matches!(color.len(), 7 | 9)
            || !color[1..].bytes().all(|b| b.is_ascii_hexdigit())
        {
            return Err(invalid("invalid base material"));
        }
        let transform = item.placement.0;
        let identity = Mat4::identity().0;
        if (0..3).any(|k| transform[k][..3] != identity[k][..3]) {
            return Err(invalid("powder transformation must be pure translation"));
        }
        details.push((grade.clone(), std::array::from_fn(|k| transform[k][3])));
    }
    let geometry = expand(&model, path)?;
    if geometry.len() != details.len() {
        return Err(invalid("unexpected powder geometry count"));
    }
    Ok(geometry
        .into_iter()
        .zip(details)
        .zip(&model.build)
        .map(|((mesh, (base_name, translation_mm)), item)| {
            let object = &model.objects[&item.id];
            let untransformed_mm = object
                .triangles
                .iter()
                .map(|idx| idx.map(|i| object.vertices[i]))
                .collect();
            PowderObject {
                mesh,
                untransformed_mm,
                base_name,
                translation_mm,
            }
        })
        .collect())
}

#[cfg(test)]
mod tests {
    use super::*;
    const TRI: &str = r#"<object id="1" name="Part &amp; test"><mesh><vertices>
      <vertex x="0" y="0" z="0"/><vertex x="1" y="0" z="0"/><vertex x="0" y="1" z="0"/>
      </vertices><triangles><triangle v1="0" v2="1" v3="2"/></triangles></mesh></object>"#;
    #[test]
    fn nested_build_handles_instances_placements_and_units() {
        let mut m = Model::default();
        let xml = format!(
            r#"<model unit="inch"><resources>{TRI}
            <object id="2"><components><component objectid="1" transform="1 0 0 0 1 0 0 0 1 2 0 0"/></components></object>
            </resources><build><item objectid="2" transform="0 1 0 -1 0 0 0 0 1 1 3 0"/>
            <item objectid="1" transform="-1 0 0 0 1 0 0 0 1 0 0 0"/><item objectid="1" printable="false"/></build></model>"#
        );
        parse_model(&xml, "main", true, &mut m).unwrap();
        let parts = expand(&m, Path::new("case.3mf")).unwrap();
        assert_eq!(parts.len(), 2);
        assert_ne!(parts[0].part_id, parts[1].part_id);
        assert_eq!(parts[0].display_name, "Part & test");
        let p = parts[0].triangles_mm[0];
        assert!((p[0][1] - 127.).abs() < 1e-9 && (p[1][1] - 152.4).abs() < 1e-9);
        assert_eq!(parts[1].triangles_mm[0][2], [-25.4, 0., 0.]);
    }
    #[test]
    fn limited_xml_and_shared_graph_cost_are_checked_before_expanding() {
        assert_eq!(bounded_xml(&b"<x/>"[..], 4).unwrap(), "<x/>");
        assert!(bounded_xml(&b"<x/> "[..], 4).is_err());
        let mut m = Model::default();
        let mut xml = format!("<model><resources>{TRI}");
        for i in 2..=22 {
            let j = i - 1;
            xml.push_str(&format!(r#"<object id="{i}"><components><component objectid="{j}"/><component objectid="{j}"/></components></object>"#));
        }
        xml.push_str(r#"</resources><build><item objectid="22"/></build></model>"#);
        parse_model(&xml, "main", true, &mut m).unwrap();
        assert!(check_build(&m).is_err());
    }

    #[test]
    fn reject_cyclic_or_missing_geometry() {
        for id in [1, 2] {
            let mut m = Model::default();
            let xml = format!(
                r#"<model><resources><object id="1"><components><component objectid="{id}"/></components></object></resources><build><item objectid="1"/></build></model>"#
            );
            parse_model(&xml, "main", true, &mut m).unwrap();
            assert!(expand(&m, Path::new("case.3mf")).is_err());
        }
    }
}
