//! One tessellation protocol for Studio, CAD ingestion, drawings and Tool 50.
//! The converter returns one STL for each OCCT solid. A mesh is never promoted
//! to an editable STEP body without re-importing that precise subshape.
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::collections::{HashMap, HashSet};
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicU64, Ordering};

pub const DEFAULT_DEFLECTION: f64 = 0.35;

// Older OCCT helpers emit local code-page bytes in display labels. Only the
// label may be discarded (or reduced to a clean leading ASCII part code on
// multi-body assemblies). File paths, identities and all other JSON stay strict.
fn ascii_part_code(bytes: &[u8]) -> String {
    let mut token = String::new();
    for &b in bytes {
        if b.is_ascii_alphanumeric() || matches!(b, b'.' | b'-' | b'_') {
            token.push(b as char);
        } else if !token.is_empty() {
            break;
        }
    }
    if token.bytes().any(|b| b.is_ascii_alphabetic()) && token.bytes().any(|b| b.is_ascii_digit()) {
        token
    } else {
        String::new()
    }
}

fn display_label<'de, D: serde::Deserializer<'de>>(d: D) -> Result<String, D::Error> {
    struct Label;
    impl<'de> serde::de::Visitor<'de> for Label {
        type Value = String;
        fn expecting(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
            f.write_str("an OCCT display label")
        }
        fn visit_bytes<E: serde::de::Error>(self, bytes: &[u8]) -> Result<String, E> {
            match std::str::from_utf8(bytes) {
                Ok(s) => Ok(s.to_owned()),
                Err(_) => Ok(format!("\0{}", ascii_part_code(bytes))),
            }
        }
        fn visit_str<E: serde::de::Error>(self, s: &str) -> Result<String, E> {
            Ok(s.to_owned())
        }
    }
    d.deserialize_bytes(Label)
}

#[derive(Debug, Serialize, Deserialize, Clone)]
pub struct Body {
    pub part_id: String,
    #[serde(deserialize_with = "display_label")]
    pub name: String,
    pub solid_index: usize,
    pub face_count: usize,
    pub edge_count: usize,
    pub triangle_count: usize,
    pub volume_cm3: f64,
    pub bbox_min_mm: [f64; 3],
    pub bbox_max_mm: [f64; 3],
    pub dims_mm: [f64; 3],
    pub brep_valid: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub seam_correction_mm: Option<f64>,
    pub stl_path: String,
    #[serde(default)]
    pub brep_path: Option<String>,
    #[serde(default)]
    pub step_entity: Option<u64>,
    /// Assembly usages from the leaf to the root. A solid can have
    /// several occurrences with different positions in the same file.
    #[serde(default)]
    pub step_instance_path: Vec<u64>,
    /// Located kernel solid, used for files with no uniquely selectable
    /// product-definition record. Index is one-based within the source hash.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub native_occurrence: Option<usize>,
    #[serde(default)]
    mesh_sha256: String,
    #[serde(default)]
    pub brep_sha256: Option<String>,
}

impl Body {
    pub fn source(&self) -> &str {
        self.brep_path.as_deref().unwrap_or(&self.stl_path)
    }
}

#[derive(Debug, Serialize, Deserialize)]
pub struct Manifest {
    pub occt_version: String,
    pub deflection_mm: f64,
    pub part_count: usize,
    pub total_volume_cm3: f64,
    pub bbox_min_mm: [f64; 3],
    pub bbox_max_mm: [f64; 3],
    pub bbox_mm: [f64; 3],
    pub parts: Vec<Body>,
    #[serde(default)]
    pub input_path: String,
    #[serde(default)]
    pub out_dir: String,
    #[serde(default)]
    pub input_sha256: String,
    #[serde(default)]
    pub converter_sha256: String,
}

pub struct Tessellation {
    pub root: PathBuf,
    pub manifest: Manifest,
    pub cache_hit: bool,
}

fn err(e: impl std::fmt::Display) -> String {
    e.to_string()
}
fn sha(path: &Path) -> Result<String, String> {
    let mut hash = Sha256::new();
    let mut file = fs::File::open(path).map_err(|e| format!("{}: {e}", path.display()))?;
    std::io::copy(&mut file, &mut hash).map_err(err)?;
    Ok(format!("{:x}", hash.finalize()))
}

struct Key {
    root: PathBuf,
    input: PathBuf,
    source: String,
    converter: String,
    tolerance: f64,
}

fn key(bin: &Path, input: &Path, root: &Path, deflection: f64) -> Result<Key, String> {
    if !deflection.is_finite() || !(0.05..=5.).contains(&deflection) {
        return Err("STEP deflection must be between 0.05 and 5 mm".into());
    }
    let tolerance = (deflection * 10000.).round() / 10000.;
    let input = fs::canonicalize(input).map_err(err)?;
    let source = sha(&input)?;
    let mut exe = Sha256::new();
    exe.update(sha(bin)?);
    // A standalone wrapper can supply the native dynamic libraries.
    let native = bin.with_file_name("solid-occt-cli-real");
    if native.is_file() {
        exe.update(sha(&native)?);
    }
    if let Ok(runtime) = std::env::var("SOLID_OCCT_RUNTIME_ID") {
        exe.update(runtime);
    }
    let converter = format!("{:x}", exe.finalize());
    let id = format!(
        "step-v8/{}/{source}/{converter}/{tolerance:.4}",
        input.display()
    );
    let root = root.join(format!("{:x}", Sha256::digest(id.as_bytes())));
    Ok(Key {
        root,
        input,
        source,
        converter,
        tolerance,
    })
}

