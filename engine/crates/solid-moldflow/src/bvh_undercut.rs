//! Tool 49 (`ADR-19`): Real Pure-Rust BVH-Accelerated Dual-Raycast Undercut Detector,
//! Wall-Thickness Raycaster, and Ejector Pin Whitening Stress Auditor.
//!
//! Operates universally on ANY `.stl` (binary or ASCII) or `SM3D` `.meshbin` (v1 meters or v2 mm)
//! with zero external dependencies and zero product-specific hardcoding.

#[path="ejector.rs"]
mod ejector;
#[path="surface_distance.rs"]
pub(crate) mod separation;
use crate::materials_db::resolve_mold_grade;
use solid_domain::{EjectorPinSpec, UndercutEjectorReport, UndercutPocketCluster};
use std::collections::{HashMap, VecDeque};
use std::path::Path;

/// Loaded unindexed triangle mesh in millimeter coordinates, ready for BVH & physics solvers.
#[derive(Debug, Clone)]
pub struct TriMeshMm {
    pub tris: Vec<[[f64; 3]; 3]>,
    pub normals: Vec<[f64; 3]>,
    pub areas: Vec<f64>,
    pub centroids: Vec<[f64; 3]>,
    pub bbox_min: [f64; 3],
    pub bbox_max: [f64; 3],
}

impl TriMeshMm {
    pub fn from_tris(tris: Vec<[[f64; 3]; 3]>) -> Result<Self, String> {
        if tris.is_empty() {
            return Err("Mesh contains zero triangles".to_string());
        }
        let mut normals = Vec::with_capacity(tris.len());
        let mut areas = Vec::with_capacity(tris.len());
        let mut centroids = Vec::with_capacity(tris.len());
        let mut bbox_min = [f64::INFINITY; 3];
        let mut bbox_max = [f64::NEG_INFINITY; 3];

        for &[p0, p1, p2] in &tris {
            for p in [p0, p1, p2] {
                if !p.iter().all(|v|v.is_finite()) {return Err("Non-finite mesh coordinate".into());}
                for k in 0..3 {
                    bbox_min[k] = bbox_min[k].min(p[k]);
                    bbox_max[k] = bbox_max[k].max(p[k]);
                }
            }
            let e1 = sub3(p1, p0);
            let e2 = sub3(p2, p0);
            let cr = cross3(e1, e2);
            let len = norm3(cr);
            let n = if len > 1e-12 {
                [cr[0] / len, cr[1] / len, cr[2] / len]
            } else {
                [0.0, 0.0, 1.0]
            };
            normals.push(n);
            areas.push(0.5 * len);
            centroids.push([
                (p0[0] + p1[0] + p2[0]) / 3.0,
                (p0[1] + p1[1] + p2[1]) / 3.0,
                (p0[2] + p1[2] + p2[2]) / 3.0,
            ]);
        }

        Ok(Self {
            tris,
            normals,
            areas,
            centroids,
            bbox_min,
            bbox_max,
        })
    }

    pub fn span_mm(&self) -> [f64; 3] {
        [
            (self.bbox_max[0] - self.bbox_min[0]).max(1e-3),
            (self.bbox_max[1] - self.bbox_min[1]).max(1e-3),
            (self.bbox_max[2] - self.bbox_min[2]).max(1e-3),
        ]
    }

    pub fn max_span_mm(&self) -> f64 {
        let s = self.span_mm();
        s[0].max(s[1]).max(s[2])
    }

    pub fn center_mm(&self) -> [f64; 3] {
        [
            0.5 * (self.bbox_min[0] + self.bbox_max[0]),
            0.5 * (self.bbox_min[1] + self.bbox_max[1]),
            0.5 * (self.bbox_min[2] + self.bbox_max[2]),
        ]
    }

    pub fn signed_volume_mm3(&self)->f64 {
        let c=self.center_mm();
        self.tris.iter().map(|[a,b,d]|dot3(sub3(*a,c),cross3(sub3(*b,c),sub3(*d,c)))/6.).sum()
    }

    pub fn surface_area_mm2(&self) -> f64 {
        self.areas.iter().sum()
    }
}

pub fn load_part_mesh(p: &solid_domain::PartNode) -> Result<TriMeshMm, String> {
    TriMeshMm::from_tris(solid_ingest::indexed_mesh::read_part_mm(p)?)
}

/// Load ANY `SM3D` `.meshbin` (v1 meters or v2 millimeters) or `.stl` (binary or ASCII) into `TriMeshMm`.
pub fn load_tri_mesh_mm(path: &Path) -> Result<TriMeshMm, String> {
    TriMeshMm::from_tris(solid_ingest::indexed_mesh::read_mm(path)?)
}

#[inline]
fn sub3(a: [f64; 3], b: [f64; 3]) -> [f64; 3] {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}

#[inline]
fn add3(a: [f64; 3], b: [f64; 3]) -> [f64; 3] {
    [a[0] + b[0], a[1] + b[1], a[2] + b[2]]
}

