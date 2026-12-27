//! Discrete ball-end reachability on an oriented workpiece, in millimetres.
//!
//! Each contact is on an actual triangle. At that contact the ball centre
//! is P + r*N. Its swept volume along the outward approach consists of a
//! ball and a semi-infinite cylinder. A second cylinder at the shoulder
//! models the swept holder. These tests cover the whole approach stroke
//! through the final part at the sampled sites. No fixtures, spindle body,
//! remaining stock, or travel between sites are assumed to be verified.
mod features;
use super::dfm::{digest, Method};
use super::{Point, Triangle};
pub use features::{Access, FeatureAccess, FeatureKind};
use makepad_csg_math::{dvec3, Vec3d};
use makepad_csg_mesh::bvh::closest_on_tri;
use serde::{Deserialize, Serialize};

const STICKOUT: f64 = 25.;
const HOLDER_R: f64 = 10.;
// Chord error of the R3 tessellation and float32 file conversion.
const CONTACT_TOL: f64 = 0.010;
const MAX_A: f64 = 110.;
const PREVIEW_LIMIT: usize = 160;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Obstruction {
    Cutter,
    Holder,
    Axis,
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Contact {
    pub face: u32,
    pub setup: u8,
    pub surface_mm: Point,
    pub ball_center_mm: Point,
    pub retract_center_mm: Point,
    pub approach: Point,
    pub a_deg: f32,
    pub c_deg: f32,
    pub obstruction: Option<Obstruction>,
    pub hit_face: Option<u32>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Survey {
    pub mesh_sha256: String,
    pub method: Method,
    pub diameter_mm: f32,
    pub stickout_mm: f32,
    pub holder_diameter_mm: f32,
    pub tolerance_mm: f32,
    pub max_table_tilt_deg: f32,
    pub checked_faces: usize,
    pub planar_section: bool,
    /// Per-feature observations on the current mesh. Edge contacts can
    /// overlap. The full surface totals count each site exactly once.
    pub features: Vec<FeatureAccess>,
    pub sites: usize,
    pub cutter_blocked: usize,
    pub holder_blocked: usize,
    pub axis_blocked: usize,
    pub blocked_faces: Vec<u32>,
    pub setup_sites: [usize; 2],
    /// Independent retract/contact strokes. No inter-stroke moves.
    pub preview: Vec<Contact>,
}
impl Survey {
    pub fn passed(&self) -> bool {
        self.sites > 0
            && self.cutter_blocked + self.holder_blocked + self.axis_blocked == 0
            && self.features.iter().all(FeatureAccess::passed)
    }
    pub fn feature_table(&self) -> String {
        use std::fmt::Write;
        let mut sheet = String::new();
        let scope = if self.planar_section {
            "等截面孔、内圆角和竖向内尖角"
        } else {
            "非等截面，仅识别竖向内尖角，其他特征待核"
        };
        let _ = writeln!(
            sheet,
            "### 特征复核 · {scope}\n\n网格 {} · 面编号从 0 开始。各特征按相邻面归属，局部计数可能重叠。\n",
            self.mesh_sha256
        );
        if self.features.is_empty() {
            sheet.push_str("未识别到上述特征，详见全表面进退刀采样。\n");
        } else {
            sheet.push_str("| 特征 (mm) | 圆心或低端点 XYZ (mm) | 覆盖段 | 面数 | 装夹 1 / 2 点数 | 刀具 / 刀柄 / 轴限受阻 | 样本面 | 结论 |\n|---|---|---|---|---|---|---|---|\n");
            for f in &self.features {
                let [x, y, z] = f.reference_mm;
                let sample = f
                    .contact
                    .map_or_else(|| "缺失".into(), |s| format!("#{}", s.face));
                let _ = writeln!(
                    sheet,
                    "| {} | {x:.3}, {y:.3}, {z:.3} | {}/{} | {} | {} / {} | {} / {} / {} | {} | {} |",
                    f.label(),
                    f.covered_segments,
                    f.required_segments,
                    f.faces.len(),
                    f.setup_sites[0],
                    f.setup_sites[1],
                    f.cutter_blocked,
                    f.holder_blocked,
                    f.axis_blocked,
                    sample,
                    f.result()
                );
            }
        }
        sheet
    }
    pub fn description(&self) -> String {
        format!(
            "{} 点 · 刀具 {} / 刀柄 {} / 轴限 {} 处受阻",
            self.sites, self.cutter_blocked, self.holder_blocked, self.axis_blocked
        )
    }
}

fn v(p: Point) -> Vec3d {
    dvec3(p[0] as f64, p[1] as f64, p[2] as f64)
}
fn point(p: Vec3d) -> Point {
    [p.x as f32, p.y as f32, p.z as f32]
}
fn components(p: Vec3d) -> [f64; 3] {
    [p.x, p.y, p.z]
}

type Face = [Vec3d; 3];

#[derive(Clone, Copy)]
struct Box3 {
    lo: Vec3d,
    hi: Vec3d,
}
impl Box3 {
    fn cover(&mut self, p: Vec3d) {
        self.lo = self.lo.min(p);
        self.hi = self.hi.max(p);
    }
    fn support(self, n: Vec3d) -> Vec3d {
        dvec3(
            if n.x > 0. { self.hi.x } else { self.lo.x },
            if n.y > 0. { self.hi.y } else { self.lo.y },
            if n.z > 0. { self.hi.z } else { self.lo.z },
        )
    }
    fn meets(self, origin: Vec3d, dir: Vec3d, r: f64) -> bool {
        let p = components(self.lo - origin);
        let q = components(self.hi - origin);
        let d = components(dir);
        let mut near = 0.0_f64;
        let mut far = f64::INFINITY;
        for j in 0..3 {
            if d[j].abs() < 1e-12 {
                if p[j] > r || q[j] < -r {
                    return false;
                }
            } else {
                let a = (p[j] - r) / d[j];
                let b = (q[j] + r) / d[j];
                near = near.max(a.min(b));
                far = far.min(a.max(b));
                if near > far {
                    return false;
                }
            }
        }
        true
    }
}
struct Node {
    bbox: Box3,
    first: usize,
    end: usize,
    children: Option<[usize; 2]>,
}
struct Index {
    faces: Vec<Face>,
    order: Vec<usize>,
    nodes: Vec<Node>,
}
impl Index {
    fn new(mesh: &[Triangle]) -> Self {
        let mut tree = Self {
            faces: mesh.iter().map(|t| t.map(v)).collect(),
            order: (0..mesh.len()).collect(),
            nodes: vec![],
        };
        tree.build(0, mesh.len());
        tree
    }
    fn build(&mut self, first: usize, end: usize) -> usize {
        let p = self.faces[self.order[first]][0];
        let mut bbox = Box3 { lo: p, hi: p };
        for &i in &self.order[first..end] {
            for p in self.faces[i] {
                bbox.cover(p);
            }
        }
        let node = self.nodes.len();
        self.nodes.push(Node {
            bbox,
            first,
            end,
            children: None,
        });
        if end - first > 8 {
            let s = bbox.hi - bbox.lo;
            let k = if s.x >= s.y.max(s.z) {
                0
            } else if s.y >= s.z {
                1
            } else {
                2
            };
            let mid = (first + end) / 2;
            let center = |idx: usize| {
                let [a, b, c] = self.faces[idx];
                components(a + b + c)[k]
            };
            self.order[first..end].select_nth_unstable_by(mid - first, |&a, &b| {
                center(a).total_cmp(&center(b)).then(a.cmp(&b))
            });
            let children = [self.build(first, mid), self.build(mid, end)];
            self.nodes[node].children = Some(children);
        }
        node
    }
    fn hit(&self, idx: usize, tool: &Stroke, holder: bool) -> Option<u32> {
        let node = &self.nodes[idx];
        let (origin, r) = if holder {
            (tool.holder, HOLDER_R)
        } else {
            (tool.ball, tool.radius)
        };
        // With a tangent or outward stroke, a half-space on the material
        // side of the local tangent plane is clear of the swept ball.
        if !holder && (node.bbox.support(tool.normal) - tool.ball).dot(tool.normal) <= -r + CONTACT_TOL {
            return None;
        }
        if !node.bbox.meets(origin, tool.direction, r) {
            return None;
        }
        if let Some([left, right]) = node.children {
            return self
                .hit(left, tool, holder)
                .or_else(|| self.hit(right, tool, holder));
        }
        for &i in &self.order[node.first..node.end] {
            let t = self.faces[i];
            if !holder
                && t.iter()
                    .all(|&p| (p - origin).dot(tool.normal) <= -r + CONTACT_TOL)
            {
                continue;
            }
            let [a, b, c] = t;
            if !holder && closest_on_tri(origin, a, b, c).distance(origin) < r - CONTACT_TOL {
                return Some(i as u32);
            }
            if cylinder(t, origin, tool.direction, r - CONTACT_TOL) {
                return Some(i as u32);
            }
        }
        None
    }
}

// Clip to the axial half-space, then test the radial distance of the
// projected polygon. Edge minima also handle projections of zero area.
fn cylinder(t: Face, origin: Vec3d, d: Vec3d, r: f64) -> bool {
    let p = t.map(|q| q - origin);
    let heights = p.map(|q| q.dot(d));
    if heights.iter().all(|&z| z < 0.) {
        return false;
    }
    let mut polygon = [dvec3(0., 0., 0.); 4];
    let mut n = 0;
    for i in 0..3 {
        let j = (i + 1) % 3;
        let (h, g) = (heights[i], heights[j]);
        if h >= 0. {
            polygon[n] = p[i] - d * h;
            n += 1;
        }
        if (h >= 0.) != (g >= 0.) {
            polygon[n] = p[i] + (p[j] - p[i]) * (h / (h - g));
            n += 1;
        }
    }
    let mut pos = false;
    let mut neg = false;
    for i in 0..n {
        let a = polygon[i];
        let b = polygon[(i + 1) % n];
        let edge = b - a;
        let length2 = edge.dot(edge);
        let q = if length2 > 1e-22 {
            a + edge * ((-a.dot(edge) / length2).clamp(0., 1.))
        } else {
            a
        };
        if q.dot(q) < r * r {
            return true;
        }
        let side = a.cross(b).dot(d);
        if side > 1e-11 {
            pos = true;
        }
        if side < -1e-11 {
            neg = true;
        }
    }
    pos != neg
}

struct Stroke {
    ball: Vec3d,
    holder: Vec3d,
    radius: f64,
    normal: Vec3d,
    direction: Vec3d,
}
fn contact(tree: &Index, face: usize, site: Vec3d, n: Vec3d, method: Method, r: f64) -> Contact {
    let ball = site + n * r;
    let z = dvec3(0., 0., 1.);
    let five = method == Method::FiveAxis;
    let limit = MAX_A.to_radians();
    let mut best = None;
    let mut best_score = 0;
    let mut attempt = |d: Vec3d| -> bool {
        if n.dot(d) < -1e-7 || (five && d.z < limit.cos() - 1e-8) {
            return false;
        }
        let holder = ball + d * (STICKOUT - r);
        let tool = Stroke {
            ball,
            holder,
            radius: r,
            normal: n,
            direction: d,
        };
        let (status, other, score) = if let Some(other) = tree.hit(0, &tool, false) {
            (Some(Obstruction::Cutter), Some(other), 1)
        } else if let Some(other) = tree.hit(0, &tool, true) {
            (Some(Obstruction::Holder), Some(other), 2)
        } else {
            (None, None, 3)
        };
        if score > best_score {
            best_score = score;
            best = Some((d, status, other));
        }
        score == 3
    };
    // Prefer a face-normal orientation when the rotary table allows it.
    // Re-clamp for the opposite face on a fixed-axis mill (setup 2).
    let mut clear = five && attempt(n);
    if !clear {
        clear = attempt(z);
    }
    if !clear && !five {
        attempt(-z);
    }
    if !clear && five {
        'tilts: for angle in [limit, std::f64::consts::FRAC_PI_2, std::f64::consts::FRAC_PI_4] {
            for k in 0..8 {
                let phi = k as f64 * std::f64::consts::FRAC_PI_4;
                let d = dvec3(angle.sin() * phi.cos(), angle.sin() * phi.sin(), angle.cos());
                if attempt(d) {
                    break 'tilts;
                }
            }
        }
    }
    let (d, obstruction, hit_face) = best.unwrap_or((z, Some(Obstruction::Axis), None));
    let a = if five {
        d.z.clamp(-1., 1.).acos().to_degrees()
    } else {
        0.
    };
    let c = if five && d.x.hypot(d.y) > 1e-9 {
        d.x.atan2(d.y).to_degrees().rem_euclid(360.)
    } else {
        0.
    };
    let above = (tree.nodes[0].bbox.support(d) - ball).dot(d);
    let retract = ball + d * (above + r + 6.).max(6.);
    Contact {
        face: face as u32,
        setup: if !five && d.z < 0. { 2 } else { 1 },
        surface_mm: point(site),
        ball_center_mm: point(ball),
        retract_center_mm: point(retract),
        approach: point(d),
        a_deg: a as f32,
        c_deg: c as f32,
        obstruction,
        hit_face,
    }
}

/// Probe the face centre and three sites near the triangle vertices. Every
/// triangle contributes, including the inside of bores and narrow slots.
/// The reduced list is used for display only. Counts use every site.
pub fn survey(mesh: &[Triangle], method: Method, diameter: f32) -> Result<Survey, String> {
    if method == Method::Mold || !(1.0..=20.).contains(&diameter) {
        return Err("Unsupported milling tool".into());
    }
    super::bounds(mesh)?;
    let tree = Index::new(mesh);
    let mut features = features::Features::new(mesh)?;
    let mut ids = Vec::new();
    let mut survey = Survey {
        mesh_sha256: digest(mesh),
        method,
        diameter_mm: diameter,
        stickout_mm: STICKOUT as f32,
        holder_diameter_mm: (HOLDER_R * 2.) as f32,
        tolerance_mm: CONTACT_TOL as f32,
        max_table_tilt_deg: if method == Method::FiveAxis {
            MAX_A as f32
        } else {
            0.
        },
        checked_faces: mesh.len(),
        planar_section: features.section,
        features: vec![],
        sites: 0,
        cutter_blocked: 0,
        holder_blocked: 0,
        axis_blocked: 0,
        blocked_faces: vec![],
        setup_sites: [0, 0],
        preview: vec![],
    };
    let mut first = [None; 3];
    let total = mesh.len() * 4;
    for (idx, &[a, b, c]) in tree.faces.iter().enumerate() {
        let normal = (b - a).cross(c - a);
        if normal.dot(normal) < 1e-22 {
            return Err(format!("Degenerate milling face {idx}"));
        }
        let n = normal.normalize();
        // A fitted bore or fillet has a radial normal. A tessellation
        // normal at the end of a chord would move the tool sideways and
        // manufacture a collision even on a constant-radius feature.
        let arc = features.associate(mesh[idx], n.z.abs() < 0.00001, &mut ids);
        let mid = (a + b + c) / 3.;
        let mut blocked = false;
        for p in [
            mid,
            mid * 0.15 + a * 0.85,
            mid * 0.15 + b * 0.85,
            mid * 0.15 + c * 0.85,
        ] {
            let normal = arc.map_or(n, |f| {
                let [x, y, _] = f.map(f64::from);
                dvec3(x - p.x, y - p.y, 0.).normalize()
            });
            let s = contact(&tree, idx, p, normal, method, diameter as f64 * 0.5);
            for &id in &ids {
                features.rows[id].record(s);
            }
            let cause = match s.obstruction {
                None => None,
                Some(Obstruction::Cutter) => {
                    survey.cutter_blocked += 1;
                    Some(0)
                }
                Some(Obstruction::Holder) => {
                    survey.holder_blocked += 1;
                    Some(1)
                }
                Some(Obstruction::Axis) => {
                    survey.axis_blocked += 1;
                    Some(2)
                }
            };
            blocked |= cause.is_some();
            if let Some(i) = cause {
                first[i].get_or_insert(s);
            }
            survey.setup_sites[(s.setup - 1) as usize] += 1;
            if (survey.sites + 1) * PREVIEW_LIMIT / total != survey.sites * PREVIEW_LIMIT / total {
                survey.preview.push(s);
            }
            survey.sites += 1;
        }
        if blocked {
            survey.blocked_faces.push(idx as u32);
        }
    }
    for s in first.into_iter().flatten() {
        if !survey.preview.iter().any(|q| q.obstruction == s.obstruction) {
            survey.preview.push(s);
        }
    }
    survey.features = features.finish(diameter * 0.5);
    survey.preview.sort_by_key(|p| (p.setup, p.face));
    Ok(survey)
}

#[cfg(test)]
mod tests {
    use super::*;
    use makepad_csg_cad::{extrude, Region};

    fn profile(region: Region, h: f64) -> Vec<Triangle> {
        let m = extrude(&[region], h, 0., false).unwrap();
        m.triangles
            .iter()
            .map(|t| t.map(|i| point(m.vertices[i as usize])))
            .collect()
    }
    fn bore(r: f64, h: f64) -> Vec<Triangle> {
        let mut solid = Region::rect(35., 32.);
        solid.holes.push(
            (0..64)
                .map(|i| {
                    let t = -(i as f64) * std::f64::consts::TAU / 64.;
                    [r * t.cos(), r * t.sin()]
                })
                .collect(),
        );
        profile(solid, h)
    }
    #[test]
    fn clips_projected_faces_without_missing_edge_or_interior_hits() {
        let x = dvec3(1., 0., 0.);
        let y = dvec3(0., 1., 0.);
        let z = dvec3(0., 0., 1.);
        let zero = z * 0.;
        assert!(cylinder([-x - y + z, x - y + z, y + z], zero, z, 0.1));
        assert!(!cylinder([-x - y - z, x - y - z, y - z], zero, z, 0.1));
        let wall = [x * 2. + z, x * 2. - z + y, x * 2. - z - y];
        assert!(cylinder(wall, zero, z, 2.01));
        assert!(!cylinder(wall, zero, z, 1.99));
        // A triangle can overlap the cylinder radially behind the shoulder.
        let slope = [x * 2. + z, y - z, -y - z];
        assert!(cylinder(slope, zero, z, 1.01));
        assert!(!cylinder(slope, zero, z, 0.99));
    }
    #[test]
    fn planar_clearance_contact_equations_and_fixture_flip() {
        let part = profile(Region::rect(58., 32.), 12.);
        for method in [Method::ThreeAxisPreserve, Method::FiveAxis] {
            let q = survey(&part, method, 6.).unwrap();
            assert!(
                q.passed(),
                "{:?}",
                q.preview.iter().find(|s| s.obstruction.is_some())
            );
            assert_eq!(q.sites, 48);
            assert_eq!(q.preview.len(), 48);
            for s in &q.preview {
                let [a, b, c] = part[s.face as usize].map(v);
                let n = (b - a).cross(c - a).normalize();
                let center = v(s.ball_center_mm);
                assert!(center.distance(v(s.surface_mm) + n * 3.) < 0.0001);
                let axis = v(s.approach);
                assert!(axis.dot(n) >= -1e-5);
                assert!((v(s.retract_center_mm) - center).normalize().distance(axis) < 1e-5);
                let (u, w) = (s.a_deg as f64).to_radians().sin_cos();
                let (a, b) = (s.c_deg as f64).to_radians().sin_cos();
                let local = dvec3(u * a, u * b, if s.setup == 2 { -w } else { w });
                assert!(local.distance(axis) < 1e-5);
                assert!(s.a_deg <= q.max_table_tilt_deg);
            }
            assert_eq!(q.setup_sites[1] > 0, method != Method::FiveAxis);
        }
    }
    #[test]
    fn a_narrow_bore_blocks_cutter_and_deep_bore_blocks_holder() {
        let narrow = bore(2., 10.);
        let q = survey(&narrow, Method::ThreeAxisPreserve, 6.).unwrap();
        assert!(q.cutter_blocked > 0 && !q.passed());
        assert_eq!(q.features.len(), 1);
        assert_eq!(q.features[0].status, Access::TooSmall);
        assert_eq!(q.features[0].kind, FeatureKind::Hole);
        assert_eq!(q.features[0].cutter_blocked, q.cutter_blocked);
        let small = survey(&narrow, Method::ThreeAxisPreserve, 3.).unwrap();
        assert!(
            small.passed(),
            "{:?}",
            small.preview.iter().find(|q| q.obstruction.is_some())
        );
        let wide = bore(5., 10.);
        let q = survey(&wide, Method::ThreeAxisPreserve, 6.).unwrap();
        assert!(q.passed(), "{}", q.description());
        assert_eq!(q.features[0].status, Access::SampledClear);
        let deep = bore(5., 80.);
        let q = survey(&deep, Method::ThreeAxisPreserve, 6.).unwrap();
        assert_eq!(q.cutter_blocked, 0);
        assert_eq!(q.features[0].status, Access::Blocked);
        assert_eq!(
            q.features[0].contact.unwrap().obstruction,
            Some(Obstruction::Holder)
        );
        // Outer walls on this tall prism can hit the holder too. Count
        // only the contacts indexed to the bore, then check the full part.
        let bore = &q.features[0];
        assert_eq!(bore.blocked(), 128);
        assert_eq!(bore.holder_blocked, 128);
        assert_eq!(q.holder_blocked, 136);
        assert_eq!(
            q.blocked_faces.iter().filter(|i| bore.faces.contains(i)).count(),
            128
        );
        assert!(q.blocked_faces.iter().any(|i| !bore.faces.contains(i)));
        assert!(!q.passed() && q.holder_blocked > 0);
        assert!(q
            .preview
            .iter()
            .any(|p| p.obstruction == Some(Obstruction::Holder) && p.hit_face.is_some()));
    }
    #[test]
    fn repeated_radii_and_small_hole_are_assessed_independently() {
        let mut solid = Region::rect(66., 36.);
        for (x, r) in [(-19., 5.), (0., 2.), (19., 5.)] {
            solid.holes.push(
                (0..48)
                    .map(|i| {
                        let t = -std::f64::consts::TAU * (i as f64) / 48.;
                        [x + r * t.cos(), r * t.sin()]
                    })
                    .collect(),
            );
        }
        let mesh = profile(solid, 10.);
        for method in [Method::FiveAxis, Method::ThreeAxisPreserve] {
            let q = survey(&mesh, method, 6.).unwrap();
            assert!(!q.passed());
            assert_eq!(q.features.len(), 3);
            let mut faces = std::collections::HashSet::new();
            let mut blocked = 0;
            for f in &q.features {
                assert_eq!(f.kind, FeatureKind::Hole);
                assert_eq!(f.faces.len(), 96);
                assert_eq!(f.covered_segments, 48);
                assert_eq!(f.setup_sites.iter().sum::<usize>(), 384);
                for &face in &f.faces {
                    assert!(faces.insert(face));
                    for p in mesh[face as usize] {
                        let [x, y, _] = f.reference_mm;
                        assert!(((p[0] - x).hypot(p[1] - y) - f.radius_mm).abs() < 0.002);
                    }
                }
                assert!(f.faces.contains(&f.contact.unwrap().face));
                if f.reference_mm[0].abs() < 1. {
                    assert_eq!(f.status, Access::TooSmall);
                    assert!(f.cutter_blocked > 0);
                    blocked += 1;
                } else {
                    assert_eq!(f.status, Access::SampledClear);
                }
            }
            assert_eq!(blocked, 1);
        }
        let mut map = features::Features::new(&mesh).unwrap();
        let mut ids = vec![];
        map.associate(mesh[0], true, &mut ids);
        assert!(map.finish(3.).iter().all(|f| f.status == Access::Incomplete));
    }
    #[test]
    fn round_the_reentrant_corner_before_crediting_clearance() {
        let part = profile(
            Region {
                outer: vec![[0., 0.], [50., 0.], [50., 15.], [20., 15.], [20., 40.], [0., 40.]],
                holes: Vec::new(),
            },
            8.,
        );
        let sharp = survey(&part, Method::ThreeAxisPreserve, 6.).unwrap();
        assert!(sharp.cutter_blocked > 0);
        let s = &sharp.features[0];
        assert_eq!(s.kind, FeatureKind::Sharp);
        assert_eq!(s.status, Access::TooSmall);
        assert_eq!(s.reference_mm, [20., 15., 0.]);
        assert_eq!(s.faces.len(), 2);
        assert_eq!(s.setup_sites.iter().sum::<usize>(), 8);
        assert!(s.cutter_blocked > 0);
        let (revised, _) =
            super::super::dfm::manufacture(&part, super::super::dfm::Recipe::cnc(Method::ThreeAxisR3))
                .unwrap();
        let q = survey(&revised, Method::ThreeAxisR3, 6.).unwrap();
        assert_eq!(q.features.len(), 1);
        let feature = &q.features[0];
        assert_eq!(feature.status, Access::SampledClear);
        assert_eq!(feature.kind, FeatureKind::Fillet);
        assert!((feature.radius_mm - 3.).abs() < 1.0e-3);
        assert_eq!(feature.required_segments, feature.radius_samples as usize - 1);
        assert_eq!(feature.covered_segments, feature.required_segments);
        assert_eq!(feature.faces.len(), feature.covered_segments * 2);
        assert_eq!(feature.setup_sites, [feature.faces.len() * 4, 0]);
        assert!(
            q.passed(),
            "{:?}",
            q.preview.iter().find(|p| p.obstruction.is_some())
        );
    }
}
