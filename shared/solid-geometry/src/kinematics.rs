//! Phase 7 Pure-Rust URDF Multi-Joint Forward Kinematics (FK), Workspace Reach Envelope,
//! and Dynamic Self-Collision Sweep Engine.
//!
//! Zero external XML dependencies: parses standard ROS/URDF `<robot>`, `<link>`, `<joint>`,
//! `<origin xyz rpy>`, `<axis>`, `<limit>`, computes exact simultaneous multi-joint SE(3)
//! world delta matrices `Delta[link] = T(link, q) * T0(link)^-1`, sweeps joints across their
//! motion limits to detect NEW dynamic self-collisions (automatically separating pre-existing
//! zero-pose overlaps and skipping adjacent bearing pairs), and computes 3D reach envelopes.

use crate::Triangle;
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet, VecDeque};

// ============================================================================
// Minimal SE(3) 4x4 Rigid Transform Algebra (row-major f64, mm)
// ============================================================================

#[derive(Clone, Copy, Debug)]
pub struct Mat4(pub [[f64; 4]; 4]);

impl Mat4 {
    pub const IDENTITY: Self = Self([
        [1.0, 0.0, 0.0, 0.0],
        [0.0, 1.0, 0.0, 0.0],
        [0.0, 0.0, 1.0, 0.0],
        [0.0, 0.0, 0.0, 1.0],
    ]);

    pub fn from_xyz_rpy(xyz_mm: [f64; 3], rpy: [f64; 3]) -> Self {
        let (sr, cr) = rpy[0].sin_cos();
        let (sp, cp) = rpy[1].sin_cos();
        let (sy, cy) = rpy[2].sin_cos();
        // Intrinsic ZYX Euler = Rz(yaw) * Ry(pitch) * Rx(roll)
        Self([
            [cy * cp, cy * sp * sr - sy * cr, cy * sp * cr + sy * sr, xyz_mm[0]],
            [sy * cp, sy * sp * sr + cy * cr, sy * sp * cr - cy * sr, xyz_mm[1]],
            [-sp, cp * sr, cp * cr, xyz_mm[2]],
            [0.0, 0.0, 0.0, 1.0],
        ])
    }

    pub fn from_axis_angle(axis: [f64; 3], angle_rad: f64) -> Self {
        let len = (axis[0] * axis[0] + axis[1] * axis[1] + axis[2] * axis[2]).sqrt();
        if len < 1e-12 || angle_rad.abs() < 1e-12 {
            return Self::IDENTITY;
        }
        let (x, y, z) = (axis[0] / len, axis[1] / len, axis[2] / len);
        let (s, c) = angle_rad.sin_cos();
        let t = 1.0 - c;
        Self([
            [t * x * x + c, t * x * y - s * z, t * x * z + s * y, 0.0],
            [t * x * y + s * z, t * y * y + c, t * y * z - s * x, 0.0],
            [t * x * z - s * y, t * y * z + s * x, t * z * z + c, 0.0],
            [0.0, 0.0, 0.0, 1.0],
        ])
    }

    pub fn from_translation(t: [f64; 3]) -> Self {
        Self([
            [1.0, 0.0, 0.0, t[0]],
            [0.0, 1.0, 0.0, t[1]],
            [0.0, 0.0, 1.0, t[2]],
            [0.0, 0.0, 0.0, 1.0],
        ])
    }

    pub fn mul(self, rhs: Self) -> Self {
        let mut out = [[0.0; 4]; 4];
        for r in 0..4 {
            for c in 0..4 {
                out[r][c] = (0..4).map(|k| self.0[r][k] * rhs.0[k][c]).sum();
            }
        }
        Self(out)
    }

    /// Exact rigid-body SE(3) inverse (`R^T`, `-R^T t`).
    pub fn rigid_inverse(self) -> Self {
        let r = self.0;
        let t = [r[0][3], r[1][3], r[2][3]];
        let it0 = -(r[0][0] * t[0] + r[1][0] * t[1] + r[2][0] * t[2]);
        let it1 = -(r[0][1] * t[0] + r[1][1] * t[1] + r[2][1] * t[2]);
        let it2 = -(r[0][2] * t[0] + r[1][2] * t[1] + r[2][2] * t[2]);
        Self([
            [r[0][0], r[1][0], r[2][0], it0],
            [r[0][1], r[1][1], r[2][1], it1],
            [r[0][2], r[1][2], r[2][2], it2],
            [0.0, 0.0, 0.0, 1.0],
        ])
    }

    #[inline]
    pub fn transform_point(&self, p: [f32; 3]) -> [f32; 3] {
        let (x, y, z) = (p[0] as f64, p[1] as f64, p[2] as f64);
        let m = &self.0;
        [
            (m[0][0] * x + m[0][1] * y + m[0][2] * z + m[0][3]) as f32,
            (m[1][0] * x + m[1][1] * y + m[1][2] * z + m[1][3]) as f32,
            (m[2][0] * x + m[2][1] * y + m[2][2] * z + m[2][3]) as f32,
        ]
    }

    #[inline]
    pub fn transform_point64(&self, p: [f64; 3]) -> [f64; 3] {
        let m = &self.0;
        [
            m[0][0] * p[0] + m[0][1] * p[1] + m[0][2] * p[2] + m[0][3],
            m[1][0] * p[0] + m[1][1] * p[1] + m[1][2] * p[2] + m[1][3],
            m[2][0] * p[0] + m[2][1] * p[1] + m[2][2] * p[2] + m[2][3],
        ]
    }

    /// Convert to column-major f32 4x4 matrix in Makepad Y-up scene coordinates!
    /// Scene mapping: `ws = [(p.x - cx)*s, (p.z - cz)*s, -(p.y - cy)*s]`.
    pub fn to_makepad_world_delta(&self, asm_center_mm: [f32; 3], scale: f32) -> [f32; 16] {
        let s = scale as f64;
        let [cx, cy, cz] = asm_center_mm.map(f64::from);
        // P_world_to_scene: S * (x - cx, z - cz, -(y - cy))
        let to_scene = Self([
            [s, 0.0, 0.0, -cx * s],
            [0.0, 0.0, s, -cz * s],
            [0.0, -s, 0.0, cy * s],
            [0.0, 0.0, 0.0, 1.0],
        ]);
        let inv_s = if s.abs() > 1e-12 { 1.0 / s } else { 1.0 };
        let to_mm = Self([
            [inv_s, 0.0, 0.0, cx],
            [0.0, 0.0, -inv_s, cy],
            [0.0, inv_s, 0.0, cz],
            [0.0, 0.0, 0.0, 1.0],
        ]);
        let m = to_scene.mul(*self).mul(to_mm).0;
        // Makepad Mat4f is column-major!
        [
            m[0][0] as f32, m[1][0] as f32, m[2][0] as f32, m[3][0] as f32,
            m[0][1] as f32, m[1][1] as f32, m[2][1] as f32, m[3][1] as f32,
            m[0][2] as f32, m[1][2] as f32, m[2][2] as f32, m[3][2] as f32,
            m[0][3] as f32, m[1][3] as f32, m[2][3] as f32, m[3][3] as f32,
        ]
    }
}