#[inline]
fn scale3(a: [f64; 3], s: f64) -> [f64; 3] {
    [a[0] * s, a[1] * s, a[2] * s]
}

#[inline]
fn dot3(a: [f64; 3], b: [f64; 3]) -> f64 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

#[inline]
fn cross3(a: [f64; 3], b: [f64; 3]) -> [f64; 3] {
    [
        a[1] * b[2] - a[2] * b[1],
        a[2] * b[0] - a[0] * b[2],
        a[0] * b[1] - a[1] * b[0],
    ]
}

#[inline]
fn norm3(a: [f64; 3]) -> f64 {
    dot3(a, a).sqrt()
}

// =============================================================================
// Pure-Rust Flat AABB BVH + Exact Möller–Trumbore Ray-Triangle Intersection
// =============================================================================

#[derive(Debug, Clone, Copy)]
struct Aabb {
    min: [f64; 3],
    max: [f64; 3],
}

impl Aabb {
    fn empty() -> Self {
        Self {
            min: [f64::INFINITY; 3],
            max: [f64::NEG_INFINITY; 3],
        }
    }

    fn expand_point(&mut self, p: [f64; 3]) {
        for k in 0..3 {
            self.min[k] = self.min[k].min(p[k]);
            self.max[k] = self.max[k].max(p[k]);
        }
    }

    fn expand_tri(&mut self, tri: &[[f64; 3]; 3]) {
        for &p in tri {
            self.expand_point(p);
        }
    }

    #[inline]
    fn intersect_ray(&self, orig: [f64; 3], dir: [f64; 3], t_min: f64, t_max: f64) -> bool {
        let mut tmin = t_min;
        let mut tmax = t_max;
        for k in 0..3 {
            // A parallel ray on either face lies inside the closed slab for
            // its entire length. Multiplying by a surrogate reciprocal loses
            // that case at the upper face. Divide directly for tiny slopes.
            if dir[k] == 0.0 {
                if orig[k] < self.min[k] || orig[k] > self.max[k] {
                    return false;
                }
                continue;
            }
            let t0 = (self.min[k] - orig[k]) / dir[k];
            let t1 = (self.max[k] - orig[k]) / dir[k];
            let (lo, hi) = if t0 <= t1 { (t0, t1) } else { (t1, t0) };
            tmin = tmin.max(lo);
            tmax = tmax.min(hi);
            if tmax < tmin {
                return false;
            }
        }
        true
    }
}

#[derive(Debug, Clone)]
struct BvhNode {
    bounds: Aabb,
    // Preorder traversal: a hit advances to the next node, a miss skips
    // this entire subtree. Traversal needs no per-ray stack or depth cap.
    after: usize,
    left: usize,
    right_or_count: usize,
    is_leaf: bool,
}

impl BvhNode {
    fn faces<'a>(&self, indices: &'a [usize]) -> &'a [usize] {
        if self.is_leaf {
            &indices[self.left..self.left + self.right_or_count]
        } else {
            &[]
        }
    }
}

/// Real median-split Axis-Aligned Bounding Box BVH over a `TriMeshMm`.
pub struct MeshBvh<'a> {
    mesh: &'a TriMeshMm,
    nodes: Vec<BvhNode>,
    tri_indices: Vec<usize>,
}

impl<'a> MeshBvh<'a> {
    pub fn build(mesh: &'a TriMeshMm) -> Self {
        let n = mesh.tris.len();
        let mut tri_indices: Vec<usize> = (0..n).collect();
        let mut nodes = Vec::with_capacity(n.saturating_mul(2).max(1));
        build_recursive(mesh, &mut tri_indices, 0, n, &mut nodes);
        Self {
            mesh,
            nodes,
            tri_indices,
        }
    }

    pub fn node_count(&self) -> usize {
        self.nodes.len()
    }

    /// Broad phase for face-to-face measurements. The visitor must still
    /// test both triangles in their common coordinate system.
    pub(crate) fn near_triangle(&self,tri:&[[f64;3];3],pad:f64,mut visit:impl FnMut(usize)){
        let mut area=Aabb::empty();
        area.expand_tri(tri);
        let mut i = 0;
        while let Some(node) = self.nodes.get(i) {
            if (0..3).any(|k| area.min[k] > node.bounds.max[k] + pad || node.bounds.min[k] > area.max[k] + pad) {
                i = node.after;
                continue;
            }
            for &face in node.faces(&self.tri_indices) {
                visit(face);
            }
            i += 1;
        }
    }

    /// Returns true if the ray hits ANY triangle (excluding `ignore_tri`) within `[t_min, t_max]`.
    pub fn ray_any_hit(
        &self,
        orig: [f64; 3],
        dir: [f64; 3],
        t_min: f64,
        t_max: f64,
        ignore_tri: usize,
    ) -> bool {
        self.trace(orig, dir, t_min, t_max, ignore_tri, true).is_some()
    }

