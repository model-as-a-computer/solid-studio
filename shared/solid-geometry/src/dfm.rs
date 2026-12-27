//! Reproducible part operations for Adapt and Ship. Dimensions are millimetres.
//! Derive the operation from material boundaries. Never manufacture a feature
//! from the bounding box, or replace a radius with mesh smoothing.
use super::{bounds, dot, normal, Point, Triangle};
use makepad_csg_cad::{self as cad, region::clean_loop, Region, P2};
use makepad_csg_math::{dvec3, Vec3d};
use makepad_csg_mesh::{bvh::Bvh, validate_mesh, TriMesh};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, HashMap};

#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum Method {
    FiveAxis,
    ThreeAxisR3,
    ThreeAxisPreserve,
    Mold,
}

#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq)]
pub struct Recipe {
    pub method: Method,
    pub radius_mm: f32,
    pub draft_deg: f32,
    pub shell_mm: f32,
    pub through: bool,
    /// Optional explicit feature location selected on the original part.
    #[serde(default)]
    pub target: Option<Point>,
}
impl Recipe {
    pub fn cnc(method: Method) -> Self {
        Self {
            method,
            radius_mm: if method == Method::ThreeAxisR3 {
                3.
            } else {
                0.
            },
            draft_deg: 0.,
            shell_mm: 0.,
            through: false,
            target: None,
        }
    }
    pub fn changes_mesh(&self) -> bool {
        self.radius_mm > 0. || self.draft_deg > 0. || self.shell_mm > 0. || self.through
    }
    pub fn setup_count(&self) -> u8 {
        match self.method {
            Method::FiveAxis => 1,
            Method::Mold => 0,
            _ => 2,
        }
    }
    pub fn process(&self) -> &'static str {
        if self.method == Method::Mold {
            "mold"
        } else {
            "cnc"
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct Radius {
    pub center_mm: Point,
    pub radius_mm: f32,
    pub samples: u32,
    pub internal: bool,
}
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct Measurement {
    pub recipe: Recipe,
    pub process: String,
    pub setups: u8,
    pub original_sha256: String,
    pub finished_sha256: String,
    pub volume_before_mm3: f64,
    pub volume_after_mm3: f64,
    pub radii: Vec<Radius>,
    pub wall_probe: Option<Point>,
    pub wall_before_mm: Option<f32>,
    pub wall_after_mm: Option<f32>,
    pub slot_probe: Option<Point>,
    pub through_open: bool,
    pub draft_deg: f32,
    pub checked_faces: usize,
    pub inaccessible_faces: Vec<u32>,
    pub sharp_internal_edges: usize,
    #[serde(default)]
    pub cnc_features: Option<Corners>,
}
impl Measurement {
    pub fn accessible(&self) -> bool {
        self.inaccessible_faces.is_empty()
    }
}

pub fn digest(mesh: &[Triangle]) -> String {
    let mut hash = Sha256::new();
    for p in mesh.iter().flatten().flatten() {
        hash.update(p.to_le_bytes());
    }
    format!("{:x}", hash.finalize())
}
fn vec3(p: Point) -> Vec3d {
    dvec3(p[0] as f64, p[1] as f64, p[2] as f64)
}
fn point(v: Vec3d) -> Point {
    [v.x as f32, v.y as f32, v.z as f32]
}
pub(crate) fn indexed(mesh: &[Triangle]) -> Result<TriMesh, String> {
    bounds(mesh)?;
    let mut ids: HashMap<[u32; 3], u32> = HashMap::new();
    let mut m = TriMesh::with_capacity(mesh.len() / 2, mesh.len());
    for t in mesh {
        let id = t.map(|p| {
            let k = p.map(|x| if x == 0. { 0 } else { x.to_bits() });
            *ids.entry(k).or_insert_with(|| m.add_vertex(vec3(p)))
        });
        m.add_triangle(id[0], id[1], id[2]);
    }
    Ok(m)
}
fn triangles(m: &TriMesh) -> Vec<Triangle> {
    m.triangles
        .iter()
        .map(|t| t.map(|i| point(m.vertices[i as usize])))
        .collect()
}
/// Keep a closed inward-facing void attached to its enclosing STL body.
/// Reject ambiguous or touching shells. Check the edges of both surfaces
/// since an outer concavity can pierce the middle of an inner triangle.
pub fn encloses_void(outer: &[Triangle], inner: &[Triangle]) -> bool {
    let (Ok(a), Ok(b)) = (indexed(outer), indexed(inner)) else {
        return false;
    };
    for m in [&a, &b] {
        let audit = validate_mesh(m);
        if !audit.is_closed || !audit.is_manifold || !audit.is_consistently_oriented {
            return false;
        }
    }
    if cad::signed_volume(&a) <= 0. || cad::signed_volume(&b) >= 0. {
        return false;
    }
    // The contact test includes edge/edge contacts, coplanar overlap
    // and endpoints. A positive-distance ray alone excludes all three.
    let outer_tree = Bvh::build(&a);
    b.vertices.iter().all(|&p| outer_tree.inside(p))
        && !super::mesh_index::Index::new(outer).touches(inner)
}

pub fn volume_mm3(mesh: &[Triangle]) -> Result<f64, String> {
    let m = indexed(mesh)?;
    let check = validate_mesh(&m);
    let v = cad::signed_volume(&m);
    if !check.is_closed
        || !check.is_manifold
        || !check.is_consistently_oriented
        || !v.is_finite()
        || v <= 1e-5
    {
        return Err("需要封闭且法向一致的正体积实体，网格未通过复测".into());
    }
    Ok(v)
}

fn extrude(r: &Region, z0: f64, z1: f64, draft: f64) -> Result<TriMesh, String> {
    let mut m = cad::extrude(std::slice::from_ref(r), z1 - z0, draft, false)?;
    for v in &mut m.vertices {
        v.z += z0;
    }
    Ok(m)
}

// Trace only the exposed edges of the top cap. Boundaries around holes are
// retained, including their winding. Side cuts and extra bodies are rejected.
fn section(mesh: &[Triangle], lo: Point, hi: Point) -> Result<Region, String> {
    let mut edges = BTreeMap::<([u32; 2], [u32; 2]), ()>::new();
    let key = |p: Point| [p[0], p[1]].map(|v| if v == 0. { 0 } else { v.to_bits() });
    for t in mesh {
        if !t.iter().all(|p| (p[2] - hi[2]).abs() < 1e-5) {
            continue;
        }
        for k in 0..3 {
            let a = key(t[k]);
            let b = key(t[(k + 1) % 3]);
            if edges.remove(&(b, a)).is_none() {
                edges.insert((a, b), ());
            }
        }
    }
    let mut next = BTreeMap::new();
    for ((a, b), _) in edges {
        if next.insert(a, b).is_some() {
            return Err("端面边界相交".into());
        }
    }
    let mut loops = Vec::new();
    while let Some(&start) = next.keys().next() {
        let mut chain = Vec::new();
        let mut p = start;
        loop {
            chain.push(p.map(|v| f32::from_bits(v) as f64));
            p = next.remove(&p).ok_or("端面不闭合")?;
            if p == start {
                break;
            }
        }
        let ring = clean_loop(chain);
        if ring.len() < 3 || cad::sketch::self_intersects(&ring) {
            return Err("端面轮廓无效".into());
        }
        loops.push(ring);
    }
    let mut regions = cad::regions_from_loops(loops);
    if regions.len() != 1 {
        return Err("需要单一封闭的 Z 挤出截面".into());
    }
    let r = regions.pop().unwrap();
    let v = cad::signed_volume(&indexed(mesh)?);
    let expected = r.area() * (hi[2] - lo[2]) as f64;
    if (v - expected).abs() > v.abs().max(1.) * 1e-5
        || !mesh.iter().all(|t| {
            let n = normal(t);
            t.iter().all(|p| (p[2] - hi[2]).abs() < 1e-5)
                || t.iter().all(|p| (p[2] - lo[2]).abs() < 1e-5)
                || n[2].abs() < 1e-5 * dot(n, n).sqrt()
        })
    {
        return Err("该零件有侧孔、台阶或斜面，不能按直挤出件整体改形".into());
    }
    Ok(r)
}

fn circle(a: P2, b: P2, c: P2) -> Option<(P2, f64)> {
    let x = b[0] - a[0];
    let y = b[1] - a[1];
    let u = c[0] - a[0];
    let v = c[1] - a[1];
    let d = 2. * (x * v - y * u);
    if d.abs() < 1e-9 {
        return None;
    }
    let p = ((x * x + y * y) * v - (u * u + v * v) * y) / d;
    let q = ((u * u + v * v) * x - (x * x + y * y) * u) / d;
    Some(([a[0] + p, a[1] + q], p.hypot(q)))
}

/// Only recognise a fillet between two straight tangent spans. An inscribed
/// circle through three neighbouring triangles alone is insufficient. Require
/// at least five samples, the full sweep and both tangent lines to agree.
struct Tangency {
    start: usize,
    count: usize,
    intersection: P2,
    arc: Radius,
}
fn diff(a: P2, b: P2) -> P2 {
    [a[0] - b[0], a[1] - b[1]]
}
fn length(a: P2) -> f64 {
    a[0].hypot(a[1])
}
fn cross2(a: P2, b: P2) -> f64 {
    a[0] * b[1] - a[1] * b[0]
}
fn dot2(a: P2, b: P2) -> f64 {
    a[0] * b[0] + a[1] * b[1]
}
fn fillets(ring: &[P2], z: f64) -> Vec<Tangency> {
    let n = ring.len();
    if n < 7 {
        return Vec::new();
    }
    let mut out = Vec::new();
    let mut taken = vec![false; n];
    for i in 0..n {
        if taken[i] {
            continue;
        }
        let at = |j: usize| ring[(i + j) % n];
        let a = at(0);
        let u = diff(a, at(n - 1));
        let lead = diff(at(1), a);
        if cross2(u, lead) >= 0. || length(u) < 1e-5 {
            continue;
        }
        let Some((guess, r0)) = circle(a, at(2), at(4)) else {
            continue;
        };
        let tolerance = (r0 * 0.0005).clamp(1e-4, 0.002);
        if !(0.01..=1000.).contains(&r0) || dot2(u, diff(guess, a)).abs() > length(u) * r0 * 0.012 {
            continue;
        }
        let mut last = 0;
        // Bound the fit cost on pathological tessellations.
        while last + 1 < n - 1
            && last < 2048
            && !taken[(i + last + 1) % n]
            && (length(diff(at(last + 1), guess)) - r0).abs() < tolerance * 4.
        {
            last += 1;
        }
        if last < 4 {
            continue;
        }
        let b = at(last);
        let Some((center, rad)) = circle(a, at(last / 2), b) else {
            continue;
        };
        let v = diff(at(last + 1), b);
        let angle = cross2(u, v).atan2(dot2(u, v));
        if !(-165_f64.to_radians()..-25_f64.to_radians()).contains(&angle)
            || dot2(u, diff(center, a)).abs() > length(u) * rad * 0.006
            || dot2(v, diff(center, b)).abs() > length(v) * rad * 0.006
            || cross2(u, diff(center, a)) >= 0.
            || cross2(v, diff(center, b)) >= 0.
        {
            continue;
        }
        let mut sweep = 0.;
        let mut valid = true;
        for k in 1..=last {
            let p = diff(at(k - 1), center);
            let q = diff(at(k), center);
            let da = cross2(p, q).atan2(dot2(p, q));
            if da >= 0. || (length(q) - rad).abs() > tolerance {
                valid = false;
                break;
            }
            sweep += da;
        }
        if !valid || (sweep - angle).abs() > 0.01 {
            continue;
        }
        let t = cross2(diff(b, a), v) / cross2(u, v);
        let intersection = [a[0] + u[0] * t, a[1] + u[1] * t];
        if t <= 0. || dot2(diff(b, intersection), v) <= 0. {
            continue;
        }
        for j in 0..=last {
            taken[(i + j) % n] = true;
        }
        out.push(Tangency {
            start: i,
            count: last + 1,
            intersection,
            arc: Radius {
                center_mm: [center[0] as f32, center[1] as f32, z as f32],
                radius_mm: rad as f32,
                samples: (last + 1) as u32,
                internal: true,
            },
        });
    }
    out
}

/// Restore the intersection of the tangent lines before fitting a larger arc.
/// Do not touch round holes, outer corners, or nominally larger radii.
fn unfold_small_arcs(ring: &mut Vec<P2>, z: f64, target: f64) {
    let arcs = fillets(ring, z);
    let n = ring.len();
    let mut out = ring.iter().copied().map(Some).collect::<Vec<_>>();
    for f in arcs {
        if f.arc.radius_mm as f64 + 0.005 >= target {
            continue;
        }
        out[f.start] = Some(f.intersection);
        for k in 1..f.count {
            out[(f.start + k) % n] = None;
        }
    }
    *ring = out.into_iter().flatten().collect();
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Corners {
    pub planar_section: bool,
    /// Vertical inner edge endpoints in component world coordinates.
    pub sharp: Vec<[Point; 2]>,
    pub fillets: Vec<Radius>,
    pub holes: Vec<Radius>,
}
impl Corners {
    pub fn undersize(&self, tool_radius: f32) -> usize {
        self.sharp.len()
            + self
                .fillets
                .iter()
                .chain(&self.holes)
                .filter(|r| r.radius_mm + 0.005 < tool_radius)
                .count()
    }
}
fn sharp_lines(m: &TriMesh) -> Vec<([Point; 2], Vec<Point>)> {
    let mut lines = Vec::new();
    for e in cad::feature_edges(m, 30.) {
        if !e.concave || !e.direction().is_some_and(|d| d.z.abs() > 0.96) {
            continue;
        }
        if let (Some(a), Some(b)) = (e.points.first(), e.points.last()) {
            let mut ends = [point(*a), point(*b)];
            if ends[0][2] > ends[1][2] {
                ends.swap(0, 1);
            }
            lines.push((ends, e.points.into_iter().map(point).collect()));
        }
    }
    lines.sort_by(|a, b| a.0.partial_cmp(&b.0).unwrap_or(std::cmp::Ordering::Equal));
    lines
}

/// Exact, ordered source chains used by the contact survey. Arc chains
/// use XY coordinates at the top cap. A bore repeats the first point to
/// include the closing segment. The index in each list is the index in
/// the matching list in Corners.
#[derive(Default)]
pub(crate) struct Chains {
    pub sharp: Vec<Vec<Point>>,
    pub fillets: Vec<Vec<Point>>,
    pub holes: Vec<Vec<Point>>,
}
pub fn corners(mesh: &[Triangle]) -> Result<Corners, String> {
    Ok(corner_chains(mesh)?.0)
}
pub(crate) fn corner_chains(mesh: &[Triangle]) -> Result<(Corners, Chains), String> {
    let (lo, hi) = bounds(mesh)?;
    let mut survey = Corners::default();
    let mut chains = Chains::default();
    for (ends, points) in sharp_lines(&indexed(mesh)?) {
        survey.sharp.push(ends);
        chains.sharp.push(points);
    }
    let cap = |p: P2| [p[0] as f32, p[1] as f32, hi[2]];
    if let Ok(profile) = section(mesh, lo, hi) {
        survey.planar_section = true;
        for ring in std::iter::once(&profile.outer).chain(&profile.holes) {
            for f in fillets(ring, lo[2] as f64) {
                chains.fillets.push(
                    (0..f.count)
                        .map(|j| cap(ring[(j + f.start) % ring.len()]))
                        .collect(),
                );
                survey.fillets.push(f.arc);
            }
        }
        for ring in &profile.holes {
            let n = ring.len();
            if n < 8 {
                continue;
            }
            if let Some((center, rad)) = circle(ring[0], ring[n / 3], ring[2 * n / 3]) {
                if ring
                    .iter()
                    .all(|&p| (length(diff(p, center)) - rad).abs() < 0.002)
                {
                    chains
                        .holes
                        .push((0..=n).map(|j| cap(ring[j % n])).collect());
                    survey.holes.push(Radius {
                        center_mm: [center[0] as f32, center[1] as f32, lo[2]],
                        radius_mm: rad as f32,
                        samples: n as u32,
                        internal: true,
                    });
                }
            }
        }
    }
    Ok((survey, chains))
}

fn round(r: &mut Region, radius: f64, z: f64, internal_only: bool) -> Result<Vec<Radius>, String> {
    let tol = cad::Tolerance {
        chord: 0.006,
        min_segments: 48,
        max_segments: 256,
    };
    let mut measured = Vec::new();
    for ring in std::iter::once(&mut r.outer).chain(r.holes.iter_mut()) {
        if internal_only {
            unfold_small_arcs(ring, z, radius);
        }
        let n = ring.len();
        let mut out = Vec::new();
        for k in 0..n {
            let a = ring[(k + n - 1) % n];
            let b = ring[k];
            let c = ring[(k + 1) % n];
            let u = [b[0] - a[0], b[1] - a[1]];
            let v = [c[0] - b[0], c[1] - b[1]];
            let bend = (u[0] * v[1] - u[1] * v[0]).atan2(u[0] * v[0] + u[1] * v[1]);
            if bend.abs() < 25_f64.to_radians() || (internal_only && bend >= 0.) {
                out.push(b);
                continue;
            }
            let corners = cad::sketch::round_corners(&[a, b, c], &[0., radius, 0.], &tol)
                .map_err(|_| format!("截面第 {} 角无法容纳 R{radius}", k + 1))?;
            let arc = &corners[1..corners.len() - 1];
            if arc.len() < 4 {
                return Err("圆角采样不足".into());
            }
            let (ctr, rad) =
                circle(arc[0], arc[arc.len() / 2], arc[arc.len() - 1]).ok_or("圆角拟合失败")?;
            if (rad - radius).abs() > 0.001 {
                return Err("圆角半径与所选值不符".into());
            }
            measured.push(Radius {
                center_mm: [ctr[0] as f32, ctr[1] as f32, z as f32],
                radius_mm: rad as f32,
                samples: arc.len() as u32,
                internal: bend < 0.,
            });
            out.extend_from_slice(arc);
        }
        if cad::sketch::self_intersects(&out) {
            return Err("圆角后轮廓自交".into());
        }
        *ring = out;
    }
    if measured.is_empty() {
        return Err("未找到可扩角的锐内角，已保留原设计".into());
    }
    Ok(measured)
}

fn z_intervals(bvh: &Bvh, xy: P2, lo: Point, hi: Point) -> Vec<f64> {
    let dir = dvec3(0., 0., 1.);
    let mut p = dvec3(xy[0], xy[1], lo[2] as f64 - 1.);
    let mut z = Vec::new();
    for _ in 0..128 {
        let Some((d, _)) = bvh.ray(p, dir, hi[2] as f64 + 1. - p.z, None) else {
            break;
        };
        z.push(p.z + d);
        p.z += d + 0.00001;
    }
    z
}
fn probe(xy: P2, z: f64) -> Point {
    [xy[0] as f32, xy[1] as f32, z as f32]
}
fn xy(p: Point) -> P2 {
    [p[0] as f64, p[1] as f64]
}
fn interior(r: &Region, avoid: Option<P2>) -> Option<P2> {
    let (a, b) = r.bounds();
    for (u, v) in [
        (0.303, 0.312),
        (0.707, 0.685),
        (0.32, 0.696),
        (0.697, 0.334),
        (0.531, 0.526),
    ] {
        let p = [a[0] + (b[0] - a[0]) * u, a[1] + (b[1] - a[1]) * v];
        if avoid.is_some_and(|q| (q[0] - p[0]).abs() < 3.5 && (q[1] - p[1]).abs() < 2.) {
            continue;
        }
        if r.contains(p) {
            return Some(p);
        }
    }
    None
}

// A through opening requires a detected overhang, an explicit surface target,
// or a measured floor on a new shell. A solid block has no "side action" to save.
fn slot_center(
    bvh: &Bvh,
    m: &TriMesh,
    target: Option<Point>,
    cavity: Option<&Region>,
    lo: Point,
    hi: Point,
) -> Result<P2, String> {
    if let Some(p) = target {
        if !p.iter().all(|x| x.is_finite()) || bvh.closest(vec3(p)).is_none_or(|(d, _, _)| d > 0.01)
        {
            return Err("插穿定位点已不在零件上".into());
        }
        return Ok(xy(p));
    }
    if let Some(r) = cavity {
        let (a, b) = r.bounds();
        let p = [0.5 * (a[0] + b[0]), 0.5 * (a[1] + b[1])];
        if r.contains(p) {
            return Ok(p);
        }
        return interior(r, None).ok_or("抽壳面上需要指定插穿位置".into());
    }
    let mut best = None;
    let mut area = 0.;
    for t in &m.triangles {
        let [a, b, c] = t.map(|i| m.vertices[i as usize]);
        let face = (b - a).cross(c - a);
        if face.z <= area {
            continue;
        }
        let p = (a + b + c) / 3.;
        let q = [p.x, p.y];
        let z = z_intervals(bvh, q, lo, hi);
        if z.len() == 4 && (z[1] - p.z).abs() < 0.02 {
            area = face.z;
            best = Some(q);
        }
    }
    best.ok_or("未找到侧向倒扣，未擅自开孔。可在目标表面落针再选插穿。".into())
}

fn slot_probes(p: P2) -> impl Iterator<Item = P2> {
    [-2.9_f64, 0., 2.9]
        .into_iter()
        .flat_map(move |x| [-1.4_f64, 0., 1.4].map(|y| [p[0] + x, p[1] + y]))
}

fn accessibility(m: &TriMesh, method: Method) -> Vec<u32> {
    let bvh = Bvh::build(m);
    let mut blocked = Vec::new();
    // Positive clearances on the outward side of each face test reachability
    // along the requested setup axes. They do not certify holder/fixture CAM.
    for (idx, t) in m.triangles.iter().enumerate() {
        let [a, b, c] = t.map(|i| m.vertices[i as usize]);
        let n = (b - a).cross(c - a).normalize();
        let mid = (a + b + c) / 3. + n * 0.0001;
        // Float32 STL export splits vertical strips into slivers. Treat
        // deviations below 0.001 mm over the local edge as tangent.
        let slack = (0.001 / a.distance(b).max(b.distance(c)).max(c.distance(a)).max(1.)).max(1e-7);
        let clear =
            |dir: Vec3d| n.dot(dir) >= -slack && bvh.ray(mid, dir, 1e8, Some(idx as u32)).is_none();
        if clear(dvec3(0., 0., 1.)) || clear(dvec3(0., 0., -1.)) {
            continue;
        }
        if method == Method::FiveAxis
            && (clear(n)
                || [
                    dvec3(1., 0., 0.),
                    dvec3(-1., 0., 0.),
                    dvec3(0., 1., 0.),
                    dvec3(0., -1., 0.),
                ]
                .iter()
                .any(|&d| clear(d)))
        {
            continue;
        }
        blocked.push(idx as u32);
    }
    blocked
}

pub fn manufacture(
    input: &[Triangle],
    recipe: Recipe,
) -> Result<(Vec<Triangle>, Measurement), String> {
    let (lo, hi) = bounds(input)?;
    let m = indexed(input)?;
    let before = volume_mm3(input)?;
    let base = Bvh::build(&m);
    if recipe.method != Method::Mold && recipe != Recipe::cnc(recipe.method) {
        return Err("加工方法与圆角或开模参数冲突".into());
    }
    if !(0.0..=15.0).contains(&recipe.radius_mm)
        || !(0.0..=10.0).contains(&recipe.draft_deg)
        || !(0.0..=20.0).contains(&recipe.shell_mm)
    {
        return Err("改模尺寸超限".into());
    }
    let z0 = lo[2] as f64;
    let z1 = hi[2] as f64;
    let angle = recipe.draft_deg as f64;
    let inset = (z1 - z0) * angle.to_radians().tan();
    if inset > 0.8 {
        return Err("拔模将超过 0.8 mm 外观偏移限值".into());
    }
    let mut radii = Vec::new();
    let mut wall_probe = None;
    let mut slot_probe = None;
    let mut wall_before = None;
    let mut cavity = None;
    let mut model = m.clone();
    if recipe.radius_mm > 0. || angle > 0. || recipe.shell_mm > 0. {
        let mut r = section(input, lo, hi)?;
        let sharp_profile = r.clone();
        if recipe.radius_mm > 0. {
            radii = round(
                &mut r,
                recipe.radius_mm as f64,
                z0,
                recipe.method == Method::ThreeAxisR3,
            )?;
        }
        model = extrude(&r, z0, z1, angle)?;
        if recipe.shell_mm > 0. {
            let wall = recipe.shell_mm as f64;
            if z1 - z0 <= wall + 0.05 {
                return Err("原壁厚不足，不能抽壳".into());
            }
            // Form a core open at the top and leave a floor at z0 + wall.
            // Offsetting a convex corner past its own radius consumes
            // the whole arc. Intersect its adjacent straight walls instead.
            let source = if recipe.radius_mm > 0.
                && wall + inset >= recipe.radius_mm as f64
                && sharp_profile.holes.is_empty()
                && cad::region::is_convex(&sharp_profile.outer)
            {
                &sharp_profile
            } else {
                &r
            };
            let inner = source.offset(-wall - inset).ok_or("腔体间距小于所选壁厚")?;
            if inner.area() <= 0.01
                || inner.area() >= r.area()
                || inner.loops().any(|l| cad::sketch::self_intersects(l))
            {
                return Err("内腔偏移会自交或穿壁".into());
            }
            let core = extrude(&inner, z0 + wall, z1 + 1., 0.)?;
            model = cad::difference(&model, &core);
            cavity = Some(inner);
        }
    }
    if recipe.through {
        let p = slot_center(&base, &m, recipe.target, cavity.as_ref(), lo, hi)?;
        let pre = Bvh::build(&model);
        if slot_probes(p).any(|q| {
            cavity.as_ref().is_some_and(|r| !r.contains(q))
                || z_intervals(&pre, q, lo, hi).is_empty()
        }) {
            return Err("6 × 3 mm 插穿槽与边界或已有开口冲突".into());
        }
        let opening = Region::rect(6., 3.).transformed(|q| [q[0] + p[0], q[1] + p[1]]);
        let tool = extrude(&opening, z0 - 1., z1 + 1., 0.)?;
        let volume = cad::signed_volume(&model);
        model = cad::difference(&model, &tool);
        if cad::signed_volume(&model) >= volume - 0.01 {
            return Err("插穿槽未改变实体".into());
        }
        slot_probe = Some(probe(p, z0));
    }
    if let Some(r) = cavity {
        let q = interior(&r, slot_probe.map(xy)).ok_or("无法找到独立的底壁复测面")?;
        let z = z_intervals(&base, q, lo, hi);
        if z.len() != 2 {
            return Err("不能在抽壳位置定位原壁".into());
        }
        wall_probe = Some(probe(q, z[0]));
        wall_before = Some((z[1] - z[0]) as f32);
    }
    let out = if recipe.changes_mesh() {
        triangles(&model)
    } else {
        input.to_vec()
    };
    let after = volume_mm3(&out)?;
    if recipe.changes_mesh() && (after - before).abs() < 0.001 {
        return Err("实体体积未发生可测变化".into());
    }
    if recipe.shell_mm > 0. && after >= before {
        return Err("抽壳后体积未减小".into());
    }
    let inaccessible_faces = accessibility(&indexed(&out)?, recipe.method);
    let cnc_features = if recipe.method != Method::Mold {
        Some(corners(&out)?)
    } else {
        None
    };
    let sharp_internal_edges = cnc_features.as_ref().map_or(0, |f| f.sharp.len());
    let report = Measurement {
        recipe,
        process: recipe.process().to_string(),
        setups: recipe.setup_count(),
        original_sha256: digest(input),
        finished_sha256: digest(&out),
        radii,
        volume_before_mm3: before,
        volume_after_mm3: after,
        wall_before_mm: wall_before,
        wall_probe,
        wall_after_mm: wall_probe.map(|_| recipe.shell_mm),
        slot_probe,
        through_open: slot_probe.is_some(),
        draft_deg: recipe.draft_deg,
        checked_faces: out.len(),
        inaccessible_faces,
        sharp_internal_edges,
        cnc_features,
    };
    verify(&out, &report)?;
    Ok((out, report))
}

// Start immediately after the largest empty angular interval. Sorting
// raw atan2 values places the endpoints next to one another at ±π.
fn order_arc(pts: &mut [P2], center: P2) {
    let angle = |p: P2| (p[1] - center[1]).atan2(p[0] - center[0]);
    pts.sort_by(|a, b| angle(*a).total_cmp(&angle(*b)));
    let mut start = 0;
    let mut gap = angle(pts[0]) + std::f64::consts::TAU - angle(pts[pts.len() - 1]);
    for i in 1..pts.len() {
        let step = angle(pts[i]) - angle(pts[i - 1]);
        if step > gap {
            gap = step;
            start = i;
        }
    }
    pts.rotate_left(start);
}

/// Independently inspect the triangles read from the written file.
pub fn verify(mesh: &[Triangle], report: &Measurement) -> Result<(), String> {
    let (lo, hi) = bounds(mesh)?;
    if digest(mesh) != report.finished_sha256
        || (volume_mm3(mesh)? - report.volume_after_mm3).abs() > 0.001
    {
        return Err("写入后复测的体积或三角面不匹配".into());
    }
    let m = indexed(mesh)?;
    let bvh = Bvh::build(&m);
    if report.setups != report.recipe.setup_count()
        || report.process != report.recipe.process()
        || report.checked_faces != mesh.len()
        || report.inaccessible_faces != accessibility(&m, report.recipe.method)
    {
        return Err("工艺、装夹次数或可达面与记录不匹配".into());
    }
    if report.recipe.method != Method::Mold
        && (report.recipe != Recipe::cnc(report.recipe.method)
            || report
                .cnc_features
                .as_ref()
                .is_none_or(|c| c.sharp.len() != report.sharp_internal_edges)
            || report.cnc_features.as_ref() != Some(&corners(mesh)?))
    {
        return Err("机加特征与记录不匹配".into());
    }
    for arc in &report.radii {
        let center = xy(arc.center_mm);
        let mut pts: Vec<_> = m
            .vertices
            .iter()
            .filter(|p| {
                (p.z - lo[2] as f64).abs() < 0.002
                    && ((p.x - center[0]).hypot(p.y - center[1]) - arc.radius_mm as f64).abs()
                        < 0.002
            })
            .map(|p| [p.x, p.y])
            .collect();
        if arc.samples < 3
            || pts.len() < arc.samples as usize
            || !arc.radius_mm.is_finite()
            || (arc.radius_mm - report.recipe.radius_mm).abs() > 0.01
        {
            return Err("回读后未找到足够的圆角采样点".into());
        }
        order_arc(&mut pts, center);
        let (_, rad) =
            circle(pts[0], pts[pts.len() / 2], pts[pts.len() - 1]).ok_or("回读圆角拟合失败")?;
        if (rad - report.recipe.radius_mm as f64).abs() > 0.01 {
            return Err("回读圆角超差".into());
        }
    }
    if let Some(p) = report.wall_probe {
        let hits = z_intervals(&bvh, xy(p), lo, hi);
        if hits.len() != 2
            || (hits[1] - hits[0] - report.recipe.shell_mm as f64).abs() > 0.005
            || report.wall_before_mm.unwrap_or(0.) <= report.recipe.shell_mm
        {
            return Err("抽壳后未测到指定底壁厚度".into());
        }
    }
    if let Some(p) = report.slot_probe {
        if slot_probes(xy(p)).any(|q| !z_intervals(&bvh, q, lo, hi).is_empty()) {
            return Err("受测插穿区域尚未贯通".into());
        }
    }
    if !(0.0..=10.0).contains(&report.recipe.draft_deg)
        || report.draft_deg != report.recipe.draft_deg
    {
        return Err("回读拔模角与方案不符".into());
    }
    if report.recipe.draft_deg > 0. {
        // Side-face normals measure the perpendicular taper even at a
        // mitred corner. Select walls meeting the original bottom rim,
        // excluding horizontal caps and the separately cut through slot.
        let mut walls = 0;
        for (i, t) in mesh.iter().enumerate() {
            if !t.iter().any(|p| (p[2] - lo[2]).abs() < 1e-5)
                || t.iter().all(|p| (p[2] - lo[2]).abs() < 1e-5)
                || report.slot_probe.is_some_and(|c| {
                    t.iter()
                        .all(|p| (p[0] - c[0]).abs() <= 3.0001 && (p[1] - c[1]).abs() <= 1.5001)
                })
            {
                continue;
            }
            let n = m.triangle_normal_unnormalized(i);
            let measured = n.z.atan2(n.x.hypot(n.y)).to_degrees();
            if !measured.is_finite() || (measured - report.recipe.draft_deg as f64).abs() > 0.03 {
                return Err("回读拔模角与方案不符".into());
            }
            walls += 1;
        }
        if walls < 3 {
            return Err("没有足够的拔模侧壁证据".into());
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    fn block() -> Vec<Triangle> {
        triangles(&extrude(&Region::rect(58., 32.), 0., 12., 0.).unwrap())
    }
    fn l_shape() -> Vec<Triangle> {
        let r = Region {
            outer: vec![
                [0., 0.],
                [50., 0.],
                [50., 15.],
                [20., 15.],
                [20., 40.],
                [0., 40.],
            ],
            holes: Vec::new(),
        };
        triangles(&extrude(&r, 0., 8., 0.).unwrap())
    }
    #[test]
    fn rotated_draft_and_fillet_across_pi_are_measured_on_the_surface() {
        let a = std::f64::consts::FRAC_PI_4;
        let r = Region::rect(35., 35.)
            .transformed(|[x, y]| [a.cos() * x - a.sin() * y, a.sin() * x + a.cos() * y]);
        let input = triangles(&extrude(&r, 0., 12., 0.).unwrap());
        let mut recipe = Recipe::cnc(Method::Mold);
        recipe.draft_deg = 1.5;
        for radius in [0., 2.] {
            recipe.radius_mm = radius;
            let (out, mut report) = manufacture(&input, recipe).unwrap();
            verify(&out, &report).unwrap();
            report.draft_deg = 2.12;
            report.recipe.draft_deg = 2.12;
            assert!(verify(&out, &report).is_err());
        }
        let mut pts =
            [150_f64, 165., 180., 195., 210.].map(|v| [v.to_radians().cos(), v.to_radians().sin()]);
        order_arc(&mut pts, [0.; 2]);
        assert!(pts[0][1] > 0.49 && pts[4][1] < -0.49);
    }

    #[test]
    fn inward_shell_must_be_strictly_separated_on_all_sides() {
        let body = block();
        let cavity = |x: f64, z: f64| {
            let r = Region::rect(8., 8.).transformed(|[u, v]| [u + x, v]);
            let mut t = triangles(&extrude(&r, 2., z, 0.).unwrap());
            for f in &mut t {
                f.swap(0, 1);
            }
            t
        };
        assert!(encloses_void(&body, &cavity(24.99, 11.99)));
        assert!(!encloses_void(&body, &cavity(25., 11.99)));
        assert!(!encloses_void(&body, &cavity(0., 12.)));
        assert!(!encloses_void(&body, &cavity(0., 12.01)));
    }

    #[test]
    fn cnc_real_radius_and_preserve() {
        let input = l_shape();
        for method in [Method::FiveAxis, Method::ThreeAxisPreserve] {
            let (out, rep) = manufacture(&input, Recipe::cnc(method)).unwrap();
            assert_eq!(out, input);
            assert_eq!(rep.sharp_internal_edges, 1);
            assert_eq!(rep.setups, if method == Method::FiveAxis { 1 } else { 2 });
            assert!(rep.accessible());
        }
        let (out, rep) = manufacture(&input, Recipe::cnc(Method::ThreeAxisR3)).unwrap();
        assert_eq!(rep.radii.len(), 1);
        assert!((rep.radii[0].radius_mm - 3.).abs() < 0.01);
        assert!(rep.radii[0].internal);
        assert!(rep.accessible());
        assert_eq!(rep.sharp_internal_edges, 0);
        assert_ne!(out, input);
        let added = (9. - 9. * std::f64::consts::PI / 4.) * 8.;
        assert!((rep.volume_after_mm3 - rep.volume_before_mm3 - added).abs() < 0.3);
        assert!(verify(&input, &rep).is_err());
        assert!(manufacture(&block(), Recipe::cnc(Method::ThreeAxisR3)).is_err());
    }
    #[test]
    fn cnc_enlarges_small_fillet_from_tangent_lines() {
        let input = l_shape();
        let mut profile = section(&input, [0., 0., 0.], [50., 40., 8.]).unwrap();
        round(&mut profile, 1.2, 0., true).unwrap();
        let part = triangles(&extrude(&profile, 0., 8., 0.).unwrap());
        let before = corners(&part).unwrap();
        assert_eq!(before.undersize(3.), 1, "{before:?}");
        assert_eq!(before.fillets.len(), 1);
        assert!((before.fillets[0].radius_mm - 1.2).abs() < 0.001);
        for k in [Method::FiveAxis, Method::ThreeAxisPreserve] {
            assert_eq!(manufacture(&part, Recipe::cnc(k)).unwrap().0, part);
        }
        let (new, m) = manufacture(&part, Recipe::cnc(Method::ThreeAxisR3)).unwrap();
        let after = corners(&new).unwrap();
        assert_eq!(after.fillets.len(), 1);
        assert_eq!(after.undersize(3.), 0);
        assert!((after.fillets[0].radius_mm - 3.).abs() < 0.001);
        assert!((m.radii[0].center_mm[0] - 23.).abs() < 0.001);
        assert!(manufacture(&new, Recipe::cnc(Method::ThreeAxisR3)).is_err());
    }
    #[test]
    fn shell_and_slot_are_separate_operations() {
        let input = block();
        let mut recipe = Recipe::cnc(Method::Mold);
        let (_, base) = manufacture(&input, recipe).unwrap();
        assert_eq!(base.volume_before_mm3, 58. * 32. * 12.);
        recipe.shell_mm = 2.;
        let (shell, a) = manufacture(&input, recipe).unwrap();
        let proof = cavity::measure(&input, &shell, true, 2., 1.).unwrap();
        assert_eq!(proof.sides.len(), 2);
        assert!((proof.measured_part_mm - 2.).abs() < 0.0001);
        assert!(cavity::measure(&input, &input, true, 2., 1.).is_err());
        assert!(cavity::measure(&input, &shell, true, 1.9, 1.).is_err());
        assert!(cavity::measure(&input, &shell, false, 2., 1.).is_err());
        assert_eq!(a.wall_after_mm, Some(2.));
        assert_eq!(a.wall_before_mm, Some(12.));
        assert!((a.volume_after_mm3 - (58. * 32. * 12. - 54. * 28. * 10.)).abs() < 0.01);
        recipe.through = true;
        let (through, b) = manufacture(&input, recipe).unwrap();
        assert!(b.through_open);
        assert!((a.volume_after_mm3 - b.volume_after_mm3 - 36.).abs() < 0.02);
        assert_ne!(shell, through);
        assert!(verify(&shell, &b).is_err());
        recipe.radius_mm = 2.5;
        recipe.draft_deg = 1.5;
        let (fully_edited, c) = manufacture(&input, recipe).unwrap();
        assert_eq!(c.radii.len(), 4);
        assert!(c.through_open);
        assert!(
            c.accessible(),
            "{:?}",
            c.inaccessible_faces
                .iter()
                .take(3)
                .map(|&i| fully_edited[i as usize])
                .collect::<Vec<_>>()
        );
        recipe.shell_mm = 0.;
        assert!(manufacture(&input, recipe).is_err());
    }
}

#[path = "cavity.rs"]
pub mod cavity;

#[path = "wall.rs"]
pub mod wall;

/// Largest sampled displacement on the original outer profile. Inspect both
/// ends of each side wall. Top pockets and deliberate through slots are not
/// appearance measurements. This is not a visual quality guarantee.
pub fn rim_displacement(original: &[Triangle], finished: &[Triangle]) -> Result<f64, String> {
    if original == finished {
        return Ok(0.);
    }
    let (lo, hi) = bounds(original)?;
    let rim = section(original, lo, hi)?.outer;
    let bvh = Bvh::build(&indexed(finished)?);
    let mut peak = 0.0_f64;
    for i in 0..rim.len() {
        let a = rim[i];
        let b = rim[(i + 1) % rim.len()];
        for t in [0., 0.25, 0.5, 0.75] {
            for z in [lo[2], hi[2]] {
                let point = dvec3(a[0] + t * (b[0] - a[0]), a[1] + t * (b[1] - a[1]), z as f64);
                let (d, _, _) = bvh.closest(point).ok_or("无法复测外轮廓")?;
                peak = peak.max(d);
            }
        }
    }
    Ok(peak)
}