// ============================================================================
// Pure-Rust URDF Kinematic Tree Model & Zero-Dependency Parser
// ============================================================================

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct UrdfJointSpec {
    pub name: String,
    pub kind: String, // "revolute" | "continuous" | "prismatic" | "fixed"
    pub parent: String,
    pub child: String,
    pub origin_xyz_mm: [f64; 3],
    pub origin_rpy_rad: [f64; 3],
    pub axis: [f64; 3],
    /// Lower limit in radians (revolute/continuous) or mm (prismatic)
    pub lower: f64,
    /// Upper limit in radians (revolute/continuous) or mm (prismatic)
    pub upper: f64,
}

impl UrdfJointSpec {
    pub fn is_movable(&self) -> bool {
        matches!(self.kind.as_str(), "revolute" | "continuous" | "prismatic")
    }

    pub fn display_value(&self, q: f64) -> String {
        if self.kind == "prismatic" {
            format!("{:.1} mm", q)
        } else {
            format!("{:.1}°", q.to_degrees())
        }
    }

    pub fn to_user_unit(&self, q: f64) -> f64 {
        let v = if self.kind == "prismatic" {
            q
        } else {
            q.to_degrees()
        };
        (v * 100.0).round() / 100.0
    }
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct UrdfKinematicsModel {
    pub robot_name: String,
    pub links: Vec<String>,
    pub joints: Vec<UrdfJointSpec>,
}

fn extract_attr<'a>(tag: &'a str, key: &str) -> Option<&'a str> {
    for quote in ['"', '\''] {
        let pat = format!("{key}={quote}");
        if let Some(pos) = tag.find(&pat) {
            let rest = &tag[pos + pat.len()..];
            if let Some(end) = rest.find(quote) {
                return Some(&rest[..end]);
            }
        }
    }
    None
}

fn parse_vec3_attr(tag: &str, key: &str, default: [f64; 3]) -> [f64; 3] {
    let Some(raw) = extract_attr(tag, key) else {
        return default;
    };
    let vals: Vec<f64> = raw
        .split_whitespace()
        .filter_map(|t| t.parse::<f64>().ok())
        .collect();
    if vals.len() >= 3 {
        [vals[0], vals[1], vals[2]]
    } else {
        default
    }
}

/// Strip XML comments `<!-- ... -->` cleanly.
fn strip_xml_comments(xml: &str) -> String {
    let mut out = String::with_capacity(xml.len());
    let mut rest = xml;
    while let Some(s) = rest.find("<!--") {
        out.push_str(&rest[..s]);
        if let Some(e) = rest[s + 4..].find("-->") {
            rest = &rest[s + 4 + e + 3..];
        } else {
            return out;
        }
    }
    out.push_str(rest);
    out
}

/// Parse URDF XML into a kinematic tree (`links` + `joints`) with zero external dependencies.
pub fn parse_urdf_kinematics(xml_raw: &str) -> Result<UrdfKinematicsModel, String> {
    let xml = strip_xml_comments(xml_raw);
    let mut model = UrdfKinematicsModel::default();
    let mut link_seen = HashSet::new();

    // Tokenize XML tags `<...>`
    let mut in_joint: Option<UrdfJointSpec> = None;
    let mut i = 0usize;
    let bytes = xml.as_bytes();
    while i < bytes.len() {
        let Some(lt) = xml[i..].find('<') else { break };
        let start = i + lt + 1;
        let Some(gt) = xml[start..].find('>') else { break };
        let tag = xml[start..start + gt].trim();
        i = start + gt + 1;
        if tag.is_empty() || tag.starts_with('?') || tag.starts_with('!') {
            continue;
        }
        if tag.starts_with('/') {
            let close_name = tag[1..].trim();
            if close_name == "joint" {
                if let Some(j) = in_joint.take() {
                    if !j.parent.is_empty() && !j.child.is_empty() {
                        model.joints.push(j);
                    }
                }
            }
            continue;
        }
        let self_closing = tag.ends_with('/');
        let tag_body = tag.trim_end_matches('/').trim();
        let name = tag_body
            .split(|c: char| c.is_whitespace())
            .next()
            .unwrap_or("");

        match name {
            "robot" => {
                if let Some(rn) = extract_attr(tag_body, "name") {
                    model.robot_name = rn.to_string();
                }
            }
            "link" if in_joint.is_none() => {
                if let Some(ln) = extract_attr(tag_body, "name") {
                    if link_seen.insert(ln.to_string()) {
                        model.links.push(ln.to_string());
                    }
                }
            }
            "joint" => {
                let jname = extract_attr(tag_body, "name").unwrap_or("").to_string();
                let jtype = extract_attr(tag_body, "type")
                    .unwrap_or("fixed")
                    .to_ascii_lowercase();
                let (def_lo, def_hi) = match jtype.as_str() {
                    "continuous" => (-std::f64::consts::PI, std::f64::consts::PI),
                    "revolute" => (-1.5707963, 1.5707963),
                    "prismatic" => (-50.0, 50.0),
                    _ => (0.0, 0.0),
                };
                let spec = UrdfJointSpec {
                    name: jname,
                    kind: jtype,
                    parent: String::new(),
                    child: String::new(),
                    origin_xyz_mm: [0.0; 3],
                    origin_rpy_rad: [0.0; 3],
                    axis: [1.0, 0.0, 0.0],
                    lower: def_lo,
                    upper: def_hi,
                };
                if !self_closing {
                    in_joint = Some(spec);
                }
            }
            "parent" => {
                if let Some(j) = &mut in_joint {
                    if let Some(p) = extract_attr(tag_body, "link") {
                        j.parent = p.to_string();
                    }
                }
            }
            "child" => {
                if let Some(j) = &mut in_joint {
                    if let Some(c) = extract_attr(tag_body, "link") {
                        j.child = c.to_string();
                    }
                }
            }
            "origin" => {
                if let Some(j) = &mut in_joint {
                    let xyz_m = parse_vec3_attr(tag_body, "xyz", [0.0; 3]);
                    j.origin_xyz_mm = [xyz_m[0] * 1000.0, xyz_m[1] * 1000.0, xyz_m[2] * 1000.0];
                    j.origin_rpy_rad = parse_vec3_attr(tag_body, "rpy", [0.0; 3]);
                }
            }
            "axis" => {
                if let Some(j) = &mut in_joint {
                    j.axis = parse_vec3_attr(tag_body, "xyz", [1.0, 0.0, 0.0]);
                }
            }
            "limit" => {
                if let Some(j) = &mut in_joint {
                    let scale = if j.kind == "prismatic" { 1000.0 } else { 1.0 };
                    if let Some(lo) = extract_attr(tag_body, "lower").and_then(|v| v.parse::<f64>().ok()) {
                        j.lower = lo * scale;
                    }
                    if let Some(hi) = extract_attr(tag_body, "upper").and_then(|v| v.parse::<f64>().ok()) {
                        j.upper = hi * scale;
                    }
                }
            }
            _ => {}
        }
    }

    if model.links.is_empty() && model.joints.is_empty() {
        return Err("URDF 中未解析到任何 link 或 joint".into());
    }
    Ok(model)
}