    /// Returns the closest hit `(t, tri_idx)` along `dir` within `[t_min, t_max]` excluding `ignore_tri`.
    pub fn ray_closest_hit(
        &self,
        orig: [f64; 3],
        dir: [f64; 3],
        t_min: f64,
        t_max: f64,
        ignore_tri: usize,
    ) -> Option<(f64, usize)> {
        self.trace(orig, dir, t_min, t_max, ignore_tri, false)
    }

    fn trace(
        &self,
        orig: [f64; 3],
        dir: [f64; 3],
        t_min: f64,
        mut t_max: f64,
        ignore_tri: usize,
        any: bool,
    ) -> Option<(f64, usize)> {
        if !(t_min <= t_max) || !orig.iter().chain(&dir).all(|a| a.is_finite()) {
            return None;
        }
        let mut best = None;
        let mut i = 0;
        while let Some(node) = self.nodes.get(i) {
            if !node.bounds.intersect_ray(orig, dir, t_min, t_max) {
                i = node.after;
                continue;
            }
            for &ti in node.faces(&self.tri_indices) {
                if ti == ignore_tri {
                    continue;
                }
                if let Some(t) = moller_trumbore(orig, dir, &self.mesh.tris[ti]) {
                    if t.is_finite() && t >= t_min && t <= t_max && (best.is_none() || t < t_max) {
                        best = Some((t, ti));
                        if any {
                            return best;
                        }
                        t_max = t;
                    }
                }
            }
            i += 1;
        }
        best
    }

    /// Measure local wall thickness at triangle `ti` by casting inward along `-normal[ti]`.
    pub fn measure_local_wall_mm(&self, ti: usize, max_wall_cap: f64) -> Option<f64> {
        let c = self.mesh.centroids[ti];
        let n = self.mesh.normals[ti];
        let inward = scale3(n, -1.0);
        let eps=(max_wall_cap*1e-6).clamp(1e-6,0.001);
        let orig = add3(c, scale3(inward, eps));
        if let Some((t, hit_ti)) = self.ray_closest_hit(orig, inward, eps, max_wall_cap, ti) {
            let nh = self.mesh.normals[hit_ti];
            // Valid opposite wall has normal opposing source normal
            if dot3(n, nh) < -0.2 {
                return Some(t + eps);
            }
        }
        None
    }
}

fn build_recursive(
    mesh: &TriMeshMm,
    tri_indices: &mut [usize],
    start: usize,
    end: usize,
    nodes: &mut Vec<BvhNode>,
) {
    let node_idx = nodes.len();
    let mut bounds = Aabb::empty();
    let mut cent_bounds = Aabb::empty();
    for &ti in &tri_indices[start..end] {
        bounds.expand_tri(&mesh.tris[ti]);
        cent_bounds.expand_point(mesh.centroids[ti]);
    }
    let count = end - start;
    nodes.push(BvhNode {
        bounds,
        after: node_idx + 1,
        left: start,
        right_or_count: count,
        is_leaf: true,
    });
    if count <= 8 {
        return;
    }

    let ext = [
        cent_bounds.max[0] - cent_bounds.min[0],
        cent_bounds.max[1] - cent_bounds.min[1],
        cent_bounds.max[2] - cent_bounds.min[2],
    ];
    let axis = if ext[0] >= ext[1] && ext[0] >= ext[2] {
        0
    } else if ext[1] >= ext[2] {
        1
    } else {
        2
    };

    if ext[axis] <= 1e-9 {
        return;
    }

    let mid = start + count / 2;
    tri_indices[start..end].select_nth_unstable_by(mid - start, |&a, &b| {
        mesh.centroids[a][axis]
            .partial_cmp(&mesh.centroids[b][axis])
            .unwrap_or(std::cmp::Ordering::Equal)
    });

    nodes[node_idx].is_leaf = false;
    nodes[node_idx].left = node_idx + 1;
    build_recursive(mesh, tri_indices, start, mid, nodes);
    nodes[node_idx].right_or_count = nodes.len();
    build_recursive(mesh, tri_indices, mid, end, nodes);
    nodes[node_idx].after = nodes.len();
}

#[inline]
fn moller_trumbore(orig: [f64; 3], dir: [f64; 3], tri: &[[f64; 3]; 3]) -> Option<f64> {
    let e1 = sub3(tri[1], tri[0]);
    let e2 = sub3(tri[2], tri[0]);
    let h = cross3(dir, e2);
    let det = dot3(e1, h);
    if det.abs() < 1e-11 {
        return None;
    }
    let inv_det = 1.0 / det;
    let s = sub3(orig, tri[0]);
    let u = inv_det * dot3(s, h);
    if !(-1e-6..=1.0 + 1e-6).contains(&u) {
        return None;
    }
    let q = cross3(s, e1);
    let v = inv_det * dot3(dir, q);
    if v < -1e-6 || u + v > 1.0 + 1e-6 {
        return None;
    }
    let t = inv_det * dot3(e2, q);
    if t > 1e-9 {
        Some(t)
    } else {
        None
    }
}