fn validate(m: &Manifest, deflection: f64) -> Result<(), String> {
    if m.occt_version.is_empty()
        || m.parts.is_empty()
        || m.parts.len() != m.part_count
        || (m.deflection_mm - deflection).abs() > 0.00005
    {
        return Err("Incompatible OCCT tessellation manifest".into());
    }
    let mut ids = HashSet::new();
    let mut files = HashSet::new();
    for (i, b) in m.parts.iter().enumerate() {
        if b.solid_index != i + 1
            || b.part_id.is_empty()
            || !ids.insert(&b.part_id)
            || !b
                .part_id
                .bytes()
                .all(|c| c.is_ascii_alphanumeric() || c == b'_' || c == b'-')
            || !files.insert(&b.stl_path)
            || b.triangle_count == 0
            || b.face_count == 0
            || b.volume_cm3 < 0.
            || (0..3).any(|a| {
                b.bbox_max_mm[a] < b.bbox_min_mm[a]
                    || (b.bbox_max_mm[a] - b.bbox_min_mm[a] - b.dims_mm[a]).abs() > 0.0002
            })
        {
            return Err(format!("Invalid OCCT solid {}", b.part_id));
        }
    }
    Ok(())
}

fn read_cached(k: &Key) -> Option<Tessellation> {
    let path = k.root.join("step_assembly.json");
    if sha(&path).ok()? != fs::read_to_string(k.root.join("manifest.sha256")).ok()? {
        return None;
    }
    let manifest: Manifest = serde_json::from_slice(&fs::read(&path).ok()?).ok()?;
    validate(&manifest, k.tolerance).ok()?;
    if manifest.input_sha256 != k.source
        || manifest.converter_sha256 != k.converter
        || Path::new(&manifest.input_path) != k.input
        || Path::new(&manifest.out_dir) != k.root
    {
        return None;
    }
    for b in &manifest.parts {
        let stl = Path::new(&b.stl_path);
        if stl.parent()? != k.root.join("stl") || sha(stl).ok()? != b.mesh_sha256 {
            return None;
        }
        match (&b.brep_path, &b.brep_sha256) {
            (Some(p), Some(digest))
                if Path::new(p).parent()? == k.root.join("bodies")
                    && sha(Path::new(p)).ok()? == *digest =>
            {
                ()
            }
            (None, None) => (),
            _ => return None,
        }
    }
    Some(Tessellation {
        root: k.root.clone(),
        manifest,
        cache_hit: true,
    })
}

pub fn cached(bin: &Path, input: &Path, root: &Path, deflection: f64) -> Option<Tessellation> {
    read_cached(&key(bin, input, root, deflection).ok()?)
}

fn decode_manifest(bytes: &[u8], input: &Path, tol: f64) -> Result<Manifest, String> {
    let mut m: Manifest = serde_json::from_slice(bytes).map_err(err)?;
    validate(&m, tol)?;
    let stem = input
        .file_stem()
        .and_then(|s| s.to_str())
        .filter(|s| !s.is_empty());
    for b in &mut m.parts {
        if let Some(code) = b.name.strip_prefix('\0') {
            b.name = if m.part_count == 1 {
                stem.or_else(|| (!code.is_empty()).then_some(code))
                    .unwrap_or(&b.part_id)
                    .to_owned()
            } else if !code.is_empty() {
                code.to_owned()
            } else {
                b.part_id.clone()
            };
        } else if b.name.trim().is_empty() {
            b.name = if m.part_count == 1 {
                stem.unwrap_or(&b.part_id).to_owned()
            } else {
                b.part_id.clone()
            };
        }
        b.seam_correction_mm = None;
    }
    Ok(m)
}

fn run(bin: &Path, input: &Path, dir: &Path, tol: f64) -> Result<Manifest, String> {
    fs::create_dir_all(dir).map_err(err)?;
    let out = Command::new(bin)
        .arg("tessellate")
        .arg(input)
        .arg(dir)
        .arg(format!("{tol:.4}"))
        .output()
        .map_err(|e| format!("{}: {e}", bin.display()))?;
    if !out.status.success() {
        return Err(format!(
            "OCCT tessellate {}: {}",
            out.status,
            String::from_utf8_lossy(&out.stderr).trim()
        ));
    }
    let path = dir.join("step_assembly.json");
    let raw = fs::read(&path).map_err(|e| format!("{}: {e}", path.display()))?;
    let mut m = decode_manifest(&raw, input, tol)?;
    for b in &mut m.parts {
        let p = Path::new(&b.stl_path);
        let local = dir
            .join("stl")
            .join(p.file_name().ok_or("Missing STL filename")?);
        let mut data = fs::read(&local).map_err(err)?;
        if data.len() < 84
            || data.len()
                != 84
                    + b.triangle_count
                        .checked_mul(50)
                        .ok_or("STL size overflow")?
            || u32::from_le_bytes(data[80..84].try_into().unwrap()) as usize != b.triangle_count
        {
            return Err(format!("Incomplete tessellation for {}", b.part_id));
        }
        if b.brep_valid {
            if let Some((fixed, bound)) = tessellation_seams(&data)? {
                data = crate::interop::export_stl_binary(&fixed, &b.part_id, 1.)?;
                fs::write(&local, &data).map_err(err)?;
                b.triangle_count = fixed.len();
                b.seam_correction_mm = Some(bound);
            }
        }
        b.stl_path = local.to_string_lossy().into_owned();
        b.brep_path = None;
        b.step_entity = None;
        b.step_instance_path.clear();
        b.mesh_sha256 = format!("{:x}", Sha256::digest(&data));
        b.brep_sha256 = None;
    }
    Ok(m)
}