impl UrdfKinematicsModel {
    pub fn movable_joints(&self) -> Vec<&UrdfJointSpec> {
        self.joints.iter().filter(|j| j.is_movable()).collect()
    }

    /// Compute world-space SE(3) frame for every link at joint angles `q`.
    pub fn forward_kinematics(&self, q: &HashMap<String, f64>) -> HashMap<String, Mat4> {
        let mut children_map: HashMap<&str, Vec<&UrdfJointSpec>> = HashMap::new();
        let mut has_parent: HashSet<&str> = HashSet::new();
        for j in &self.joints {
            children_map.entry(j.parent.as_str()).or_default().push(j);
            has_parent.insert(j.child.as_str());
        }
        let mut frames: HashMap<String, Mat4> = HashMap::new();
        let mut queue: VecDeque<String> = VecDeque::new();
        for link in &self.links {
            if !has_parent.contains(link.as_str()) {
                frames.insert(link.clone(), Mat4::IDENTITY);
                queue.push_back(link.clone());
            }
        }
        if queue.is_empty() {
            if let Some(first) = self.links.first() {
                frames.insert(first.clone(), Mat4::IDENTITY);
                queue.push_back(first.clone());
            }
        }
        while let Some(cur) = queue.pop_front() {
            let parent_tf = frames[&cur];
            if let Some(js) = children_map.get(cur.as_str()) {
                for j in js {
                    let t_origin = Mat4::from_xyz_rpy(j.origin_xyz_mm, j.origin_rpy_rad);
                    let qv = q.get(&j.name).copied().unwrap_or(0.0);
                    let t_motion = match j.kind.as_str() {
                        "revolute" | "continuous" => Mat4::from_axis_angle(j.axis, qv),
                        "prismatic" => {
                            let len = (j.axis[0] * j.axis[0] + j.axis[1] * j.axis[1] + j.axis[2] * j.axis[2]).sqrt().max(1e-12);
                            Mat4::from_translation([
                                j.axis[0] / len * qv,
                                j.axis[1] / len * qv,
                                j.axis[2] / len * qv,
                            ])
                        }
                        _ => Mat4::IDENTITY,
                    };
                    let child_tf = parent_tf.mul(t_origin).mul(t_motion);
                    frames.insert(j.child.clone(), child_tf);
                    queue.push_back(j.child.clone());
                }
            }
        }
        frames
    }

    /// Compute exact world-space delta transform `Delta[link] = T(link, q) * T0(link)^-1`
    /// so zero-pose world meshes can be articulated directly by multiplying `Delta[link] * p_0`.
    pub fn delta_transforms(&self, q: &HashMap<String, f64>) -> HashMap<String, Mat4> {
        let zero = self.forward_kinematics(&HashMap::new());
        let posed = self.forward_kinematics(q);
        let mut out = HashMap::with_capacity(posed.len());
        for (link, tf) in posed {
            if let Some(t0) = zero.get(&link) {
                out.insert(link, tf.mul(t0.rigid_inverse()));
            }
        }
        out
    }

    /// Return topological link distance along the URDF kinematic tree (1 = direct parent-child bearing).
    pub fn link_tree_distance(&self, a: &str, b: &str) -> usize {
        if a == b {
            return 0;
        }
        let mut adj: HashMap<&str, Vec<&str>> = HashMap::new();
        for j in &self.joints {
            adj.entry(j.parent.as_str()).or_default().push(j.child.as_str());
            adj.entry(j.child.as_str()).or_default().push(j.parent.as_str());
        }
        let mut vis: HashSet<&str> = HashSet::new();
        let mut q = VecDeque::new();
        vis.insert(a);
        q.push_back((a, 0usize));
        while let Some((cur, d)) = q.pop_front() {
            if let Some(nbs) = adj.get(cur) {
                for &nb in nbs {
                    if nb == b {
                        return d + 1;
                    }
                    if vis.insert(nb) {
                        q.push_back((nb, d + 1));
                    }
                }
            }
        }
        99
    }

    /// Descendant links moved by a specific joint.
    pub fn descendant_links(&self, joint_name: &str) -> HashSet<String> {
        let mut out = HashSet::new();
        let Some(j) = self.joints.iter().find(|j| j.name == joint_name) else {
            return out;
        };
        let mut children_map: HashMap<&str, Vec<&str>> = HashMap::new();
        for jj in &self.joints {
            children_map.entry(jj.parent.as_str()).or_default().push(jj.child.as_str());
        }
        let mut q = VecDeque::new();
        out.insert(j.child.clone());
        q.push_back(j.child.as_str());
        while let Some(cur) = q.pop_front() {
            if let Some(cs) = children_map.get(cur) {
                for &c in cs {
                    if out.insert(c.to_string()) {
                        q.push_back(c);
                    }
                }
            }
        }
        out
    }
}