/// Sample real wall-thickness distribution across the mesh using the BVH.
/// Returns `(min_mm, mean_mm, max_mm, thick_hotspots: Vec<([f64; 3], f64)>)`.
pub fn sample_wall_thickness_bvh(
    mesh: &TriMeshMm,
    bvh: &MeshBvh<'_>,
) -> (f64, f64, f64, Vec<([f64; 3], f64)>) {
    let max_span = mesh.max_span_mm();
    // An opposite-wall distance cannot be thicker than the narrowest extent.
    // A span-based cap wrongly rejected all four valid rays on solid blocks.
    let max_wall_cap=mesh.span_mm().iter().copied().fold(f64::INFINITY,f64::min)+1e-4;
    let step = (mesh.tris.len() / 600).max(1);
    let mut samples: Vec<(f64, [f64; 3])> = Vec::with_capacity(600);

    for ti in (0..mesh.tris.len()).step_by(step) {
        if mesh.areas[ti] < 1e-4 {
            continue;
        }
        if let Some(w) = bvh.measure_local_wall_mm(ti, max_wall_cap) {
            if w > 1e-5 && w <= max_wall_cap {
                samples.push((w, mesh.centroids[ti]));
            }
        }
    }

    if samples.len() < 2 {return (0.,0.,0.,Vec::new());}

    samples.sort_by(|a, b| a.0.partial_cmp(&b.0).unwrap_or(std::cmp::Ordering::Equal));
    let n = samples.len();
    let p05 = samples[(n * 5) / 100].0;
    let p95 = samples[((n * 95) / 100).min(n - 1)].0;
    let mean = samples.iter().map(|s| s.0).sum::<f64>() / n as f64;

    // Collect top 6 spatially separated thick spots within p95 band (excludes solid-block rays)
    let min_sep = (max_span * 0.10).max(6.0);
    let cap_w = (p95 * 1.15).max(mean * 1.15);
    let mut spots: Vec<([f64; 3], f64)> = Vec::new();
    for &(w, pos) in samples.iter().rev() {
        if w > cap_w {
            continue;
        }
        if spots.len() >= 6 {
            break;
        }
        if spots
            .iter()
            .all(|(p, _)| norm3(sub3(*p, pos)) >= min_sep)
        {
            spots.push((pos, w));
        }
    }

    (round2(p05), round2(mean), round2(p95), spots)
}

fn parse_pull_axis(axis: &str) -> (&'static str, [f64; 3]) {
    match axis.trim().to_ascii_lowercase().as_str() {
        "x" | "+x" | "-x" => ("x", [1.0, 0.0, 0.0]),
        "y" | "+y" | "-y" => ("y", [0.0, 1.0, 0.0]),
        _ => ("z", [0.0, 0.0, 1.0]),
    }
}

fn round2(v: f64) -> f64 {
    (v * 100.0).round() / 100.0
}

type CellKey = (i32, i32, i32);

/// Tool 49 (`mold_verify_undercut_ejector`): Execute real BVH dual-raycast undercut analysis
/// and automated ejector pin stress / whitening audit directly on `mesh_path`.
#[allow(clippy::disallowed_types, clippy::disallowed_methods)]
pub fn analyze_undercut_and_ejector(
    mesh_path: &Path,
    part_id: &str,
    pull_axis: &str,
    material_id: Option<&str>,
    pin_diameter_mm: Option<f64>,
) -> Result<UndercutEjectorReport, String> {
    let t0 = std::time::Instant::now();
    let mesh = load_tri_mesh_mm(mesh_path)?;
    analyze_undercut_and_ejector_mesh(
        &mesh,
        &mesh_path.display().to_string(),
        part_id,
        pull_axis,
        material_id,
        pin_diameter_mm,
        t0.elapsed().as_millis() as u64,
    )
}

/// Core pure-Rust solver operating directly on a loaded `TriMeshMm` (reused in tests and MCP).
#[allow(clippy::disallowed_types, clippy::disallowed_methods)]
pub fn analyze_undercut_and_ejector_mesh(
    mesh: &TriMeshMm,
    mesh_path_label: &str,
    part_id: &str,
    pull_axis: &str,
    material_id: Option<&str>,
    pin_diameter_mm: Option<f64>,
    load_elapsed_ms: u64,
) -> Result<UndercutEjectorReport, String> {
    analyze_ejection(mesh,mesh_path_label,part_id,pull_axis,material_id,pin_diameter_mm,load_elapsed_ms,None)
}

pub fn analyze_ejection_with_channels(path:&Path,part_id:&str,pull_axis:&str,material_id:Option<&str>,
    pin_diameter_mm:Option<f64>,layout:&str)->Result<UndercutEjectorReport,String>{
    let t=std::time::Instant::now();
    let mesh=load_tri_mesh_mm(path)?;
    analyze_ejection(&mesh,&path.display().to_string(),part_id,pull_axis,material_id,pin_diameter_mm,t.elapsed().as_millis()as u64,Some(layout))
}