// A closed kernel solid can have inconsistent vertex samples along a face
// boundary. Only adjust the derived STL, never the B-Rep or a user's STL.
fn tessellation_seams(data: &[u8]) -> Result<Option<(Vec<crate::Triangle>, f64)>, String> {
    use crate::repair::{diagnose_mesh, repair_mesh, RepairOptions, RepairProcess, RepairStrategy};
    let mesh: Vec<crate::Triangle> = data[84..]
        .chunks_exact(50)
        .map(|f| {
            std::array::from_fn(|i| {
                std::array::from_fn(|j| {
                    let k = 12 + i * 12 + j * 4;
                    f32::from_le_bytes(f[k..k + 4].try_into().unwrap())
                })
            })
        })
        .collect();
    crate::bounds(&mesh)?;
    let before = diagnose_mesh(&mesh);
    if before.is_watertight && !crate::registration::inspect(&mesh)?.defects() {
        return Ok(None);
    }
    // The machining plan forbids hole caps. Keep this below even the
    // smallest selectable STEP deflection and require a two-way certificate.
    let opts = RepairOptions {
        strategy: RepairStrategy::Precision,
        process: Some(RepairProcess::Cnc),
        max_hole_edges: 0,
        max_deviation_mm: Some(0.005),
        ..Default::default()
    };
    let result = match repair_mesh(&mesh, opts) {
        Ok(r) => r,
        Err(e) => {
            eprintln!("STEP seam check: {before:?} · {e}");
            return Ok(None);
        }
    };
    let Some(report) = result.deviation else {
        return Ok(None);
    };
    if !(0.0..=0.005).contains(&report.upper_bound_mm)
        || !result.after.is_watertight
        || result.after.shell_count != 1
        || crate::registration::inspect(&result.triangles)?.defects()
    {
        return Ok(None);
    }
    Ok(Some((result.triangles, report.upper_bound_mm)))
}

// Follow product occurrences up to the assembly root. Keep the original
// representation relationships so OCCT applies every placement itself.
#[derive(Clone)]
struct Instance {
    solid: u64,
    rep: u64,
    roots: Vec<u64>,
    usages: Vec<u64>,
}

struct StepGraph<'a> {
    header: &'a str,
    records: Vec<(u64, &'a str, Vec<u64>)>,
    index: HashMap<u64, usize>,
    solids: HashSet<u64>,
    instances: Vec<Instance>,
}

fn code_only(text: &str) -> Option<Vec<u8>> {
    // Preserve byte indices while ignoring strings (including doubled quotes)
    // and block comments. STEP strings can contain # references and semicolons.
    let mut v = text.as_bytes().to_vec();
    let mut i = 0;
    while i < v.len() {
        if v[i] == b'\'' {
            i += 1;
            loop {
                if *v.get(i)? == b'\'' {
                    if v.get(i + 1) != Some(&b'\'') {
                        i += 1;
                        break;
                    }
                    v[i] = b' ';
                    i += 1;
                }
                v[i] = b' ';
                i += 1;
            }
        } else if v[i..].starts_with(b"/*") {
            let stop = i + 2 + v[i + 2..].windows(2).position(|s| s == b"*/")? + 2;
            v[i..stop].fill(b' ');
            i = stop;
        } else {
            i += 1;
        }
    }
    Some(v)
}