// ============================================================================
// Dynamic Multi-Joint Swept Collision & Workspace Reach Analysis
// ============================================================================

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct DynamicCollisionHit {
    pub joint_name: String,
    pub pose_value: f64,
    pub pose_unit: String,
    pub part_a: String,
    pub part_b: String,
    pub intersecting_tri_pairs: usize,
    pub contact_point_mm: [f32; 3],
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct JointSweepSummary {
    pub joint_name: String,
    pub kind: String,
    pub unit: String,
    pub lower: f64,
    pub upper: f64,
    pub poses_checked: usize,
    pub dynamic_collision_free: bool,
    pub colliding_poses_count: usize,
    pub first_collision: Option<DynamicCollisionHit>,
    pub recommended_safe_lower: f64,
    pub recommended_safe_upper: f64,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct WorkspaceReachEnvelope {
    pub link_name: String,
    pub max_reach_mm: f64,
    pub bbox_min_mm: [f32; 3],
    pub bbox_max_mm: [f32; 3],
    pub sample_count: usize,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct KinematicSweepReport {
    pub robot_name: String,
    pub movable_joint_count: usize,
    pub joints_swept: usize,
    pub total_poses_evaluated: usize,
    pub static_zero_pose_overlap_pairs: usize,
    pub dynamic_colliding_joint_count: usize,
    pub all_joints_collision_free: bool,
    pub joint_results: Vec<JointSweepSummary>,
    pub worst_collision_pose_rad_or_mm: HashMap<String, f64>,
    pub worst_colliding_parts: Vec<String>,
    pub reach_envelopes: Vec<WorkspaceReachEnvelope>,
}

/// Decimate high-poly visual meshes cleanly to <= 900 tris for sub-second multi-pose dynamic sweep!
fn decimate_for_sweep(tris: &[Triangle], max_tris: usize) -> Vec<Triangle> {
    if tris.len() <= max_tris {
        return tris.to_vec();
    }
    let stride = (tris.len() / max_tris).max(1);
    tris.iter().step_by(stride).copied().collect()
}

fn transform_tris_and_aabb(tris: &[Triangle], tf: &Mat4) -> (Vec<Triangle>, [f32; 3], [f32; 3]) {
    let mut lo = [f32::INFINITY; 3];
    let mut hi = [f32::NEG_INFINITY; 3];
    let mut out = Vec::with_capacity(tris.len());
    for t in tris {
        let p0 = tf.transform_point(t[0]);
        let p1 = tf.transform_point(t[1]);
        let p2 = tf.transform_point(t[2]);
        for p in [p0, p1, p2] {
            for k in 0..3 {
                lo[k] = lo[k].min(p[k]);
                hi[k] = hi[k].max(p[k]);
            }
        }
        out.push([p0, p1, p2]);
    }
    (out, lo, hi)
}

fn aabb_overlap(la: [f32; 3], ha: [f32; 3], lb: [f32; 3], hb: [f32; 3], shrink_mm: f32) -> bool {
    for k in 0..3 {
        if ha[k] - shrink_mm <= lb[k] + shrink_mm || hb[k] - shrink_mm <= la[k] + shrink_mm {
            return false;
        }
    }
    true
}

/// Match a Studio part_id to its owning URDF link name cleanly (handles `link_v1` / exact match).
pub fn resolve_part_link<'a>(model: &'a UrdfKinematicsModel, part_id: &str) -> Option<&'a str> {
    if let Some(l) = model.links.iter().find(|l| l.as_str() == part_id) {
        return Some(l.as_str());
    }
    // Strip `_v1`/`_v2` multi-visual suffix
    if let Some((stem, tail)) = part_id.rsplit_once("_v") {
        if tail.chars().all(|c| c.is_ascii_digit()) {
            if let Some(l) = model.links.iter().find(|l| l.as_str() == stem) {
                return Some(l.as_str());
            }
        }
    }
    model
        .links
        .iter()
        .filter(|l| part_id.starts_with(l.as_str()))
        .max_by_key(|l| l.len())
        .map(String::as_str)
}

/// Run full dynamic kinematic collision sweep across one or all movable joints in a URDF robot!
pub fn sweep_urdf_collisions(
    model: &UrdfKinematicsModel,
    part_meshes: &[(String, Vec<Triangle>)],
    target_joint: Option<&str>,
    steps_per_joint: usize,
    base_pose: &HashMap<String, f64>,
) -> Result<KinematicSweepReport, String> {
    let movable = model.movable_joints();
    if movable.is_empty() {
        return Err("URDF 中未找到可活动关节（revolute / continuous / prismatic）".into());
    }
    let steps = steps_per_joint.clamp(5, 36);

    // Prepare compact collision proxy meshes and map each part to its URDF link
    struct ProxyPart {
        part_id: String,
        link_name: String,
        tris: Vec<Triangle>,
        zero_lo: [f32; 3],
        zero_hi: [f32; 3],
    }
    let mut proxies: Vec<ProxyPart> = Vec::with_capacity(part_meshes.len());
    for (pid, tris) in part_meshes {
        if tris.is_empty() {
            continue;
        }
        let link = resolve_part_link(model, pid)
            .unwrap_or(pid.as_str())
            .to_string();
        let dec = decimate_for_sweep(tris, 650);
        let (_, lo, hi) = transform_tris_and_aabb(&dec, &Mat4::IDENTITY);
        proxies.push(ProxyPart {
            part_id: pid.clone(),
            link_name: link,
            tris: dec,
            zero_lo: lo,
            zero_hi: hi,
        });
    }

    // Identify baseline zero-pose overlapping pairs & adjacent bearing pairs (tree dist <= 1)
    let mut baseline_skip: HashSet<(usize, usize)> = HashSet::new();
    let mut static_overlap_cnt = 0usize;
    for i in 0..proxies.len() {
        for j in (i + 1)..proxies.len() {
            let dist = model.link_tree_distance(&proxies[i].link_name, &proxies[j].link_name);
            if dist <= 1 {
                baseline_skip.insert((i, j));
                continue;
            }
            if aabb_overlap(
                proxies[i].zero_lo,
                proxies[i].zero_hi,
                proxies[j].zero_lo,
                proxies[j].zero_hi,
                0.5,
            ) {
                let rep = crate::measure::check_assembly_interference(
                    &[
                        (proxies[i].part_id.clone(), proxies[i].tris.clone()),
                        (proxies[j].part_id.clone(), proxies[j].tris.clone()),
                    ],
                    0.5,
                );
                if !rep.interfering_pairs.is_empty() {
                    baseline_skip.insert((i, j));
                    static_overlap_cnt += 1;
                }
            }
        }
    }

    let targets: Vec<&UrdfJointSpec> = if let Some(jn) = target_joint.filter(|s| !s.trim().is_empty()) {
        let j = movable
            .iter()
            .copied()
            .find(|j| j.name == jn)
            .ok_or_else(|| format!("未找到活动关节：{jn}"))?;
        vec![j]
    } else {
        movable.clone()
    };

    let mut joint_results = Vec::with_capacity(targets.len());
    let mut total_poses = 0usize;
    let mut worst_pose: HashMap<String, f64> = base_pose.clone();
    let mut worst_parts: Vec<String> = Vec::new();
    let mut worst_tri_pairs = 0usize;

    for joint in &targets {
        let moved_links = model.descendant_links(&joint.name);
        let moved_flags: Vec<bool> = proxies
            .iter()
            .map(|p| moved_links.contains(&p.link_name))
            .collect();
        let unit = if joint.kind == "prismatic" { "mm" } else { "deg" }.to_string();

        let mut first_hit: Option<DynamicCollisionHit> = None;
        let mut colliding_poses = 0usize;
        let mut safe_lo = 0.0f64;
        let mut safe_hi = 0.0f64;
        let mut pos_blocked = false;
        let mut neg_blocked = false;

        // Sweep outward from 0.0 toward upper, then 0.0 toward lower so safe limits are contiguous!
        let half = (steps / 2).max(2);
        let mut sample_qs: Vec<(f64, bool)> = Vec::with_capacity(steps);
        for s in 1..=half {
            let frac = s as f64 / half as f64;
            if joint.upper > 1e-6 {
                sample_qs.push((joint.upper * frac, true));
            }
        }
        for s in 1..=half {
            let frac = s as f64 / half as f64;
            if joint.lower < -1e-6 {
                sample_qs.push((joint.lower * frac, false));
            }
        }

        for (qv, is_positive) in sample_qs {
            total_poses += 1;
            let mut q = base_pose.clone();
            q.insert(joint.name.clone(), qv);
            let deltas = model.delta_transforms(&q);

            let mut posed_tris: Vec<Option<(Vec<Triangle>, [f32; 3], [f32; 3])>> =
                vec![None; proxies.len()];
            let mut pose_hit: Option<DynamicCollisionHit> = None;

            for i in 0..proxies.len() {
                for j in (i + 1)..proxies.len() {
                    if moved_flags[i] == moved_flags[j] || baseline_skip.contains(&(i, j)) {
                        continue;
                    }
                    // Lazily transform only proxies involved in moving-vs-static pairs
                    if posed_tris[i].is_none() {
                        let tf = deltas
                            .get(&proxies[i].link_name)
                            .copied()
                            .unwrap_or(Mat4::IDENTITY);
                        posed_tris[i] = Some(transform_tris_and_aabb(&proxies[i].tris, &tf));
                    }
                    if posed_tris[j].is_none() {
                        let tf = deltas
                            .get(&proxies[j].link_name)
                            .copied()
                            .unwrap_or(Mat4::IDENTITY);
                        posed_tris[j] = Some(transform_tris_and_aabb(&proxies[j].tris, &tf));
                    }
                    let (ta, la, ha) = posed_tris[i].as_ref().unwrap();
                    let (tb, lb, hb) = posed_tris[j].as_ref().unwrap();
                    if !aabb_overlap(*la, *ha, *lb, *hb, 0.4) {
                        continue;
                    }
                    let rep = crate::measure::check_assembly_interference(
                        &[
                            (proxies[i].part_id.clone(), ta.clone()),
                            (proxies[j].part_id.clone(), tb.clone()),
                        ],
                        0.4,
                    );
                    if let Some(hit) = rep.interfering_pairs.first() {
                        let dyn_hit = DynamicCollisionHit {
                            joint_name: joint.name.clone(),
                            pose_value: joint.to_user_unit(qv),
                            pose_unit: unit.clone(),
                            part_a: hit.part_a.clone(),
                            part_b: hit.part_b.clone(),
                            intersecting_tri_pairs: hit.intersecting_tri_pairs,
                            contact_point_mm: hit.contact_point_mm,
                        };
                        if hit.intersecting_tri_pairs > worst_tri_pairs {
                            worst_tri_pairs = hit.intersecting_tri_pairs;
                            worst_pose = q.clone();
                            worst_parts = vec![hit.part_a.clone(), hit.part_b.clone()];
                        }
                        if pose_hit
                            .as_ref()
                            .is_none_or(|h| dyn_hit.intersecting_tri_pairs > h.intersecting_tri_pairs)
                        {
                            pose_hit = Some(dyn_hit);
                        }
                    }
                }
            }

            if let Some(hit) = pose_hit {
                colliding_poses += 1;
                if is_positive {
                    pos_blocked = true;
                } else {
                    neg_blocked = true;
                }
                if first_hit.is_none() {
                    first_hit = Some(hit);
                }
            } else if is_positive && !pos_blocked {
                safe_hi = qv;
            } else if !is_positive && !neg_blocked {
                safe_lo = qv;
            }
        }

        joint_results.push(JointSweepSummary {
            joint_name: joint.name.clone(),
            kind: joint.kind.clone(),
            unit,
            lower: joint.to_user_unit(joint.lower),
            upper: joint.to_user_unit(joint.upper),
            poses_checked: half * 2,
            dynamic_collision_free: colliding_poses == 0,
            colliding_poses_count: colliding_poses,
            first_collision: first_hit,
            recommended_safe_lower: joint.to_user_unit(safe_lo),
            recommended_safe_upper: joint.to_user_unit(safe_hi),
        });
    }

    // Compute 3D end-effector reach envelopes for leaf links (links with no child joints)
    let parent_set: HashSet<&str> = model.joints.iter().map(|j| j.parent.as_str()).collect();
    let leaf_links: Vec<String> = model
        .links
        .iter()
        .filter(|l| !parent_set.contains(l.as_str()))
        .take(4)
        .cloned()
        .collect();
    let mut reach_envelopes = Vec::new();
    for leaf in leaf_links {
        let mut lo = [f32::INFINITY; 3];
        let mut hi = [f32::NEG_INFINITY; 3];
        let mut max_r = 0.0f64;
        let mut cnt = 0usize;
        // Sample zero pose + extreme poses of each movable joint
        let mut poses = vec![HashMap::new()];
        for j in &movable {
            for frac in [-1.0, -0.5, 0.5, 1.0] {
                let mut q = HashMap::new();
                let v = if frac < 0.0 { j.lower * (-frac) } else { j.upper * frac };
                q.insert(j.name.clone(), v);
                poses.push(q);
            }
        }
        for q in poses {
            let fk = model.forward_kinematics(&q);
            if let Some(tf) = fk.get(&leaf) {
                let p = tf.transform_point64([0.0, 0.0, 0.0]);
                let r = (p[0] * p[0] + p[1] * p[1] + p[2] * p[2]).sqrt();
                max_r = max_r.max(r);
                for k in 0..3 {
                    lo[k] = lo[k].min(p[k] as f32);
                    hi[k] = hi[k].max(p[k] as f32);
                }
                cnt += 1;
            }
        }
        if cnt > 0 && lo[0].is_finite() {
            reach_envelopes.push(WorkspaceReachEnvelope {
                link_name: leaf,
                max_reach_mm: (max_r * 10.0).round() / 10.0,
                bbox_min_mm: lo.map(|v| (v * 10.0).round() / 10.0),
                bbox_max_mm: hi.map(|v| (v * 10.0).round() / 10.0),
                sample_count: cnt,
            });
        }
    }

    let dyn_bad = joint_results
        .iter()
        .filter(|r| !r.dynamic_collision_free)
        .count();

    Ok(KinematicSweepReport {
        robot_name: model.robot_name.clone(),
        movable_joint_count: movable.len(),
        joints_swept: joint_results.len(),
        total_poses_evaluated: total_poses,
        static_zero_pose_overlap_pairs: static_overlap_cnt,
        dynamic_colliding_joint_count: dyn_bad,
        all_joints_collision_free: dyn_bad == 0,
        joint_results,
        worst_collision_pose_rad_or_mm: worst_pose,
        worst_colliding_parts: worst_parts,
        reach_envelopes,
    })
}

// ============================================================================
// Phase 8: Kinematics-Coupled Multi-Body Gravity & Payload FEA Torque Solver
// ============================================================================

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct JointTorqueLoad {
    pub joint_name: String,
    pub kind: String,
    pub child_link: String,
    pub pose_value: f64,
    pub pose_unit: String,
    pub supported_link_count: usize,
    pub downstream_mass_kg: f64,
    pub payload_mass_kg: f64,
    pub moment_arm_mm: f64,
    /// Gravitational + payload torque projected onto the joint's motor/actuation axis (N·m).
    pub axis_gravity_torque_nm: f64,
    /// Full 3D structural bending/torsion moment magnitude at the joint housing (N·m).
    pub total_bending_moment_nm: f64,
    pub zero_pose_moment_nm: f64,
    pub moment_amplification_vs_zero: f64,
    pub equivalent_cantilever_load_kg: f64,
    pub critical_part_id: String,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct KinematicPoseFeaReport {
    pub robot_name: String,
    pub payload_kg: f64,
    pub total_assembly_mass_kg: f64,
    pub active_joint_count: usize,
    pub peak_joint_name: String,
    pub peak_axis_torque_nm: f64,
    pub peak_bending_moment_nm: f64,
    pub governing_equivalent_load_kg: f64,
    pub governing_part_id: String,
    pub worst_gravity_joint: String,
    pub worst_gravity_pose_deg: f64,
    pub worst_gravity_moment_nm: f64,
    pub joint_loads: Vec<JointTorqueLoad>,
}

fn mesh_mass_and_com(tris: &[Triangle], density_g_cm3: f64) -> (f64, [f64; 3]) {
    let mut vol6 = 0.0f64;
    let mut weighted_com = [0.0f64; 3];
    let mut lo = [f64::INFINITY; 3];
    let mut hi = [f64::NEG_INFINITY; 3];
    for t in tris {
        let a = t[0].map(f64::from);
        let b = t[1].map(f64::from);
        let c = t[2].map(f64::from);
        for p in [a, b, c] {
            for k in 0..3 {
                lo[k] = lo[k].min(p[k]);
                hi[k] = hi[k].max(p[k]);
            }
        }
        let cross = [
            b[1] * c[2] - b[2] * c[1],
            b[2] * c[0] - b[0] * c[2],
            b[0] * c[1] - b[1] * c[0],
        ];
        let v6 = a[0] * cross[0] + a[1] * cross[1] + a[2] * cross[2];
        vol6 += v6;
        for k in 0..3 {
            weighted_com[k] += v6 * (a[k] + b[k] + c[k]) * 0.25;
        }
    }
    let bbox_mid = if lo[0].is_finite() {
        [0.5 * (lo[0] + hi[0]), 0.5 * (lo[1] + hi[1]), 0.5 * (lo[2] + hi[2])]
    } else {
        [0.0, 0.0, 0.0]
    };
    let vol_mm3 = (vol6.abs() / 6.0).max(if lo[0].is_finite() {
        ((hi[0] - lo[0]) * (hi[1] - lo[1]) * (hi[2] - lo[2])).abs() * 0.12
    } else {
        0.0
    });
    let com = if vol6.abs() > 1e-6 {
        [
            weighted_com[0] / vol6,
            weighted_com[1] / vol6,
            weighted_com[2] / vol6,
        ]
    } else {
        bbox_mid
    };
    // mm^3 -> cm^3 (/1000) * g/cm^3 -> g -> kg (/1000)
    let mass_kg = (vol_mm3 * 1e-6 * density_g_cm3.max(0.2)).max(0.002);
    (mass_kg, com)
}

fn cross64(a: [f64; 3], b: [f64; 3]) -> [f64; 3] {
    [
        a[1] * b[2] - a[2] * b[1],
        a[2] * b[0] - a[0] * b[2],
        a[0] * b[1] - a[1] * b[0],
    ]
}

fn rot_vec(m: &Mat4, v: [f64; 3]) -> [f64; 3] {
    let r = &m.0;
    [
        r[0][0] * v[0] + r[0][1] * v[1] + r[0][2] * v[2],
        r[1][0] * v[0] + r[1][1] * v[1] + r[1][2] * v[2],
        r[2][0] * v[0] + r[2][1] * v[1] + r[2][2] * v[2],
    ]
}

/// Compute exact multi-body gravity + payload joint reaction torques and pose-coupled FEA
/// equivalent load amplification across all movable URDF joints at the live pose!
pub fn analyze_pose_gravity_loads(
    model: &UrdfKinematicsModel,
    part_meshes_with_density: &[(String, Vec<Triangle>, f64)],
    pose_rad_or_mm: &HashMap<String, f64>,
    payload_kg: f64,
) -> Result<KinematicPoseFeaReport, String> {
    const G: f64 = 9.80665;
    let movable = model.movable_joints();
    if movable.is_empty() {
        return Err("URDF 中未找到可活动关节，无法执行运动学耦合受力求解".into());
    }
    let payload = payload_kg.clamp(0.0, 20.0);

    struct BodyMass {
        part_id: String,
        link_name: String,
        mass_kg: f64,
        zero_com_mm: [f64; 3],
    }

    let mut bodies: Vec<BodyMass> = Vec::with_capacity(part_meshes_with_density.len());
    let mut total_mass_kg = 0.0f64;
    for (pid, tris, dens) in part_meshes_with_density {
        if tris.is_empty() {
            continue;
        }
        let link = resolve_part_link(model, pid)
            .unwrap_or(pid.as_str())
            .to_string();
        let (mass_kg, com) = mesh_mass_and_com(tris, *dens);
        total_mass_kg += mass_kg;
        bodies.push(BodyMass {
            part_id: pid.clone(),
            link_name: link,
            mass_kg,
            zero_com_mm: com,
        });
    }

    let eval_joint_moment = |j: &UrdfJointSpec,
                             desc: &HashSet<String>,
                             pose: &HashMap<String, f64>,
                             include_payload: f64|
     -> (f64, f64, f64, f64, f64, String) {
        let fk = model.forward_kinematics(pose);
        let deltas = model.delta_transforms(pose);
        let child_tf = fk.get(&j.child).copied().unwrap_or(Mat4::IDENTITY);
        let pivot_mm = child_tf.transform_point64([0.0, 0.0, 0.0]);
        let axis_w = rot_vec(&child_tf, j.axis);
        let ax_len = (axis_w[0] * axis_w[0] + axis_w[1] * axis_w[1] + axis_w[2] * axis_w[2])
            .sqrt()
            .max(1e-9);
        let axis_u = [axis_w[0] / ax_len, axis_w[1] / ax_len, axis_w[2] / ax_len];

        let mut tau = [0.0f64; 3];
        let mut down_mass = 0.0f64;
        let mut farthest_dist_mm = 0.0f64;
        let mut farthest_pt_mm = pivot_mm;
        let mut critical_part = j.child.clone();

        for b in &bodies {
            if !desc.contains(&b.link_name) {
                continue;
            }
            let dtf = deltas.get(&b.link_name).copied().unwrap_or(Mat4::IDENTITY);
            let p_mm = dtf.transform_point64(b.zero_com_mm);
            let r_m = [
                (p_mm[0] - pivot_mm[0]) * 1e-3,
                (p_mm[1] - pivot_mm[1]) * 1e-3,
                (p_mm[2] - pivot_mm[2]) * 1e-3,
            ];
            let f_n = [0.0, 0.0, -b.mass_kg * G];
            let t_i = cross64(r_m, f_n);
            for k in 0..3 {
                tau[k] += t_i[k];
            }
            down_mass += b.mass_kg;
            let dist = ((p_mm[0] - pivot_mm[0]).powi(2)
                + (p_mm[1] - pivot_mm[1]).powi(2)
                + (p_mm[2] - pivot_mm[2]).powi(2))
            .sqrt();
            if dist >= farthest_dist_mm {
                farthest_dist_mm = dist;
                farthest_pt_mm = p_mm;
            }
            if b.link_name == j.child {
                critical_part = b.part_id.clone();
            }
        }

        // Apply external payload at the farthest downstream end-effector point (when subtree has >= 2 links)
        let eff_payload = if desc.len() >= 2 && include_payload > 0.0 {
            include_payload
        } else {
            0.0
        };
        if eff_payload > 0.0 {
            let r_m = [
                (farthest_pt_mm[0] - pivot_mm[0]) * 1e-3,
                (farthest_pt_mm[1] - pivot_mm[1]) * 1e-3,
                (farthest_pt_mm[2] - pivot_mm[2]) * 1e-3,
            ];
            let t_p = cross64(r_m, [0.0, 0.0, -eff_payload * G]);
            for k in 0..3 {
                tau[k] += t_p[k];
            }
        }

        let axis_torque = (tau[0] * axis_u[0] + tau[1] * axis_u[1] + tau[2] * axis_u[2]).abs();
        let total_bending = (tau[0] * tau[0] + tau[1] * tau[1] + tau[2] * tau[2]).sqrt();
        let tot_m = (down_mass + eff_payload).max(1e-6);
        let horiz_arm_mm = (total_bending / (tot_m * G)) * 1000.0;
        (
            down_mass,
            eff_payload,
            horiz_arm_mm,
            axis_torque,
            total_bending,
            critical_part,
        )
    };

    let zero_pose: HashMap<String, f64> = HashMap::new();
    let mut joint_loads = Vec::with_capacity(movable.len());
    let mut worst_grav_joint = movable[0].name.clone();
    let mut worst_grav_deg = 0.0f64;
    let mut worst_grav_nm = 0.0f64;

    for j in &movable {
        let desc = model.descendant_links(&j.name);
        let (dm, ep, arm_mm, ax_nm, bend_nm, crit_pid) =
            eval_joint_moment(j, &desc, pose_rad_or_mm, payload);
        let (_, _, _, _, zero_nm, _) = eval_joint_moment(j, &desc, &zero_pose, payload);
        let amp = if zero_nm > 1e-4 {
            (bend_nm / zero_nm).clamp(0.1, 25.0)
        } else if bend_nm > 1e-4 {
            2.0
        } else {
            1.0
        };
        // Equivalent cantilever load on a 120mm nominal structural lever arm + self-weight contribution
        let equiv_kg = ((bend_nm / (G * 0.12)).max(payload + dm * 0.5)).clamp(0.1, 20.0);
        let q_cur = pose_rad_or_mm.get(&j.name).copied().unwrap_or(0.0);
        let unit = if j.kind == "prismatic" { "mm" } else { "deg" }.to_string();

        // Also sample 5 canonical angles to discover the worst-case gravity pose for this joint!
        for frac in [-1.0, -0.5, 0.0, 0.5, 1.0] {
            let qv = if frac < 0.0 {
                j.lower * (-frac)
            } else {
                j.upper * frac
            };
            let mut probe = pose_rad_or_mm.clone();
            probe.insert(j.name.clone(), qv);
            let (_, _, _, _, p_nm, _) = eval_joint_moment(j, &desc, &probe, payload);
            if p_nm > worst_grav_nm {
                worst_grav_nm = p_nm;
                worst_grav_joint = j.name.clone();
                worst_grav_deg = j.to_user_unit(qv);
            }
        }

        let r2 = |v: f64| (v * 100.0).round() / 100.0;
        let r3 = |v: f64| (v * 1000.0).round() / 1000.0;
        joint_loads.push(JointTorqueLoad {
            joint_name: j.name.clone(),
            kind: j.kind.clone(),
            child_link: j.child.clone(),
            pose_value: j.to_user_unit(q_cur),
            pose_unit: unit,
            supported_link_count: desc.len(),
            downstream_mass_kg: r3(dm),
            payload_mass_kg: r3(ep),
            moment_arm_mm: (arm_mm * 10.0).round() / 10.0,
            axis_gravity_torque_nm: r3(ax_nm),
            total_bending_moment_nm: r3(bend_nm),
            zero_pose_moment_nm: r3(zero_nm),
            moment_amplification_vs_zero: r2(amp),
            equivalent_cantilever_load_kg: r2(equiv_kg),
            critical_part_id: crit_pid,
        });
    }

    joint_loads.sort_by(|a, b| {
        b.total_bending_moment_nm
            .partial_cmp(&a.total_bending_moment_nm)
            .unwrap_or(std::cmp::Ordering::Equal)
    });
    let top = &joint_loads[0];
    Ok(KinematicPoseFeaReport {
        robot_name: model.robot_name.clone(),
        payload_kg: (payload * 100.0).round() / 100.0,
        total_assembly_mass_kg: (total_mass_kg * 1000.0).round() / 1000.0,
        active_joint_count: pose_rad_or_mm.len(),
        peak_joint_name: top.joint_name.clone(),
        peak_axis_torque_nm: top.axis_gravity_torque_nm,
        peak_bending_moment_nm: top.total_bending_moment_nm,
        governing_equivalent_load_kg: top.equivalent_cantilever_load_kg,
        governing_part_id: top.critical_part_id.clone(),
        worst_gravity_joint: worst_grav_joint,
        worst_gravity_pose_deg: worst_grav_deg,
        worst_gravity_moment_nm: (worst_grav_nm * 1000.0).round() / 1000.0,
        joint_loads,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn box_tris(lo: [f32; 3], hi: [f32; 3]) -> Vec<Triangle> {
        let v = [
            [lo[0], lo[1], lo[2]],
            [hi[0], lo[1], lo[2]],
            [hi[0], hi[1], lo[2]],
            [lo[0], hi[1], lo[2]],
            [lo[0], lo[1], hi[2]],
            [hi[0], lo[1], hi[2]],
            [hi[0], hi[1], hi[2]],
            [lo[0], hi[1], hi[2]],
        ];
        let faces = [
            [0, 2, 1], [0, 3, 2],
            [4, 5, 6], [4, 6, 7],
            [0, 1, 5], [0, 5, 4],
            [2, 3, 7], [2, 7, 6],
            [0, 4, 7], [0, 7, 3],
            [1, 2, 6], [1, 6, 5],
        ];
        faces.into_iter().map(|f| [v[f[0]], v[f[1]], v[f[2]]]).collect()
    }

    #[test]
    fn urdf_kinematics_detects_dynamic_arm_to_wall_collision_and_computes_safe_limit() {
        let urdf = r#"<?xml version="1.0"?>
<robot name="test_arm">
  <link name="base_link"/>
  <link name="wall_guard"/>
  <link name="shoulder"/>
  <link name="forearm"/>
  <joint name="wall_fixed" type="fixed">
    <parent link="base_link"/><child link="wall_guard"/>
    <origin xyz="0 0 0" rpy="0 0 0"/>
  </joint>
  <joint name="j_shoulder" type="revolute">
    <parent link="base_link"/><child link="shoulder"/>
    <origin xyz="0 0 0.05" rpy="0 0 0"/>
    <axis xyz="0 0 1"/>
    <limit lower="-1.570796" upper="1.570796"/>
  </joint>
  <joint name="j_elbow" type="fixed">
    <parent link="shoulder"/><child link="forearm"/>
    <origin xyz="0.10 0 0" rpy="0 0 0"/>
  </joint>
</robot>"#;
        let model = parse_urdf_kinematics(urdf).unwrap();
        assert_eq!(model.movable_joints().len(), 1);

        // Zero pose: forearm extends along +X [60..140, -10..10, 40..60];
        // wall_guard sits at +Y [-20..20, 65..120, 30..70] -> clear at 0°, collides when j_shoulder rotates +90°!
        let meshes = vec![
            ("base_link".into(), box_tris([-40.0, -40.0, 0.0], [40.0, 40.0, 30.0])),
            ("wall_guard".into(), box_tris([-20.0, 65.0, 30.0], [20.0, 120.0, 70.0])),
            ("shoulder".into(), box_tris([-15.0, -15.0, 35.0], [60.0, 15.0, 65.0])),
            ("forearm".into(), box_tris([60.0, -10.0, 40.0], [140.0, 10.0, 60.0])),
        ];

        let rep = sweep_urdf_collisions(&model, &meshes, None, 12, &HashMap::new()).unwrap();
        assert_eq!(rep.joints_swept, 1);
        assert!(!rep.all_joints_collision_free, "Expected forearm to collide with wall_guard at positive angle!");
        let jr = &rep.joint_results[0];
        assert!(!jr.dynamic_collision_free);
        let hit = jr.first_collision.as_ref().unwrap();
        assert!(hit.pose_value > 20.0 && hit.pose_value <= 90.5, "hit_deg={}", hit.pose_value);
        assert!(jr.recommended_safe_upper < hit.pose_value, "safe_upper={} hit={}", jr.recommended_safe_upper, hit.pose_value);
        assert!((jr.recommended_safe_lower - (-90.0)).abs() < 1.0, "negative side should stay clear!");
        assert!(!rep.reach_envelopes.is_empty());
    }

    #[test]
    fn urdf_kinematics_gravity_torque_peaks_when_arm_horizontal() {
        let urdf = r#"<?xml version="1.0"?>
<robot name="pitch_arm">
  <link name="base_link"/>
  <link name="upper_arm"/>
  <link name="hand"/>
  <joint name="shoulder_pitch" type="revolute">
    <parent link="base_link"/><child link="upper_arm"/>
    <origin xyz="0 0 0.10" rpy="0 0 0"/>
    <axis xyz="0 1 0"/>
    <limit lower="-1.570796" upper="1.570796"/>
  </joint>
  <joint name="wrist_fixed" type="fixed">
    <parent link="upper_arm"/><child link="hand"/>
    <origin xyz="0 0 0.25" rpy="0 0 0"/>
  </joint>
</robot>"#;
        let model = parse_urdf_kinematics(urdf).unwrap();
        // Vertical arm at 0 deg: extends straight up along +Z (0 moment arm -> ~0 N·m!)
        let parts = vec![
            ("base_link".into(), box_tris([-40.0, -40.0, 0.0], [40.0, 40.0, 100.0]), 1.25),
            ("upper_arm".into(), box_tris([-15.0, -15.0, 100.0], [15.0, 15.0, 320.0]), 2.70),
            ("hand".into(), box_tris([-15.0, -15.0, 320.0], [15.0, 15.0, 380.0]), 1.25),
        ];
        let zero_rep = analyze_pose_gravity_loads(&model, &parts, &HashMap::new(), 1.0).unwrap();
        let mut horiz = HashMap::new();
        horiz.insert("shoulder_pitch".into(), std::f64::consts::FRAC_PI_2);
        let horiz_rep = analyze_pose_gravity_loads(&model, &parts, &horiz, 1.0).unwrap();

        assert!(
            zero_rep.peak_axis_torque_nm < 0.05,
            "Vertical arm should have ~0 gravity torque, got {}",
            zero_rep.peak_axis_torque_nm
        );
        // Horizontal 250mm arm holding 1 kg payload + ~0.5 kg AL6061 arm -> > 2.5 N·m!
        assert!(
            horiz_rep.peak_axis_torque_nm > 2.5,
            "Horizontal arm should have >2.5 N·m gravity torque, got {}",
            horiz_rep.peak_axis_torque_nm
        );
        assert!(horiz_rep.governing_equivalent_load_kg > zero_rep.governing_equivalent_load_kg);
    }
}