fn analyze_ejection(mesh:&TriMeshMm,mesh_path_label:&str,part_id:&str,pull_axis:&str,material_id:Option<&str>,
    pin_diameter_mm:Option<f64>,load_elapsed_ms:u64,layout:Option<&str>)->Result<UndercutEjectorReport,String>{
    let t_solve = std::time::Instant::now();
    if !matches!(pull_axis,"x"|"y"|"z"){return Err("Select the X, Y or Z pull axis".into())}
    if layout.is_some() && pull_axis!="z"{return Err("The cooling study uses a Z-axis mold opening".into())}
    let (axis_label, pull) = parse_pull_axis(pull_axis);
    let neg_pull = scale3(pull, -1.0);
    let mat = resolve_mold_grade(material_id)?;
    let bvh = MeshBvh::build(mesh);

    let max_span = mesh.max_span_mm();
    let ray_eps = (max_span * 5e-4).clamp(0.02, 0.35);
    let ray_max = max_span * 2.5 + 10.0;

    // 1. Real dual-raycast (+pull and -pull) across triangles
    let mut undercut_tris: Vec<usize> = Vec::new();
    let mut projected_undercut_area = 0.0_f64;
    let mut side_contact_area = 0.0_f64;
    let mut load_center=[0.;3];

    for ti in 0..mesh.tris.len() {
        let area = mesh.areas[ti];
        if area < 1e-6 {
            continue;
        }
        let c = mesh.centroids[ti];
        let n = mesh.normals[ti];
        let cos_p = dot3(n, pull);

        // Side/draft wall area contributes to demolding core friction
        if cos_p.abs() < 0.85 {
            side_contact_area += area;
            load_center=add3(load_center,scale3(c,area));
        }

        // Dual-raycast from slightly outside the surface along outward normal
        let orig = add3(c, scale3(n, ray_eps));
        let is_undercut = if cos_p > 0.08 {
            // Cavity-side face must clear +pull without hitting part geometry
            bvh.ray_any_hit(orig, pull, ray_eps * 0.5, ray_max, ti)
        } else if cos_p < -0.08 {
            // Core-side face must clear -pull without hitting part geometry
            bvh.ray_any_hit(orig, neg_pull, ray_eps * 0.5, ray_max, ti)
        } else {
            // Near-vertical face is an undercut only if trapped from BOTH +pull and -pull (side slot/hole)
            bvh.ray_any_hit(orig, pull, ray_eps * 0.5, ray_max, ti)
                && bvh.ray_any_hit(orig, neg_pull, ray_eps * 0.5, ray_max, ti)
        };

        if is_undercut {
            undercut_tris.push(ti);
            let proj = area * cos_p.abs().max(0.35);
            projected_undercut_area += proj;
        }
    }

    // 2. Spatial clustering of self-occluded undercut triangles into slider pockets
    let cell_size = (max_span * 0.085).clamp(4.0, 24.0);
    let mut cell_map: HashMap<CellKey, Vec<usize>> = HashMap::new();
    for &ti in &undercut_tris {
        let c = mesh.centroids[ti];
        let key: CellKey = (
            (c[0] / cell_size).floor() as i32,
            (c[1] / cell_size).floor() as i32,
            (c[2] / cell_size).floor() as i32,
        );
        cell_map.entry(key).or_default().push(ti);
    }

    let mut visited_cells: HashMap<CellKey, bool> = HashMap::new();
    let mut raw_clusters: Vec<Vec<usize>> = Vec::new();
    let keys: Vec<CellKey> = cell_map.keys().copied().collect();

    for start_key in keys {
        if visited_cells.contains_key(&start_key) {
            continue;
        }
        let mut queue = VecDeque::new();
        queue.push_back(start_key);
        visited_cells.insert(start_key, true);
        let mut cluster = Vec::new();
        while let Some(k) = queue.pop_front() {
            if let Some(tris) = cell_map.get(&k) {
                cluster.extend_from_slice(tris);
            }
            for dx in -1..=1 {
                for dy in -1..=1 {
                    for dz in -1..=1 {
                        if dx == 0 && dy == 0 && dz == 0 {
                            continue;
                        }
                        let nb = (k.0 + dx, k.1 + dy, k.2 + dz);
                        if cell_map.contains_key(&nb) && !visited_cells.contains_key(&nb) {
                            visited_cells.insert(nb, true);
                            queue.push_back(nb);
                        }
                    }
                }
            }
        }
        if !cluster.is_empty() {
            raw_clusters.push(cluster);
        }
    }

    raw_clusters.sort_by_key(|c| std::cmp::Reverse(c.len()));
    let part_center = mesh.center_mm();
    let mut pockets: Vec<UndercutPocketCluster> = Vec::new();
    for (idx, cluster) in raw_clusters.into_iter().take(12).enumerate() {
        let mut area_sum = 0.0_f64;
        let mut proj_sum = 0.0_f64;
        let mut w_cent = [0.0_f64; 3];
        let mut p_min = [f64::INFINITY; 3];
        let mut p_max = [f64::NEG_INFINITY; 3];

        for &ti in &cluster {
            let a = mesh.areas[ti].max(1e-5);
            let c = mesh.centroids[ti];
            let cos_p = dot3(mesh.normals[ti], pull).abs().max(0.35);
            area_sum += a;
            proj_sum += a * cos_p;
            for k in 0..3 {
                w_cent[k] += c[k] * a;
                p_min[k] = p_min[k].min(c[k]);
                p_max[k] = p_max[k].max(c[k]);
            }
        }
        let cent = [
            w_cent[0] / area_sum.max(1e-6),
            w_cent[1] / area_sum.max(1e-6),
            w_cent[2] / area_sum.max(1e-6),
        ];

        // Outward slider direction perpendicular to pull_axis
        let radial_raw = sub3(cent, part_center);
        let proj_pull = dot3(radial_raw, pull);
        let perp = sub3(radial_raw, scale3(pull, proj_pull));
        let plen = norm3(perp);
        let slider_dir = if plen > 1e-4 {
            [perp[0] / plen, perp[1] / plen, perp[2] / plen]
        } else if axis_label == "z" {
            [1.0, 0.0, 0.0]
        } else {
            [0.0, 0.0, 1.0]
        };

        // Slider stroke = extent of undercut pocket along slider_dir + 3.0 mm safe clearance
        let mut s_min = f64::INFINITY;
        let mut s_max = f64::NEG_INFINITY;
        for &ti in &cluster {
            for &v in &mesh.tris[ti] {
                let s = dot3(v, slider_dir);
                s_min = s_min.min(s);
                s_max = s_max.max(s);
            }
        }
        let overhang_depth = (s_max - s_min).max(1.5);
        let stroke = round2(overhang_depth + 3.0);

        pockets.push(UndercutPocketCluster {
            pocket_id: idx + 1,
            tri_count: cluster.len(),
            projected_area_mm2: round2(proj_sum),
            centroid_mm: [cent[0] as f32, cent[1] as f32, cent[2] as f32],
            slider_dir: [
                slider_dir[0] as f32,
                slider_dir[1] as f32,
                slider_dir[2] as f32,
            ],
            required_slider_stroke_mm: stroke,
        });
    }

    // 3. Ejection mechanics: real demold force & automated ejector pin synthesis
    let (_, wall_mean_mm, _, _) = sample_wall_thickness_bvh(mesh, &bvh);
    if wall_mean_mm<=0.{return Err("Cannot verify ejector contact without opposing surfaces".into());}
    let span = mesh.span_mm();
    let char_radius_mm = (0.25 * (span[0] + span[1] + span[2]) / 3.0).max(8.0);
    let avg_shrink = 0.5 * (mat.shrink_flow_pct + mat.shrink_trans_pct) / 100.0;
    let eps_hoop = (avg_shrink * 0.45).clamp(0.0008, 0.012);
    let temp_ratio = ((mat.eject_temp_c - 23.0) / (mat.melt_temp_c - 23.0).max(40.0)).clamp(0.15, 0.72);
    let e_eject_mpa = mat.modulus_mpa * (1.0 - 0.55 * temp_ratio);
    let mu_core = 0.22_f64;
    if side_contact_area<=0.{return Err("No measurable side contact for demolding".into())}
    let contact_area=side_contact_area;
    load_center=scale3(load_center,1./side_contact_area);
    let wall_factor = (wall_mean_mm / char_radius_mm).clamp(0.018, 0.22);
    // F_demold in Newtons (MPa * mm² = N)
    let demold_force_n = mu_core * e_eject_mpa * eps_hoop * contact_area * wall_factor;
    let demold_force_kn=demold_force_n/1000.;

    let eject_yield_mpa=solid_domain::resins::mold_grade(&mat.material_id)
        .map(|g|g.eject_yield_mpa as f64).unwrap_or_else(||round2((mat.yield_mpa*0.45).max(2.)));
    let allowable_pin_stress_mpa = round2(0.65 * eject_yield_mpa);

    // Choose pin count scaled to part footprint (4..=12)
    let footprint_area = match axis_label {
        "x" => span[1] * span[2],
        "y" => span[0] * span[2],
        _ => span[0] * span[1],
    };
    let n_pins = ((footprint_area / 3200.0).ceil() as usize).clamp(4, 12);
    let nom_dia = pin_diameter_mm.unwrap_or(4.0);
    if !(1.5..=16.0).contains(&nom_dia){return Err("Ejector diameter outside 1.5–16 mm".into())}

    let channels=match layout{
        Some(id)=>crate::packing_cooling::routes(mesh,&bvh,&mat,id)?,
        None=>Vec::new(),
    };
    let axis=match axis_label{"x"=>0,"y"=>1,_=>2};
    let seats=ejector::seats(mesh,&bvh,axis,nom_dia,n_pins,&channels,load_center);
    let (loads,reactions_balanced)=ejector::reactions(&seats,axis,load_center,max_span,demold_force_n);
    let std_dias = [2.0, 2.5, 3.0, 4.0, 5.0, 6.0, 8.0, 10.0, 12.0, 16.0];
    let mut ejector_pins=Vec::with_capacity(seats.len());
    let allowable_shear_mpa=allowable_pin_stress_mpa/3f64.sqrt();
    let pi=std::f64::consts::PI;
    for (i,(seat,load_n)) in seats.iter().zip(loads).enumerate(){
        let stress_mpa=load_n/(pi*0.25*nom_dia.powi(2));
        let punching_shear_mpa=load_n/(pi*nom_dia*seat.wall);
        let needed=(4.*load_n/(pi*allowable_pin_stress_mpa)).sqrt()
            .max(load_n/(pi*seat.wall*allowable_shear_mpa));
        let suggested=std_dias.iter().copied().find(|&d|d>=needed.max(nom_dia));
        let recommended_diameter_fits=suggested.is_some_and(|d|0.5*d+0.2<=seat.clearance);
        let [x,y,z]=seat.point.map(|x|x as f32);
        ejector_pins.push(EjectorPinSpec{
            pin_id:i+1,face_index:seat.face,load_n,x,y,z,dia_mm:nom_dia,
            radial_clearance_mm:seat.clearance-0.5*nom_dia,
            recommended_dia_mm:suggested.unwrap_or(needed.max(nom_dia)),
            recommended_diameter_fits,local_wall_mm:seat.wall,
            stress_mpa,whitening_risk:stress_mpa>allowable_pin_stress_mpa,
            punching_shear_mpa,punching_risk:punching_shear_mpa>allowable_shear_mpa,
        });
    }
    let whitening_risk_count=ejector_pins.iter().filter(|p|p.whitening_risk).count();
    let punching_risk_count=ejector_pins.iter().filter(|p|p.punching_risk).count();
    let direct_pull_clear=undercut_tris.is_empty();
    let pin_layout_pass=ejector_pins.len()==n_pins && reactions_balanced;
    let undercut_pct = if mesh.tris.is_empty() {
        0.0
    } else {
        round2(100.0 * undercut_tris.len() as f64 / mesh.tris.len() as f64)
    };

    Ok(UndercutEjectorReport {
        part_id: part_id.to_string(),
        mesh_path: mesh_path_label.to_string(),
        pull_axis: axis_label.to_string(),
        material_id: mat.material_id,
        solver_backend: "pure_rust_bvh_dual_raycast".to_string(),
        solve_time_ms: load_elapsed_ms + t_solve.elapsed().as_millis() as u64,
        total_tri_count: mesh.tris.len(),
        bvh_node_count: bvh.node_count(),
        undercut_tri_count: undercut_tris.len(),
        undercut_pct,
        projected_undercut_area_mm2: round2(projected_undercut_area),
        pocket_count: pockets.len(),
        pockets,
        demold_force_kn,
        eject_yield_mpa,
        allowable_pin_stress_mpa,
        whitening_risk_count,
        ejection_pass: whitening_risk_count==0 && punching_risk_count==0 && direct_pull_clear && pin_layout_pass,
        requested_pin_count:n_pins,
        reactions_balanced,punching_risk_count,direct_pull_clear,pin_layout_pass,allowable_shear_mpa,
        load_center_mm:load_center,cooling_layout:layout.map(str::to_owned),
        ejector_pins,
    })
}