impl<'a> StepGraph<'a> {
    fn parse(text: &'a str, count: usize) -> Option<Self> {
        let code = code_only(text)?;
        let mut records = Vec::new();
        let mut index = HashMap::new();
        let mut solids = HashSet::new();
        let mut roots = Vec::new();
        let mut reps = Vec::new();
        let mut contexts = Vec::new();
        let mut usage_ids = HashSet::new();
        let mut relationships = Vec::new();
        let mut start = 0;
        let mut header = None;
        for end in (0..code.len()).filter(|i| code[*i] == b';') {
            let raw = &text[start..=end];
            let flat = std::str::from_utf8(&code[start..end]).ok()?.trim();
            start = end + 1;
            if flat.eq_ignore_ascii_case("DATA") {
                header = Some(&text[..start]);
                continue;
            }
            if header.is_none() || !flat.starts_with('#') {
                continue;
            }
            let (id, body) = flat[1..].split_once('=')?;
            let id: u64 = id.trim().parse().ok()?;
            if index.insert(id, records.len()).is_some() {
                return None;
            }
            let ty = body.split_once('(')?.0.trim().to_ascii_uppercase();
            let mut refs = Vec::new();
            for r in body.split('#').skip(1) {
                let n = r.bytes().take_while(u8::is_ascii_digit).count();
                refs.push(r[..n].parse::<u64>().ok()?);
            }
            match ty.as_str() {
                "MANIFOLD_SOLID_BREP" | "BREP_WITH_VOIDS" | "FACETED_BREP" => {
                    solids.insert(id);
                }
                "ADVANCED_BREP_SHAPE_REPRESENTATION"
                | "FACETED_BREP_SHAPE_REPRESENTATION"
                | "SHAPE_REPRESENTATION" => reps.push(id),
                "SHAPE_DEFINITION_REPRESENTATION" => roots.push(id),
                "CONTEXT_DEPENDENT_SHAPE_REPRESENTATION" => contexts.push(id),
                "NEXT_ASSEMBLY_USAGE_OCCURRENCE" => {
                    usage_ids.insert(id);
                }
                "SHAPE_REPRESENTATION_RELATIONSHIP" => relationships.push(id),
                _ => (),
            }
            records.push((id, raw, refs));
        }
        if solids.is_empty() || reps.is_empty() || roots.is_empty() {
            return None;
        }
        let refs = |id: u64| records.get(*index.get(&id)?).map(|r| r.2.as_slice());
        // Product definitions own representations through their shape definition.
        let mut owner = HashMap::new();
        let mut by_rep = HashMap::new();
        for root in roots {
            let &[shape, rep] = refs(root)? else {
                continue;
            };
            let definition = *refs(shape)?.last()?;
            if by_rep.insert(rep, vec![root]).is_some() {
                return None;
            }
            owner.insert(definition, rep);
        }
        let mut placements: HashMap<u64, Vec<(u64, u64, u64)>> = HashMap::new();
        for context in contexts {
            let &[relation, shape] = refs(context)? else {
                return None;
            };
            let usage = *refs(shape)?.last()?;
            if !usage_ids.remove(&usage) {
                return None;
            }
            let &[parent, child] = refs(usage)? else {
                return None;
            };
            let parent = *owner.get(&parent)?;
            let child = *owner.get(&child)?;
            let ends = refs(relation)?.get(..2)?;
            if !ends.contains(&child) || !ends.contains(&parent) || child == parent {
                return None;
            }
            placements
                .entry(child)
                .or_default()
                .push((parent, context, usage));
        }
        if !usage_ids.is_empty() {
            return None;
        }
        // Some writers put the B-Rep on a second representation linked
        // to the product's placement-only shape.
        let mut associated = HashMap::new();
        for rel in relationships {
            let &[a, b] = refs(rel)? else {
                continue;
            };
            if by_rep.contains_key(&a) && !by_rep.contains_key(&b) {
                associated.insert(b, (a, rel));
            } else if by_rep.contains_key(&b) && !by_rep.contains_key(&a) {
                associated.insert(a, (b, rel));
            }
        }
        let mut instances = Vec::new();
        for rep in reps {
            for &solid in refs(rep)?.iter().filter(|s| solids.contains(s)) {
                let mut roots = Vec::new();
                let root = if let Some(&(r, link)) = associated.get(&rep) {
                    roots.push(link);
                    r
                } else {
                    rep
                };
                roots.extend_from_slice(by_rep.get(&root)?);
                let mut pending = vec![(
                    root,
                    Instance {
                        solid,
                        rep,
                        roots,
                        usages: Vec::new(),
                    },
                )];
                while let Some((node, instance)) = pending.pop() {
                    if let Some(parents) = placements.get(&node) {
                        for &(parent, context, usage) in parents {
                            if instance.usages.contains(&usage) {
                                return None;
                            }
                            let mut next = instance.clone();
                            next.roots.push(context);
                            next.roots.extend_from_slice(by_rep.get(&parent)?);
                            next.usages.push(usage);
                            pending.push((parent, next));
                            if pending.len() + instances.len() > count {
                                return None;
                            }
                        }
                    } else {
                        instances.push(instance);
                        if instances.len() > count {
                            return None;
                        }
                    }
                }
            }
        }
        if instances.len() != count {
            return None;
        }
        Some(Self {
            header: header?,
            records,
            index,
            solids,
            instances,
        })
    }

    fn select(&self, item: &Instance) -> Option<String> {
        let mut keep = HashSet::new();
        let mut stack = item.roots.clone();
        while let Some(id) = stack.pop() {
            if !keep.insert(id) {
                continue;
            }
            let (_, _, refs) = &self.records[*self.index.get(&id)?];
            for r in refs {
                if id != item.rep || *r == item.solid || !self.solids.contains(r) {
                    stack.push(*r);
                }
            }
        }
        if !keep.contains(&item.solid)
            || self
                .solids
                .iter()
                .any(|i| *i != item.solid && keep.contains(i))
        {
            return None;
        }
        let mut body = self.header.to_owned();
        for (id, record, refs) in &self.records {
            if !keep.contains(id) {
                continue;
            }
            if *id == item.rep {
                let masked = code_only(record)?;
                let lo = masked
                    .iter()
                    .enumerate()
                    .filter(|(_, c)| **c == b'(')
                    .nth(1)?
                    .0;
                let hi = lo + 1 + masked[lo + 1..].iter().position(|c| *c == b')')?;
                let list = refs[..refs.len().checked_sub(1)?]
                    .iter()
                    .filter(|id| keep.contains(id))
                    .map(|r| format!("#{r}"))
                    .collect::<Vec<_>>()
                    .join(",");
                body.push_str(&record[..=lo]);
                body.push_str(&list);
                body.push_str(&record[hi..]);
            } else {
                body.push_str(record);
            }
        }
        body.push_str("\nENDSEC;\nEND-ISO-10303-21;\n");
        Some(body)
    }
}

type FacePoint = [f64; 3];
type PatchEdge = ([u64; 3], [u64; 3]);
type Incidence = (bool, FacePoint);

fn same_orientation(a: FacePoint, b: FacePoint) -> bool {
    // Bound angular error from rounding OCCT coordinates to STL float32.
    // Test normals directly, avoiding quantization-bin boundary artifacts.
    (0..3).map(|k| (a[k] - b[k]).powi(2)).sum::<f64>() <= (2.0e-6_f64).powi(2)
}

/// OCCT can select different diagonals of the same planar polygon when
/// tessellating placed instances. Cancel only opposing edges on the same
/// oriented plane. Every remaining boundary vertex must coincide at STL
/// precision. A hole or an inverted face changes the signature.
pub fn equivalent_surfaces(a: &[[FacePoint; 3]], b: &[[FacePoint; 3]]) -> bool {
    fn signature(mesh: &[[FacePoint; 3]]) -> Option<HashMap<PatchEdge, Vec<Incidence>>> {
        let bits = |v: FacePoint| v.map(|x| if x == 0.0 { 0 } else { x.to_bits() });
        let mut edges = HashMap::new();
        for face in mesh {
            let mut vertices = face.map(|p| p.map(|v| v as f32 as f64));
            // OCCT may re-order the start vertex in a triangular loop.
            // Canonicalize cyclically before calculating its plane. This
            // keeps both arithmetic order and winding stable.
            let start = (0..3).min_by_key(|&i| bits(vertices[i]))?;
            vertices.rotate_left(start);
            if !vertices.iter().flatten().all(|x| x.is_finite()) {
                return None;
            }
            let [p, q, r] = vertices;
            let u: FacePoint = std::array::from_fn(|i| q[i] - p[i]);
            let v: FacePoint = std::array::from_fn(|i| r[i] - p[i]);
            let normal = [
                u[1] * v[2] - u[2] * v[1],
                u[2] * v[0] - u[0] * v[2],
                u[0] * v[1] - u[1] * v[0],
            ];
            let scale = normal.iter().map(|x| x * x).sum::<f64>().sqrt();
            if scale == 0.0 {
                return None;
            }
            let direction = normal.map(|c| c / scale);
            let [x, y, z] = vertices.map(bits);
            for (from, to) in [(x, y), (y, z), (z, x)] {
                let edge = (from.min(to), from.max(to));
                let sides = edges.entry(edge).or_insert_with(Vec::<Incidence>::new);
                if sides.len() == 2 || sides.iter().any(|&(forward, _)| forward == (from < to)) {
                    return None;
                }
                sides.push((from < to, direction));
            }
        }
        edges.retain(|_, sides| {
            sides.sort_unstable_by_key(|v| v.0);
            sides.len() != 2 || !same_orientation(sides[0].1, sides[1].1)
        });
        (!edges.is_empty()).then_some(edges)
    }
    let (Some(left), Some(right)) = (signature(a), signature(b)) else {
        return false;
    };
    left.len() == right.len()
        && left.iter().all(|(key, x)| {
            right.get(key).is_some_and(|y| {
                x.len() == y.len()
                    && x.iter()
                        .zip(y)
                        .all(|(p, q)| p.0 == q.0 && same_orientation(p.1, q.1))
            })
        })
}

fn binary_faces(data: &[u8]) -> Option<Vec<[FacePoint; 3]>> {
    let n = u32::from_le_bytes(data.get(80..84)?.try_into().ok()?) as usize;
    if n == 0 || n.checked_mul(50)? != data.len() - 84 {
        return None;
    }
    Some(
        data[84..]
            .chunks_exact(50)
            .map(|record| {
                std::array::from_fn(|i| {
                    std::array::from_fn(|j| {
                        let pos = 12 + 12 * i + 4 * j;
                        f32::from_le_bytes(record[pos..pos + 4].try_into().unwrap()) as f64
                    })
                })
            })
            .collect(),
    )
}

/// Compare the delivered boundary against the desktop's exact part. Use a
/// separate decode directory from the one that created the export.
pub fn matches_mesh(
    bin: &Path,
    input: &Path,
    approved: &[crate::Triangle],
) -> Result<bool, String> {
    let root = std::env::temp_dir().join("solid-verify-issued");
    let expected = approved
        .iter()
        .map(|face| face.map(|p| p.map(f64::from)))
        .collect::<Vec<_>>();
    matches_boundary(bin, input, &root, &expected)
}

/// The engine and Studio decode separately and must apply the same check.
/// Geometry hashes for grouping round to a micron and ignore face winding.
pub fn matches_boundary(
    bin: &Path,
    input: &Path,
    root: &Path,
    expected: &[[FacePoint; 3]],
) -> Result<bool, String> {
    let decoded = tessellate(bin, input, root, DEFAULT_DEFLECTION)?;
    let [body] = decoded.manifest.parts.as_slice() else {
        return Ok(false);
    };
    let triangles =
        binary_faces(&fs::read(&body.stl_path).map_err(err)?).ok_or("STEP inspection mesh")?;
    Ok(body.brep_valid
        && !expected.is_empty()
        && (triangles == expected || equivalent_surfaces(expected, &triangles)))
}

fn same_solid(b: &Body, m: &Manifest) -> bool {
    if m.parts.len() != 1 {
        return false;
    }
    let p = &m.parts[0];
    if !p.brep_valid
        || b.face_count != p.face_count
        || b.edge_count != p.edge_count
        || (b.volume_cm3 - p.volume_cm3).abs() > 0.0001
        || (0..3).any(|a| {
            (b.bbox_min_mm[a] - p.bbox_min_mm[a]).abs() > 0.0001
                || (b.bbox_max_mm[a] - p.bbox_max_mm[a]).abs() > 0.0001
        })
    {
        return false;
    }
    // Ignore the header, then try exact facets, then equivalent polygons.
    match (fs::read(&b.stl_path), fs::read(&p.stl_path)) {
        (Ok(a), Ok(c)) => {
            a[80..] == c[80..]
                || match (binary_faces(&a), binary_faces(&c)) {
                    (Some(x), Some(y)) => equivalent_surfaces(&x, &y),
                    _ => false,
                }
        }
        _ => false,
    }
}