/// Helper for tests: append an axis-aligned closed box (`12` triangles, outward normals).
pub fn append_box_tris(
    out: &mut Vec<[[f64; 3]; 3]>,
    min: [f64; 3],
    max: [f64; 3],
) {
    let [x0, y0, z0] = min;
    let [x1, y1, z1] = max;
    let v = [
        [x0, y0, z0], // 0
        [x1, y0, z0], // 1
        [x1, y1, z0], // 2
        [x0, y1, z0], // 3
        [x0, y0, z1], // 4
        [x1, y0, z1], // 5
        [x1, y1, z1], // 6
        [x0, y1, z1], // 7
    ];
    let faces: [[usize; 3]; 12] = [
        // -Z
        [0, 2, 1], [0, 3, 2],
        // +Z
        [4, 5, 6], [4, 6, 7],
        // -Y
        [0, 1, 5], [0, 5, 4],
        // +Y
        [3, 6, 2], [3, 7, 6],
        // -X
        [0, 4, 7], [0, 7, 3],
        // +X
        [1, 2, 6], [1, 6, 5],
    ];
    for [a, b, c] in faces {
        out.push([v[a], v[b], v[c]]);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn closed_slabs_match_brute_force_at_min_max_and_finite_range() {
        let bounds = Aabb { min: [0.; 3], max: [1.; 3] };
        assert!(bounds.intersect_ray([1., 0., -1.], [-0., 0., 1.], 0.1, 1.));
        assert!(!bounds.intersect_ray([1.01, 0., -1.], [0., 0., 1.], 0.1, 2.));
        assert!(bounds.intersect_ray([1. + 1e-14, 0., -1.], [-2e-14, 0., 1.], 0.1, 2.));
        let mut tris = vec![];
        for z in 0..48 {
            let z = z as f64 * 3.;
            append_box_tris(&mut tris, [0., 0., z], [1., 1., z + 1.]);
        }
        let mesh = TriMeshMm::from_tris(tris).unwrap();
        let tree = MeshBvh::build(&mesh);
        for x in [0., 0.5, 1.] {
            for y in [0., 0.23, 1.] {
                for (z, d) in [(-1., 1.), (143., -1.)] {
                    let orig = [x, y, z];
                    let dir = [0., 0., d];
                    let mut skip = usize::MAX;
                    for _ in 0..2 {
                        let t = mesh.tris.iter().enumerate().filter(|(i,_)| *i != skip)
                            .filter_map(|(_,tri)| moller_trumbore(orig,dir,tri))
                            .min_by(f64::total_cmp).unwrap();
                        assert!(tree.ray_any_hit(orig, dir, 0.1, t, skip));
                        assert!(!tree.ray_any_hit(orig, dir, 0.1, t - 0.01, skip));
                        let hit = tree.ray_closest_hit(orig, dir, 0.1, t, skip).unwrap();
                        assert_eq!(hit.0, t);
                        assert_ne!(hit.1, skip);
                        skip = hit.1;
                    }
                }
            }
        }
    }

    #[test]
    fn pin_disks_clear_coolant_and_balance_the_reactions(){
        for layout in ["straight","conformal"]{
            let solve=|size,diameter|{
                let mut tris=Vec::new();
                append_box_tris(&mut tris,[0.;3],size);
                let mesh=TriMeshMm::from_tris(tris).unwrap();
                analyze_ejection(&mesh,"test.stl","pin-test","z",Some("pom_500p"),Some(diameter),0,Some(layout)).unwrap()
            };
            let mut r=solve([58.,32.,12.],6.);
            assert!(r.complete() && r.ejection_pass);
            assert_eq!(r.ejector_pins.len(),4);
            assert!(r.ejector_pins.iter().all(|p|p.radial_clearance_mm>=0.19999 && p.local_wall_mm==12. && p.z==0.));
            r.ejector_pins[0].load_n*=0.9;
            assert!(!r.complete());
            let thin=solve([80.,60.,0.4],8.);
            assert!(thin.complete() && thin.pin_layout_pass);
            let small=solve([3.,2.,1.],4.);
            assert!(small.complete() && !small.ejection_pass && small.ejector_pins.is_empty());
            let narrow=solve([80.,14.,4.],8.);
            assert!(narrow.complete() && !narrow.pin_layout_pass);
        }
    }

    #[test]
    fn bvh_dual_raycast_zero_undercuts_on_clean_box_and_detects_real_overhang_pocket() {
        // 1. Clean 80 x 60 x 30 mm box along Z pull -> ZERO undercuts
        let mut box_tris = Vec::new();
        append_box_tris(&mut box_tris, [0.0, 0.0, 0.0], [80.0, 60.0, 30.0]);
        let clean = TriMeshMm::from_tris(box_tris).unwrap();
        let rep_clean = analyze_undercut_and_ejector_mesh(
            &clean,
            "synthetic_box.stl",
            "clean_box",
            "z",
            Some("pc_abs"),
            Some(4.0),
            0,
        ).unwrap();
        assert_eq!(rep_clean.undercut_tri_count, 0, "Clean box must have 0 undercuts");
        assert_eq!(rep_clean.pocket_count, 0);
        assert!(rep_clean.bvh_node_count >= 1);
        assert!(!rep_clean.ejector_pins.is_empty());

        // 2. C-bracket with top overhanging flange above bottom base along Z pull -> REAL undercuts!
        let mut c_tris = Vec::new();
        append_box_tris(&mut c_tris, [0.0, 0.0, 0.0], [80.0, 50.0, 6.0]);     // bottom base
        append_box_tris(&mut c_tris, [0.0, 0.0, 6.0], [8.0, 50.0, 36.0]);     // left spine
        append_box_tris(&mut c_tris, [8.0, 0.0, 30.0], [45.0, 50.0, 36.0]);   // overhanging snap-flange
        let c_mesh = TriMeshMm::from_tris(c_tris).unwrap();
        let rep_c = analyze_undercut_and_ejector_mesh(
            &c_mesh,
            "synthetic_c_bracket.stl",
            "c_bracket",
            "z",
            Some("pc_abs"),
            Some(4.0),
            0,
        ).unwrap();
        assert!(
            rep_c.undercut_tri_count >= 2,
            "Overhanging C-bracket must detect real BVH undercuts, got {}",
            rep_c.undercut_tri_count
        );
        assert!(rep_c.complete() && !rep_c.direct_pull_clear && !rep_c.ejection_pass);
        assert!(rep_c.projected_undercut_area_mm2 > 500.0);
        assert!(rep_c.pocket_count >= 1);
        assert!(rep_c.pockets[0].required_slider_stroke_mm > 10.0);
        assert!(rep_c.demold_force_kn > 0.1);
        assert!(rep_c.allowable_pin_stress_mpa > 0.0);
    }
}