fn complete_with_kernel(bin: &Path, k: &Key, stage: &Path, m: &mut Manifest) -> Result<(), String> {
    if m.part_count < 2
        || !m
            .parts
            .iter()
            .any(|b| b.brep_valid && b.brep_path.is_none())
        || !crate::draw::available()
    {
        return Ok(());
    }
    let isolated = stage.join("located");
    let result = crate::draw::split(&k.input, m.part_count, &isolated);
    if let Err(err) = result {
        // The original tessellation is still usable for viewing. An
        // unconfirmed solid never acquires an editable body or a STEP link.
        eprintln!("OCCT occurrence export unavailable: {err}");
    } else {
        for index in 1..=m.part_count {
            let probe = isolated.join(format!("part-{index}.step"));
            if !probe.is_file() {
                continue;
            }
            let check = isolated.join(format!("test-{index}"));
            let Ok(one) = run(bin, &probe, &check, k.tolerance) else {
                continue;
            };
            let matches = m
                .parts
                .iter()
                .enumerate()
                .filter(|(_, b)| b.brep_valid && same_solid(b, &one))
                .map(|(i, _)| i)
                .collect::<Vec<_>>();
            let [i] = matches.as_slice() else { continue };
            let b = &mut m.parts[*i];
            if b.brep_path.is_some() {
                continue;
            }
            let rel = PathBuf::from("bodies").join(format!("{}.step", b.part_id));
            fs::rename(&probe, stage.join(&rel)).map_err(err)?;
            b.brep_sha256 = Some(sha(&stage.join(&rel))?);
            b.brep_path = Some(k.root.join(rel).to_string_lossy().into_owned());
            b.native_occurrence = Some(index);
        }
    }
    if isolated.exists() {
        fs::remove_dir_all(isolated).map_err(err)?;
    }
    Ok(())
}

fn build(bin: &Path, k: &Key, stage: &Path) -> Result<(), String> {
    let mut m = run(bin, &k.input, stage, k.tolerance)?;
    m.input_path = k.input.to_string_lossy().into_owned();
    m.out_dir = k.root.to_string_lossy().into_owned();
    m.input_sha256 = k.source.clone();
    m.converter_sha256 = k.converter.clone();
    let data = if m.part_count > 1 {
        fs::read_to_string(&k.input).ok()
    } else {
        None
    };
    let graph = data
        .as_deref()
        .and_then(|s| StepGraph::parse(s, m.part_count));
    fs::create_dir_all(stage.join("bodies")).map_err(err)?;
    if m.part_count == 1 && m.parts[0].brep_valid {
        let rel = PathBuf::from("bodies").join(format!("{}.step", m.parts[0].part_id));
        fs::copy(&k.input, stage.join(&rel)).map_err(err)?;
        m.parts[0].brep_path = Some(k.root.join(rel).to_string_lossy().into_owned());
        m.parts[0].brep_sha256 = Some(k.source.clone());
    } else if let Some(graph) = graph {
        let probe = stage.join("selected.step");
        let check = stage.join("check");
        for item in &graph.instances {
            let Some(text) = graph.select(item) else {
                continue;
            };
            fs::write(&probe, text).map_err(err)?;
            let matches = run(bin, &probe, &check, k.tolerance)
                .ok()
                .map(|one| {
                    m.parts
                        .iter()
                        .enumerate()
                        .filter(|(_, b)| b.brep_valid && same_solid(b, &one))
                        .map(|(i, _)| i)
                        .collect::<Vec<_>>()
                })
                .unwrap_or_default();
            if check.exists() {
                fs::remove_dir_all(&check).map_err(err)?;
            }
            // Coincident duplicates are ambiguous. Leave their mesh usable,
            // without associating either instance with the wrong product.
            if let [i] = matches.as_slice() {
                let b = &mut m.parts[*i];
                let rel = PathBuf::from("bodies").join(format!("{}.step", b.part_id));
                if b.brep_path.is_none() {
                    fs::rename(&probe, stage.join(&rel)).map_err(err)?;
                    b.brep_sha256 = Some(sha(&stage.join(&rel))?);
                    b.brep_path = Some(k.root.join(rel).to_string_lossy().into_owned());
                    b.step_entity = Some(item.solid);
                    b.step_instance_path = item.usages.clone();
                    continue;
                }
            }
            fs::remove_file(&probe).map_err(err)?;
        }
    }
    complete_with_kernel(bin, k, stage, &mut m)?;
    for b in &mut m.parts {
        b.stl_path = k
            .root
            .join("stl")
            .join(Path::new(&b.stl_path).file_name().ok_or("STL")?)
            .to_string_lossy()
            .into_owned();
    }
    if sha(&k.input)? != k.source {
        return Err("STEP changed during import".into());
    }
    let path = stage.join("step_assembly.json");
    fs::write(&path, serde_json::to_vec(&m).map_err(err)?).map_err(err)?;
    fs::write(stage.join("manifest.sha256"), sha(&path)?).map_err(err)
}

pub fn tessellate(
    bin: &Path,
    input: &Path,
    root: &Path,
    deflection: f64,
) -> Result<Tessellation, String> {
    static SEQ: AtomicU64 = AtomicU64::new(0);
    let k = key(bin, input, root, deflection)?;
    if let Some(c) = read_cached(&k) {
        return Ok(c);
    }
    fs::create_dir_all(root).map_err(err)?;
    let nonce = format!(
        "{}-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_err(err)?
            .as_nanos(),
        SEQ.fetch_add(1, Ordering::Relaxed)
    );
    let stage = root.join(format!(".step-{nonce}"));
    fs::create_dir(&stage).map_err(err)?;
    let result = (|| {
        build(bin, &k, &stage)?;
        if let Some(c) = read_cached(&k) {
            return Ok(c);
        }
        // Never clear a caller's output directory or consume stale STLs.
        if k.root.exists() {
            fs::rename(&k.root, root.join(format!(".invalid-{nonce}"))).map_err(err)?;
        }
        if let Err(e) = fs::rename(&stage, &k.root) {
            if let Some(c) = read_cached(&k) {
                return Ok(c);
            }
            return Err(err(e));
        }
        let mut c = read_cached(&k).ok_or("STEP cache verification failed")?;
        c.cache_hit = false;
        Ok(c)
    })();
    if stage.is_dir() {
        let _ = fs::remove_dir_all(&stage);
    }
    result
}

#[cfg(test)]
mod tests {
    use super::*;
    const SOURCE: &str = include_str!("../tests/data/instances.step");

    #[test]
    fn manufacturing_label_fallback_is_limited_to_occt_display_names() {
        let body = serde_json::json!({
            "part_id": "part_001", "name": "中文 \"label\"", "solid_index": 1,
            "face_count": 4, "edge_count": 6, "triangle_count": 4,
            "volume_cm3": 1.0, "bbox_min_mm":[0,0,0], "bbox_max_mm":[1,1,1],
            "dims_mm":[1,1,1], "brep_valid":true, "stl_path":"solid.stl"
        });
        let mut manifest = serde_json::json!({
            "occt_version":"8", "deflection_mm":0.35, "part_count":1,
            "total_volume_cm3":1, "bbox_min_mm":[0,0,0], "bbox_max_mm":[1,1,1],
            "bbox_mm":[1,1,1], "parts":[body]
        });
        let path = Path::new("B-17 肘部.STEP");
        let read = |v: &serde_json::Value, field: &str| {
            let mut bytes = serde_json::to_vec(v).unwrap();
            if !field.is_empty() {
                let start = bytes
                    .windows(field.len())
                    .position(|w| w == field.as_bytes())
                    .unwrap();
                bytes[start] = 0xbc;
            }
            decode_manifest(&bytes, path, 0.35)
        };
        assert_eq!(read(&manifest, "").unwrap().parts[0].name, "中文 \"label\"");
        assert_eq!(read(&manifest, "中文").unwrap().parts[0].name, "B-17 肘部");
        assert!(read(&manifest, "solid.stl").is_err());
        assert!(read(&manifest, "part_001").is_err());
        manifest["parts"][0]["name"] = serde_json::json!([97, 98]);
        assert!(read(&manifest, "").is_err());
    }

    #[test]
    fn multi_body_step_preserves_ascii_part_code_from_non_utf8_label() {
        let make = |id: &str, name: &str, idx: usize, stl: &str| {
            serde_json::json!({
                "part_id": id, "name": name, "solid_index": idx,
                "face_count": 4, "edge_count": 6, "triangle_count": 4,
                "volume_cm3": 1.0, "bbox_min_mm":[0,0,0], "bbox_max_mm":[1,1,1],
                "dims_mm":[1,1,1], "brep_valid":true, "stl_path": stl
            })
        };
        let manifest = serde_json::json!({
            "occt_version":"8", "deflection_mm":0.35, "part_count":2,
            "total_volume_cm3":2, "bbox_min_mm":[0,0,0], "bbox_max_mm":[1,1,1],
            "bbox_mm":[1,1,1],
            "parts":[
                make("part_001", "YCL.M000471 手腕", 1, "a.stl"),
                make("part_002", "无料号名称", 2, "b.stl")
            ]
        });
        let mut bytes = serde_json::to_vec(&manifest).unwrap();
        for needle in ["手腕".as_bytes(), "无料号".as_bytes()] {
            let pos = bytes.windows(needle.len()).position(|w| w == needle).unwrap();
            bytes[pos] = 0xbc;
        }
        let decoded = decode_manifest(&bytes, Path::new("assembly.step"), 0.35).unwrap();
        assert_eq!(decoded.parts[0].name, "YCL.M000471");
        assert_eq!(decoded.parts[1].name, "part_002");
    }

    #[test]
    fn manufacturing_seam_check_leaves_sound_surfaces_and_true_openings_alone() {
        let (a, b, c, d) = ([0., 0., 0.], [5., 0., 0.], [0., 5., 0.], [0., 0., 5.]);
        let mut tris = [[a, c, b], [a, b, d], [a, d, c], [b, c, d]];
        let encode =
            |ts: &[crate::Triangle]| crate::interop::export_stl_binary(ts, "test", 1.).unwrap();
        assert!(tessellation_seams(&encode(&tris)).unwrap().is_none());
        assert!(tessellation_seams(&encode(&tris[..3])).unwrap().is_none());
        tris[0][0][0] = 0.0003;
        let (fixed, delta) = tessellation_seams(&encode(&tris)).unwrap().unwrap();
        assert!(delta <= 0.005);
        assert!(!crate::registration::inspect(&fixed).unwrap().defects());
    }

    #[test]
    fn alternative_diagonals_have_the_same_outline_but_reversed_faces_and_holes_do_not() {
        let (a, b, c, d) = ([0., 0., 0.], [2., 0., 0.], [2., 3., 0.], [0., 3., 0.]);
        let p = [[a, b, c], [c, d, a]];
        let q = [[b, c, d], [d, a, b]];
        assert!(equivalent_surfaces(&p, &q));
        assert!(!equivalent_surfaces(&p, &[[b, d, c], [d, a, b]]));
        assert!(!equivalent_surfaces(&p, &q[..1]));
        assert!(!equivalent_surfaces(
            &p,
            &[[a, b, c], [c, [0., 3., 0.000_01], a]]
        ));
        assert!(!equivalent_surfaces(&[], &[]));
        let near = [0., 5.995204332975845e-15, 0.];
        assert!(equivalent_surfaces(&[[near, b, c]], &[[c, near, b]]));
        assert!(!equivalent_surfaces(&[[near, b, c]], &[[c, a, b]]));
        assert!(!equivalent_surfaces(&[[near, b, c]], &[[near, c, b]]));
    }

    #[test]
    fn tilted_float32_patch_can_flip_its_diagonal_but_a_crease_cannot() {
        let lift = |x: f64, y: f64| [x + 0.135, y - 0.021, 0.37 * x + 0.721 * y + 0.413];
        let (a, b, mut c, d) = (lift(0., 0.), lift(7., 0.), lift(7., 5.), lift(0., 5.));
        assert!(equivalent_surfaces(
            &[[a, b, c], [a, c, d]],
            &[[b, c, d], [b, d, a]]
        ));
        c[2] += 0.0005;
        assert!(!equivalent_surfaces(
            &[[a, b, c], [a, c, d]],
            &[[b, c, d], [b, d, a]]
        ));
    }

    #[test]
    fn shared_solid_keeps_its_two_level_occurrence_path() {
        let g = StepGraph::parse(SOURCE, 4).unwrap();
        let ids = g
            .instances
            .iter()
            .map(|item| item.usages.clone())
            .collect::<HashSet<_>>();
        assert_eq!(ids.len(), 4);
        for instance in &g.instances {
            assert_eq!(instance.usages.len(), 2);
            let body = g.select(instance).unwrap();
            assert_eq!(body.matches("MANIFOLD_SOLID_BREP").count(), 1);
            assert_eq!(body.matches("NEXT_ASSEMBLY_USAGE_OCCURRENCE").count(), 2);
            assert_eq!(
                body.matches("CONTEXT_DEPENDENT_SHAPE_REPRESENTATION")
                    .count(),
                2
            );
        }
        assert!(StepGraph::parse(SOURCE, 3).is_none());
    }

    #[test]
    fn drawing_and_native_split_preserve_every_located_body() {
        let Some(bin) = std::env::var_os("SOLID_OCCT_CLI") else {
            return;
        };
        if !crate::draw::available() {
            return;
        }
        let bin = Path::new(&bin);
        let dir = std::env::temp_dir().join(format!("draw-occurrences-{}", std::process::id()));
        fs::create_dir(&dir).unwrap();
        let file = dir.join("assembly.step");
        fs::write(&file, SOURCE).unwrap();
        let out = dir.join("work");
        let k = key(bin, &file, &dir, DEFAULT_DEFLECTION).unwrap();
        let mut m = run(bin, &file, &out, k.tolerance).unwrap();
        fs::create_dir(out.join("bodies")).unwrap();
        let mut k = k;
        k.root = out.clone();
        complete_with_kernel(bin, &k, &out, &mut m).unwrap();
        let mut locations = HashSet::new();
        assert_eq!(m.parts.len(), 4);
        for b in m.parts {
            assert!(locations.insert(b.native_occurrence.expect("missing native solid")));
            let path = PathBuf::from(b.brep_path.unwrap());
            let drawing = crate::draw::project(&path).unwrap();
            let independent = crate::draw::inspect(&path).unwrap();
            assert_eq!(independent, drawing.inspection);
            assert!(independent.valid());
            let spans = crate::draw::diagnostic_spans(&path, &independent.step_sha256).unwrap();
            assert!((0..3).all(|i| (spans[i] - b.dims_mm[i]).abs() < 0.01));
            assert_eq!(independent.step_sha256, b.brep_sha256.unwrap());
            assert!((independent.volume_mm3 / 1000.0 - b.volume_cm3).abs() < 0.0001);
            assert_eq!(independent.faces, b.face_count);
            for i in 0..3 {
                assert!((independent.minimum_mm[i] - b.bbox_min_mm[i]).abs() < 0.001);
                assert!((independent.maximum_mm[i] - b.bbox_max_mm[i]).abs() < 0.001);
            }
        }
        assert!(!crate::draw::inspect(&file).is_ok_and(|d| d.valid()));
        assert!(crate::draw::project(&file).is_err());
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn occt_round_trip_repeated_rotated_children_and_reject_a_corrupt_cached_body() {
        let Some(bin) = std::env::var_os("SOLID_OCCT_CLI") else {
            return;
        };
        let bin = Path::new(&bin);
        let dir = std::env::temp_dir().join(format!("solid_instances_{}", std::process::id()));
        fs::create_dir(&dir).unwrap();
        let file = dir.join("instances.step");
        let root = dir.join("cache");
        fs::write(&file, SOURCE).unwrap();
        let original = tessellate(bin, &file, &root, DEFAULT_DEFLECTION).unwrap();
        let bodies = original.manifest.parts;
        let expected = [
            [18., 10., 5.],
            [86., 10., 5.],
            [18., 85., 20.],
            [86., 85., 20.],
        ];
        assert_eq!(bodies.len(), 4);
        let mut occurrences = HashSet::new();
        for (body, lo) in bodies.iter().zip(expected) {
            assert!(body.brep_valid && body.step_entity.is_some());
            assert!(occurrences.insert(body.step_instance_path.clone()));
            assert_eq!(body.bbox_min_mm, lo);
            let isolated = Path::new(body.brep_path.as_ref().unwrap());
            let check =
                tessellate(bin, isolated, &dir.join("readback"), DEFAULT_DEFLECTION).unwrap();
            assert!(same_solid(body, &check.manifest));
        }
        assert!(
            tessellate(bin, &file, &root, DEFAULT_DEFLECTION)
                .unwrap()
                .cache_hit
        );
        let first = Path::new(bodies[0].brep_path.as_ref().unwrap());
        fs::write(first, "corrupt").unwrap();
        assert!(cached(bin, &file, &root, DEFAULT_DEFLECTION).is_none());
        let rebuilt = tessellate(bin, &file, &root, DEFAULT_DEFLECTION).unwrap();
        assert!(!rebuilt.cache_hit);
        for (old, new) in bodies.iter().zip(rebuilt.manifest.parts) {
            assert_eq!(old.brep_sha256, new.brep_sha256);
            assert_eq!(old.step_instance_path, new.step_instance_path);
        }
        fs::remove_dir_all(dir).unwrap();
    }
}
