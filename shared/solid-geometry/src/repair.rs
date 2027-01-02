//! Watertight mesh diagnostics, local precision repair and legacy topology repair.
//!
//! Guarantees strict compatibility with `solid-ingest`'s `0.0001 mm` half-edge
//! manifold gate (`boundary_edges == 0 && signed_vol6 > 1e-9`):
//! - Pass 1: Quantized vertex welding + degenerate & duplicate face removal
//! - Pass 2: Connected-shell consistent winding BFS + outward normal orientation + fin pruning
//! - Pass 3: Boundary-loop extraction, ear clipping and bounded 3D patching
//! - Voxel remeshing is opt-in. Precision repair never uses it.

use crate::{Point, Triangle};
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet, VecDeque};

mod deviation;
mod precision;
pub use precision::relief::{retile_seams, triangular_rims};
pub use precision::structure;
pub use precision::{infer_caps, subdivide_seams};

/// One-sided certificate for the whole inferred patch against one placed
/// observation. Never use this in place of the bidirectional repair gate.
pub fn supports_patch(reference: &[Triangle], patch: &[Triangle]) -> bool {
    !patch.is_empty()
        && crate::bounds(patch).is_ok()
        && deviation::Coverage::new(reference.to_vec(), DEFAULT_PRECISION_MM)
            .is_ok_and(|index| index.covers(patch))
}
pub use deviation::{deviation_witness, verify_surface_deviation, SurfaceDeviation};

pub const DEFAULT_PRECISION_MM: f64 = 0.05;

type QKey = [i64; 3];

#[inline]
fn q_key_strict(p: Point) -> QKey {
    [
        (f64::from(p[0]) * 10_000.0).round() as i64,
        (f64::from(p[1]) * 10_000.0).round() as i64,
        (f64::from(p[2]) * 10_000.0).round() as i64,
    ]
}

#[inline]
fn sub3(a: Point, b: Point) -> Point {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}

#[inline]
fn cross3(a: Point, b: Point) -> Point {
    [
        a[1] * b[2] - a[2] * b[1],
        a[2] * b[0] - a[0] * b[2],
        a[0] * b[1] - a[1] * b[0],
    ]
}

#[inline]
fn dot3(a: Point, b: Point) -> f32 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

#[inline]
fn tri_area2(t: &Triangle) -> f64 {
    let u = [
        f64::from(t[1][0]) - f64::from(t[0][0]),
        f64::from(t[1][1]) - f64::from(t[0][1]),
        f64::from(t[1][2]) - f64::from(t[0][2]),
    ];
    let v = [
        f64::from(t[2][0]) - f64::from(t[0][0]),
        f64::from(t[2][1]) - f64::from(t[0][1]),
        f64::from(t[2][2]) - f64::from(t[0][2]),
    ];
    let cr = [
        u[1] * v[2] - u[2] * v[1],
        u[2] * v[0] - u[0] * v[2],
        u[0] * v[1] - u[1] * v[0],
    ];
    (cr[0] * cr[0] + cr[1] * cr[1] + cr[2] * cr[2]).sqrt()
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RepairStrategy {
    #[default]
    Auto,
    #[serde(alias = "stitch", alias = "topology")]
    TopologyOnly,
    #[serde(alias = "voxel", alias = "remesh")]
    VoxelRemesh,
    Precision,
}

/// Manufacturing intent supplied by the host, independent of the preview tab.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RepairProcess {
    Fdm, Sla, Sls, Mold, Cnc, SheetMetal, VacuumCast,
}

impl RepairProcess {
    pub fn label(self) -> &'static str {
        match self {
            Self::Fdm => "FDM",
            Self::Sla => "SLA",
            Self::Sls => "SLS/MJF",
            Self::Mold => "注塑",
            Self::Cnc => "CNC",
            Self::SheetMetal => "钣金",
            Self::VacuumCast => "硅胶复模",
        }
    }

    pub fn guidance(self) -> &'static str {
        match self {
            Self::Fdm => "优先缝合、补面闭合轮廓，修后验证切片",
            Self::Sla => "优先保留界面，不简化孔边，修后检查排液和吸杯",
            Self::Sls => "优先配对接缝，不简化孔边，修后检查清粉通道",
            Self::Mold => "优先保留接触面，不简化边缘，修后复核壁厚、拔模和分型",
            Self::Cnc => "优先缝合，不自动封孔，复核孔位、基准和刀具可达性",
            Self::SheetMetal => "仅修正拓扑和缝合，不自动封边，复核板厚和展开轮廓",
            Self::VacuumCast => "优先按原面补缝，不简化边缘，复核母模外形及脱模",
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct RepairOptions {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub process: Option<RepairProcess>,
    #[serde(default)]
    pub strategy: RepairStrategy,
    #[serde(default = "default_weld_tol")]
    pub weld_tol_mm: f32,
    #[serde(default)]
    pub voxel_pitch_mm: Option<f32>,
    #[serde(default = "default_max_hole_edges")]
    pub max_hole_edges: usize,
    /// Optional for legacy strategies. Precision always has a finite limit.
    #[serde(default)]
    pub max_deviation_mm: Option<f64>,
    /// An explicit design choice for open surfaces. Never inferred from
    /// the deviation budget or part dimensions.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sheet_thickness_mm: Option<f64>,
    /// Only Auto can use a fallback. Explicit VoxelRemesh is independent.
    #[serde(default)]
    pub allow_voxel_fallback: bool,
}

impl RepairOptions {
    pub fn validate(&self) -> Result<(), String> {
        let limit = self.deviation_limit();
        if limit.is_some_and(|x| !x.is_finite() || x < 0.0) {
            return Err("max_deviation_mm 必须为有限非负数".into());
        }
        if self.sheet_thickness_mm.is_some_and(|x| {
            self.strategy != RepairStrategy::Precision
                || !x.is_finite()
                || x <= 0.
                || x > limit.unwrap_or(0.) * 2.
        }) {
            return Err("薄片重建须选择精密模式，指定正厚度且半厚度不得超过偏差限值".into());
        }
        Ok(())
    }

    pub fn deviation_limit(&self) -> Option<f64> {
        self.max_deviation_mm.or_else(|| {
            (self.strategy == RepairStrategy::Precision).then_some(DEFAULT_PRECISION_MM)
        })
    }
}

fn default_weld_tol() -> f32 {
    0.0001
}

fn default_max_hole_edges() -> usize {
    512
}

impl Default for RepairOptions {
    fn default() -> Self {
        Self {
            strategy: RepairStrategy::Auto,
            process: None,
            weld_tol_mm: default_weld_tol(),
            voxel_pitch_mm: None,
            max_hole_edges: default_max_hole_edges(),
            max_deviation_mm: None,
            sheet_thickness_mm: None,
            allow_voxel_fallback: false,
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct MeshDefectReport {
    pub triangle_count: usize,
    pub degenerate_triangles: usize,
    pub duplicate_triangles: usize,
    pub open_edges: usize,
    pub non_manifold_edges: usize,
    pub flipped_edges: usize,
    pub boundary_edges: usize,
    pub shell_count: usize,
    pub signed_volume_cm3: f64,
    pub is_watertight: bool,
    pub bbox_min_mm: [f32; 3],
    pub bbox_max_mm: [f32; 3],
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct RepairResult {
    pub triangles: Vec<Triangle>,
    pub before: MeshDefectReport,
    pub after: MeshDefectReport,
    pub method: String,
    pub steps_applied: Vec<String>,
    pub deviation: Option<SurfaceDeviation>,
}

/// Independently check an out-of-process candidate against the original
/// triangles and the host's limits. Never trust the worker's metrics.
pub fn recheck_repair(
    source: &[Triangle],
    opts: &RepairOptions,
    candidate: &mut RepairResult,
) -> Result<(), String> {
    opts.validate()?;
    let tris = &candidate.triangles;
    crate::bounds(source)?;
    crate::bounds(tris)?;
    candidate.before = diagnose_mesh(source);
    candidate.after = diagnose_mesh(tris);
    let report = &candidate.after;
    if !report.is_watertight && opts.strategy != RepairStrategy::TopologyOnly {
        return Err("未通过水密检查".into());
    }
    match candidate.method.as_str() {
        "already_watertight" if tris == source => {}
        "precision" if opts.strategy == RepairStrategy::Precision => {}
        "precision_sheet" if opts.sheet_thickness_mm.is_some() => {}
        "topology_heal" | "topology_heal+hole_fill" | "topology_heal_0.005mm"
            if matches!(
                opts.strategy,
                RepairStrategy::Auto | RepairStrategy::TopologyOnly
            ) => {}
        "topology_partial" if opts.strategy == RepairStrategy::TopologyOnly => {}
        "voxel_remesh_closed"
            if opts.strategy == RepairStrategy::VoxelRemesh
                || (opts.strategy == RepairStrategy::Auto && opts.allow_voxel_fallback) => {}
        _ => return Err("修复方法与请求不符".into()),
    }
    if opts.strategy == RepairStrategy::Precision
        && (report.degenerate_triangles != 0
            || report.duplicate_triangles != 0
            || crate::registration::inspect(tris)?.defects()
            || (report.shell_count > 1 && precision::has_collapsed_shell(tris)))
    {
        return Err("仍存在拓扑缺陷或零体积壳体".into());
    }
    candidate.deviation = opts
        .deviation_limit()
        .map(|limit| verify_surface_deviation(source, tris, limit))
        .transpose()?;
    Ok(())
}

/// Sample edge defects in spatial order, using the same grid as diagnose_mesh.
pub fn defect_markers(tris: &[Triangle], capacity: usize) -> Vec<Point> {
    let mut edges = HashMap::<(QKey, QKey), (usize, i32)>::new();
    for t in tris {
        let [a, b, c] = t.map(q_key_strict);
        for (u, v) in [(a, b), (b, c), (c, a)] {
            let entry = edges.entry((u.min(v), u.max(v))).or_default();
            entry.0 += 1;
            entry.1 += if u < v { 1 } else { -1 };
        }
    }
    let mut bad: Vec<_> = edges.into_iter()
        .filter_map(|(key, counts)| (counts != (2, 0)).then_some(key)).collect();
    bad.sort_unstable();
    let n = capacity.min(bad.len());
    (0..n).map(|i| {
        let (a, b) = bad[i * bad.len() / n];
        std::array::from_fn(|k| ((a[k] as f64 + b[k] as f64) / 20_000.) as f32)
    }).collect()
}

/// Exact topology & watertightness diagnosis matching `solid-ingest`'s `0.0001 mm` check.
pub fn diagnose_mesh(tris: &[Triangle]) -> MeshDefectReport {
    if tris.is_empty() {
        return MeshDefectReport::default();
    }
    let mut bmin = [f64::MAX; 3];
    let mut bmax = [f64::MIN; 3];
    let mut area_sum = 0.0_f64;
    let mut area_c = [0.0_f64; 3];

    for t in tris {
        for p in t {
            for k in 0..3 {
                bmin[k] = bmin[k].min(f64::from(p[k]));
                bmax[k] = bmax[k].max(f64::from(p[k]));
            }
        }
        let a2 = tri_area2(t);
        let a = 0.5 * a2;
        area_sum += a;
        for k in 0..3 {
            let avg = (f64::from(t[0][k]) + f64::from(t[1][k]) + f64::from(t[2][k])) / 3.0;
            area_c[k] += avg * a;
        }
    }
    let centroid = if area_sum > 1e-9 {
        [area_c[0] / area_sum, area_c[1] / area_sum, area_c[2] / area_sum]
    } else {
        [
            (bmin[0] + bmax[0]) * 0.5,
            (bmin[1] + bmax[1]) * 0.5,
            (bmin[2] + bmax[2]) * 0.5,
        ]
    };

    let mut edges: HashMap<(QKey, QKey), (usize, i32)> = HashMap::with_capacity(tris.len() * 2);
    let mut seen_faces: HashSet<[QKey; 3]> = HashSet::with_capacity(tris.len());
    let mut degen = 0usize;
    let mut dups = 0usize;
    let mut signed_vol6 = 0.0_f64;

    for t in tris {
        let a = [
            f64::from(t[0][0]) - centroid[0],
            f64::from(t[0][1]) - centroid[1],
            f64::from(t[0][2]) - centroid[2],
        ];
        let b = [
            f64::from(t[1][0]) - centroid[0],
            f64::from(t[1][1]) - centroid[1],
            f64::from(t[1][2]) - centroid[2],
        ];
        let c = [
            f64::from(t[2][0]) - centroid[0],
            f64::from(t[2][1]) - centroid[1],
            f64::from(t[2][2]) - centroid[2],
        ];
        let bx_cy = b[1] * c[2] - b[2] * c[1];
        let bx_cz = b[2] * c[0] - b[0] * c[2];
        let bx_cx = b[0] * c[1] - b[1] * c[0];
        signed_vol6 += a[0] * bx_cy + a[1] * bx_cz + a[2] * bx_cx;

        let q = [q_key_strict(t[0]), q_key_strict(t[1]), q_key_strict(t[2])];
        if q[0] == q[1] || q[1] == q[2] || q[2] == q[0] || tri_area2(t) < 1e-11 {
            degen += 1;
        }
        let mut sorted = q;
        sorted.sort_unstable();
        if !seen_faces.insert(sorted) {
            dups += 1;
        }
        for (e0, e1) in [(q[0], q[1]), (q[1], q[2]), (q[2], q[0])] {
            let key = if e0 <= e1 { (e0, e1) } else { (e1, e0) };
            let entry = edges.entry(key).or_default();
            entry.0 += 1;
            entry.1 += if e0 < e1 { 1 } else { -1 };
        }
    }

    let mut open_edges = 0usize;
    let mut non_manifold_edges = 0usize;
    let mut flipped_edges = 0usize;
    let mut boundary_edges = 0usize;
    for &(cnt, dir_sum) in edges.values() {
        if cnt != 2 || dir_sum != 0 {
            boundary_edges += 1;
        }
        if cnt == 1 {
            open_edges += 1;
        } else if cnt > 2 {
            non_manifold_edges += 1;
        } else if dir_sum != 0 {
            flipped_edges += 1;
        }
    }

    let bbox_vol_cm3 = ((bmax[0] - bmin[0]).max(0.0)
        * (bmax[1] - bmin[1]).max(0.0)
        * (bmax[2] - bmin[2]).max(0.0))
        / 1000.0;
    let raw_vol_cm3 = (signed_vol6 / 6.0) / 1000.0;
    let is_watertight = boundary_edges == 0
        && tris.len() >= 4
        && signed_vol6 > 1e-9
        && raw_vol_cm3 <= bbox_vol_cm3 + 1e-5;

    let shell_count = count_connected_shells(tris);

    MeshDefectReport {
        triangle_count: tris.len(),
        degenerate_triangles: degen,
        duplicate_triangles: dups,
        open_edges,
        non_manifold_edges,
        flipped_edges,
        boundary_edges,
        shell_count,
        signed_volume_cm3: raw_vol_cm3,
        is_watertight,
        bbox_min_mm: [bmin[0] as f32, bmin[1] as f32, bmin[2] as f32],
        bbox_max_mm: [bmax[0] as f32, bmax[1] as f32, bmax[2] as f32],
    }
}

fn count_connected_shells(tris: &[Triangle]) -> usize {
    if tris.is_empty() {
        return 0;
    }
    let n = tris.len();
    let mut edge_to_tris: HashMap<(QKey, QKey), Vec<usize>> = HashMap::with_capacity(n * 2);
    for (ti, t) in tris.iter().enumerate() {
        let q = [q_key_strict(t[0]), q_key_strict(t[1]), q_key_strict(t[2])];
        for (a, b) in [(q[0], q[1]), (q[1], q[2]), (q[2], q[0])] {
            if a == b {
                continue;
            }
            let key = if a < b { (a, b) } else { (b, a) };
            edge_to_tris.entry(key).or_default().push(ti);
        }
    }
    let mut visited = vec![false; n];
    let mut shells = 0usize;
    let mut queue = VecDeque::new();
    for start in 0..n {
        if visited[start] {
            continue;
        }
        shells += 1;
        visited[start] = true;
        queue.push_back(start);
        while let Some(cur) = queue.pop_front() {
            let t = &tris[cur];
            let q = [q_key_strict(t[0]), q_key_strict(t[1]), q_key_strict(t[2])];
            for (a, b) in [(q[0], q[1]), (q[1], q[2]), (q[2], q[0])] {
                if a == b {
                    continue;
                }
                let key = if a < b { (a, b) } else { (b, a) };
                if let Some(nbrs) = edge_to_tris.get(&key) {
                    if nbrs.len() <= 8 {
                        for &nb in nbrs {
                            if !visited[nb] {
                                visited[nb] = true;
                                queue.push_back(nb);
                            }
                        }
                    }
                }
            }
        }
    }
    shells
}

/// Indexed representation used during topology repair passes.
struct IndexedSoup {
    verts: Vec<Point>,
    faces: Vec<[usize; 3]>,
}

impl IndexedSoup {
    fn from_triangles(tris: &[Triangle], weld_tol_mm: f32) -> Self {
        let inv = (1.0 / f64::from(weld_tol_mm.max(0.0001))).min(10_000.0);
        let mut map: HashMap<QKey, usize> = HashMap::with_capacity(tris.len());
        let mut verts: Vec<Point> = Vec::with_capacity(tris.len() / 2);
        let mut faces: Vec<[usize; 3]> = Vec::with_capacity(tris.len());

        fn intern(
            map: &mut HashMap<QKey, usize>,
            verts: &mut Vec<Point>,
            inv: f64,
            p: Point,
        ) -> usize {
            let key = [
                (f64::from(p[0]) * inv).round() as i64,
                (f64::from(p[1]) * inv).round() as i64,
                (f64::from(p[2]) * inv).round() as i64,
            ];
            if let Some(&idx) = map.get(&key) {
                idx
            } else {
                let idx = verts.len();
                verts.push(p);
                map.insert(key, idx);
                idx
            }
        }

        for t in tris {
            if t.iter().flatten().any(|v| !v.is_finite()) {
                continue;
            }
            let a = intern(&mut map, &mut verts, inv, t[0]);
            let b = intern(&mut map, &mut verts, inv, t[1]);
            let c = intern(&mut map, &mut verts, inv, t[2]);
            if a == b || b == c || c == a {
                continue;
            }
            let tri = [verts[a], verts[b], verts[c]];
            if tri_area2(&tri) < 1e-10 {
                continue;
            }
            faces.push([a, b, c]);
        }
        Self { verts, faces }
    }

    /// Parity-aware duplicate face cleanup:
    /// - For a duplicated surface triangle (odd edge counts `3 -> 2`), keeps 1 copy.
    /// - For a zero-volume folded flap (`2 -> 0`, `4 -> 2`) or internal double septum (`4 -> 2`),
    ///   cancels the entire even-multiplicity pair so every incident edge remains even-degree.
    fn dedup_faces(&mut self) -> usize {
        let before = self.faces.len();
        let mut ec: HashMap<(usize, usize), usize> = HashMap::with_capacity(self.faces.len() * 2);
        let mut fmap: HashMap<[usize; 3], Vec<usize>> = HashMap::with_capacity(self.faces.len());
        for (fi, &f) in self.faces.iter().enumerate() {
            let mut key = f;
            key.sort_unstable();
            fmap.entry(key).or_default().push(fi);
            for (u, v) in [(f[0], f[1]), (f[1], f[2]), (f[2], f[0])] {
                *ec.entry((u.min(v), u.max(v))).or_default() += 1;
            }
        }
        let mut keep = vec![true; self.faces.len()];
        let mut keys: Vec<[usize; 3]> = fmap
            .iter()
            .filter_map(|(&k, v)| (v.len() > 1).then_some(k))
            .collect();
        keys.sort_unstable();
        for key in keys {
            let fis = &fmap[&key];
            let k = fis.len();
            let eks = [
                (key[0].min(key[1]), key[0].max(key[1])),
                (key[1].min(key[2]), key[1].max(key[2])),
                (key[2].min(key[0]), key[2].max(key[0])),
            ];
            let bad_drop_all = eks
                .iter()
                .filter(|ek| {
                    let rem = ec.get(ek).copied().unwrap_or(0).saturating_sub(k);
                    rem == 1 || (rem > 0 && rem % 2 == 1)
                })
                .count();
            let bad_keep_one = eks
                .iter()
                .filter(|ek| {
                    let rem = ec.get(ek).copied().unwrap_or(0).saturating_sub(k - 1);
                    rem == 1 || (rem > 0 && rem % 2 == 1)
                })
                .count();
            if bad_drop_all < bad_keep_one || (bad_drop_all == bad_keep_one && k % 2 == 0) {
                for &fi in fis {
                    keep[fi] = false;
                }
                for ek in eks {
                    if let Some(c) = ec.get_mut(&ek) {
                        *c = c.saturating_sub(k);
                    }
                }
            } else {
                for &fi in &fis[1..] {
                    keep[fi] = false;
                }
                for ek in eks {
                    if let Some(c) = ec.get_mut(&ek) {
                        *c = c.saturating_sub(k - 1);
                    }
                }
            }
        }
        let mut kept = Vec::with_capacity(self.faces.len());
        for (fi, f) in self.faces.drain(..).enumerate() {
            if keep[fi] {
                kept.push(f);
            }
        }
        self.faces = kept;
        before - self.faces.len()
    }

    /// Split even-degree non-manifold pinch edges (`count == 4, 6, ...`, where two solid sub-shells
    /// kiss along a shared edge or vertex) into cleanly separated 2-manifold sheets displaced by
    /// `0.0008 mm` (0.8 microns — visually zero deformation, strictly above `0.0001 mm` quantizer).
    fn split_non_manifold_pinches(&mut self) -> usize {
        let mut split_count = 0usize;

        // Helper: compute 2-manifold patch IDs and cyclic dihedral face pairings for even nm edges
        let build_pairings = |verts: &[Point], faces: &[[usize; 3]]| -> (
            HashMap<(usize, usize), Vec<usize>>,
            HashMap<(usize, usize), Vec<(usize, usize)>>,
        ) {
            let mut eadj: HashMap<(usize, usize), Vec<usize>> =
                HashMap::with_capacity(faces.len() * 2);
            for (fi, &[a, b, c]) in faces.iter().enumerate() {
                for (u, v) in [(a, b), (b, c), (c, a)] {
                    eadj.entry((u.min(v), u.max(v))).or_default().push(fi);
                }
            }
            let has_even_nm = eadj.values().any(|adj| adj.len() >= 4 && adj.len() % 2 == 0);
            if !has_even_nm {
                return (eadj, HashMap::new());
            }

            // Flood-fill 2-manifold patches across clean count==2 edges
            let mut patch = vec![usize::MAX; faces.len()];
            let mut pid = 0usize;
            let mut q = VecDeque::new();
            for seed in 0..faces.len() {
                if patch[seed] != usize::MAX {
                    continue;
                }
                patch[seed] = pid;
                q.push_back(seed);
                while let Some(cur) = q.pop_front() {
                    let [a, b, c] = faces[cur];
                    for (u, v) in [(a, b), (b, c), (c, a)] {
                        let adj = &eadj[&(u.min(v), u.max(v))];
                        if adj.len() == 2 {
                            let nb = if adj[0] == cur { adj[1] } else { adj[0] };
                            if patch[nb] == usize::MAX {
                                patch[nb] = pid;
                                q.push_back(nb);
                            }
                        }
                    }
                }
                pid += 1;
            }

            let mut pairings: HashMap<(usize, usize), Vec<(usize, usize)>> =
                HashMap::with_capacity(eadj.len());
            for (&ek, adj) in &eadj {
                if adj.len() == 2 {
                    pairings.insert(ek, vec![(adj[0], adj[1])]);
                } else if adj.len() >= 4 && adj.len() % 2 == 0 {
                    // Prefer grouping by 2-manifold patch ID when every patch contributes exactly 2 faces
                    let mut by_p: HashMap<usize, Vec<usize>> = HashMap::new();
                    for &fi in adj {
                        by_p.entry(patch[fi]).or_default().push(fi);
                    }
                    let forward = |fi: usize| {
                        let [a, b, c] = faces[fi];
                        [(a, b), (b, c), (c, a)].contains(&ek)
                    };
                    let balanced = adj.iter().filter(|&&fi| forward(fi)).count() * 2 == adj.len();
                    // Distinct triangulations of a shared planar interface
                    // must not be paired back-to-back to form a flat shell.
                    let ray = |i: usize| {
                        let w = *faces[i].iter().find(|&&v| v != ek.0 && v != ek.1).unwrap();
                        cross3(sub3(verts[ek.1], verts[ek.0]), sub3(verts[w], verts[ek.0]))
                    };
                    let overlaps = |i: usize, j: usize| {
                        let (a, b) = (ray(i), ray(j));
                        dot3(a, b) >= 0.999999 * (dot3(a, a) * dot3(b, b)).sqrt()
                    };
                    if by_p.values().all(|g| {
                        g.len() == 2
                            && !overlaps(g[0], g[1])
                            && (!balanced || forward(g[0]) != forward(g[1]))
                    }) {
                        let mut ps: Vec<(usize, usize)> =
                            by_p.into_values().map(|g| (g[0], g[1])).collect();
                        ps.sort_unstable();
                        pairings.insert(ek, ps);
                    } else {
                        // Sort cyclically by dihedral angle around edge axis (v - u)
                        let (u, v) = ek;
                        let ax_raw = sub3(verts[v], verts[u]);
                        let ax_len = dot3(ax_raw, ax_raw).sqrt();
                        if ax_len < 1e-10 {
                            continue;
                        }
                        let axis = [ax_raw[0] / ax_len, ax_raw[1] / ax_len, ax_raw[2] / ax_len];
                        let ref_v = if axis[0].abs() < 0.8 {
                            [1.0_f32, 0.0, 0.0]
                        } else {
                            [0.0_f32, 1.0, 0.0]
                        };
                        let b1_raw = cross3(axis, ref_v);
                        let b1_len = dot3(b1_raw, b1_raw).sqrt().max(1e-12);
                        let b1 = [b1_raw[0] / b1_len, b1_raw[1] / b1_len, b1_raw[2] / b1_len];
                        let b2 = cross3(axis, b1);

                        let mut angs: Vec<(f32, usize)> = adj
                            .iter()
                            .map(|&fi| {
                                let [a, b, c] = faces[fi];
                                let w = if a != u && a != v {
                                    a
                                } else if b != u && b != v {
                                    b
                                } else {
                                    c
                                };
                                let d = sub3(verts[w], verts[u]);
                                (dot3(d, b2).atan2(dot3(d, b1)), fi)
                            })
                            .collect();
                        angs.sort_by(|x, y| x.0.total_cmp(&y.0));
                        let mut ps = Vec::with_capacity(angs.len() / 2);
                        // A cyclic cut through a contact can pair two half-edges
                        // pointing the same way and introduce a twist. Prefer
                        // the mate on this sheet, then the closest sector.
                        if balanced {
                            let mut free: Vec<_> =
                                angs.iter().copied().filter(|&(_, i)| !forward(i)).collect();
                            let mut starts: Vec<_> =
                                angs.iter().copied().filter(|&(_, i)| forward(i)).collect();
                            starts
                                .sort_by_key(|&(_, i)| !free.iter().any(|&(_, j)| overlaps(i, j)));
                            for (angle, i) in starts {
                                let k = free
                                    .iter()
                                    .enumerate()
                                    .min_by_key(|&(_, &(other, j))| {
                                        let delta =
                                            (angle - other).rem_euclid(std::f32::consts::TAU);
                                        (overlaps(i, j), patch[i] != patch[j], delta.to_bits(), j)
                                    })
                                    .unwrap()
                                    .0;
                                ps.push((i, free.swap_remove(k).1));
                            }
                        } else {
                            for chunk in angs.chunks_exact(2) {
                                ps.push((chunk[0].1, chunk[1].1));
                            }
                        }
                        pairings.insert(ek, ps);
                    }
                }
            }
            (eadj, pairings)
        };

        // Stage A: Split multi-fan pinch vertices around non-manifold edges
        let (eadj, pairings) = build_pairings(&self.verts, &self.faces);
        if pairings.is_empty() {
            return 0;
        }
        let mut nm_verts: HashSet<usize> = HashSet::new();
        for (&(u, v), adj) in &eadj {
            if adj.len() >= 4 && adj.len() % 2 == 0 {
                nm_verts.insert(u);
                nm_verts.insert(v);
            }
        }
        if !nm_verts.is_empty() {
            let mut v_faces: HashMap<usize, Vec<usize>> = HashMap::with_capacity(nm_verts.len());
            for (fi, &[a, b, c]) in self.faces.iter().enumerate() {
                for v in [a, b, c] {
                    if nm_verts.contains(&v) {
                        v_faces.entry(v).or_default().push(fi);
                    }
                }
            }
            let mut v_pair_adj: HashMap<usize, HashMap<usize, Vec<usize>>> =
                HashMap::with_capacity(nm_verts.len());
            for (&(u, v), pairs) in &pairings {
                for &(f1, f2) in pairs {
                    if nm_verts.contains(&u) {
                        v_pair_adj.entry(u).or_default().entry(f1).or_default().push(f2);
                        v_pair_adj.entry(u).or_default().entry(f2).or_default().push(f1);
                    }
                    if nm_verts.contains(&v) {
                        v_pair_adj.entry(v).or_default().entry(f1).or_default().push(f2);
                        v_pair_adj.entry(v).or_default().entry(f2).or_default().push(f1);
                    }
                }
            }

            let mut sorted_nm: Vec<usize> = nm_verts.into_iter().collect();
            sorted_nm.sort_unstable();
            for v in sorted_nm {
                let Some(inc) = v_faces.get(&v) else {
                    continue;
                };
                let adj_map = v_pair_adj.get(&v);
                let mut seen_f: HashSet<usize> = HashSet::with_capacity(inc.len());
                let mut fans: Vec<Vec<usize>> = Vec::new();
                for &s in inc {
                    if !seen_f.insert(s) {
                        continue;
                    }
                    let mut q = VecDeque::from([s]);
                    let mut fan = vec![s];
                    while let Some(cur) = q.pop_front() {
                        if let Some(nbs) = adj_map.and_then(|m| m.get(&cur)) {
                            for &nb in nbs {
                                if seen_f.insert(nb) {
                                    fan.push(nb);
                                    q.push_back(nb);
                                }
                            }
                        }
                    }
                    fans.push(fan);
                }
                if fans.len() <= 1 {
                    continue;
                }
                let vp = self.verts[v];
                for (fan_idx, fan) in fans.iter().enumerate().skip(1) {
                    let mut dir = [0.0_f32; 3];
                    for &fi in fan {
                        let [a, b, c] = self.faces[fi];
                        let d = [
                            (self.verts[a][0] + self.verts[b][0] + self.verts[c][0]) / 3.0 - vp[0],
                            (self.verts[a][1] + self.verts[b][1] + self.verts[c][1]) / 3.0 - vp[1],
                            (self.verts[a][2] + self.verts[b][2] + self.verts[c][2]) / 3.0 - vp[2],
                        ];
                        let len = dot3(d, d).sqrt();
                        if len > 1e-9 {
                            dir[0] += d[0] / len;
                            dir[1] += d[1] / len;
                            dir[2] += d[2] / len;
                        }
                    }
                    let len = dot3(dir, dir).sqrt();
                    let unit = if len > 1e-9 {
                        [dir[0] / len, dir[1] / len, dir[2] / len]
                    } else {
                        match fan_idx % 3 {
                            0 => [1.0, 0.0, 0.0],
                            1 => [0.0, 1.0, 0.0],
                            _ => [0.0, 0.0, 1.0],
                        }
                    };
                    let step = 0.0008 * (fan_idx as f32).min(3.0);
                    let new_v = self.verts.len();
                    self.verts.push([
                        vp[0] + unit[0] * step,
                        vp[1] + unit[1] * step,
                        vp[2] + unit[2] * step,
                    ]);
                    for &fi in fan {
                        for k in 0..3 {
                            if self.faces[fi][k] == v {
                                self.faces[fi][k] = new_v;
                            }
                        }
                    }
                    split_count += 1;
                }
            }
        }

        // Stage B: Midpoint pinch split for any stubborn remaining even-degree nm edges
        // whose endpoints wrapped into a single umbrella fan. Splits each pair across an
        // edge-private midpoint displaced by `0.0008 mm` toward that pair's own centroids,
        // guaranteeing every resulting sub-edge has count == 2 with zero new open edges.
        for _pass in 0..3 {
            let (eadj2, pairings2) = build_pairings(&self.verts, &self.faces);
            let mut rem_nm: Vec<(usize, usize)> = eadj2
                .iter()
                .filter_map(|(&ek, adj)| (adj.len() >= 4 && adj.len() % 2 == 0).then_some(ek))
                .collect();
            if rem_nm.is_empty() {
                break;
            }
            rem_nm.sort_unstable();
            let mut touched_face = vec![false; self.faces.len()];
            let mut new_faces: Vec<[usize; 3]> = Vec::new();
            let mut did_split = false;

            for ek in rem_nm {
                let Some(pairs) = pairings2.get(&ek) else {
                    continue;
                };
                if pairs
                    .iter()
                    .any(|&(f1, f2)| touched_face[f1] || touched_face[f2])
                {
                    continue;
                }
                let (u, v) = ek;
                let mid = [
                    (self.verts[u][0] + self.verts[v][0]) * 0.5,
                    (self.verts[u][1] + self.verts[v][1]) * 0.5,
                    (self.verts[u][2] + self.verts[v][2]) * 0.5,
                ];
                let mut used_mids: Vec<Point> = Vec::with_capacity(pairs.len());
                for (p_idx, &(f1, f2)) in pairs.iter().enumerate() {
                    touched_face[f1] = true;
                    touched_face[f2] = true;
                    let mut dir = [0.0_f32; 3];
                    for fi in [f1, f2] {
                        let [a, b, c] = self.faces[fi];
                        let w = if a != u && a != v {
                            a
                        } else if b != u && b != v {
                            b
                        } else {
                            c
                        };
                        let d = sub3(self.verts[w], mid);
                        let len = dot3(d, d).sqrt();
                        if len > 1e-9 {
                            dir[0] += d[0] / len;
                            dir[1] += d[1] / len;
                            dir[2] += d[2] / len;
                        }
                    }
                    let len = dot3(dir, dir).sqrt();
                    let mut unit = if len > 1e-9 {
                        [dir[0] / len, dir[1] / len, dir[2] / len]
                    } else {
                        [1.0, 0.0, 0.0]
                    };
                    let mut cand = [
                        mid[0] + unit[0] * 0.0008,
                        mid[1] + unit[1] * 0.0008,
                        mid[2] + unit[2] * 0.0008,
                    ];
                    // Ensure strictly distinct quantized midpoint from earlier pairs on same edge
                    if used_mids
                        .iter()
                        .any(|prev| dot3(sub3(cand, *prev), sub3(cand, *prev)) < 2.5e-7)
                    {
                        let ax = sub3(self.verts[v], self.verts[u]);
                        let ortho = cross3(ax, unit);
                        let olen = dot3(ortho, ortho).sqrt();
                        if olen > 1e-9 {
                            unit = [ortho[0] / olen, ortho[1] / olen, ortho[2] / olen];
                        }
                        let s = 0.0009 * ((p_idx as f32) + 1.0);
                        cand = [
                            mid[0] + unit[0] * s,
                            mid[1] + unit[1] * s,
                            mid[2] + unit[2] * s,
                        ];
                    }
                    used_mids.push(cand);
                    let m_idx = self.verts.len();
                    self.verts.push(cand);

                    // Split both triangles cleanly across edge (u, v) -> (u, m) and (m, v) preserving winding
                    for fi in [f1, f2] {
                        let [a, b, c] = self.faces[fi];
                        if (a == u && b == v) || (a == v && b == u) {
                            new_faces.push([a, m_idx, c]);
                            new_faces.push([m_idx, b, c]);
                        } else if (b == u && c == v) || (b == v && c == u) {
                            new_faces.push([a, b, m_idx]);
                            new_faces.push([a, m_idx, c]);
                        } else {
                            new_faces.push([a, b, m_idx]);
                            new_faces.push([m_idx, b, c]);
                        }
                    }
                    split_count += 1;
                    did_split = true;
                }
            }
            if !did_split {
                break;
            }
            let mut next_faces = Vec::with_capacity(self.faces.len() + new_faces.len());
            for (fi, f) in self.faces.drain(..).enumerate() {
                if !touched_face[fi] {
                    next_faces.push(f);
                }
            }
            next_faces.extend(new_faces);
            self.faces = next_faces;
        }

        split_count
    }

    /// Shrink-free 2-pass Taubin surface smoothing (`lambda`/`mu`) to remove voxel stair-stepping
    /// without altering mesh connectivity.
    fn taubin_smooth(&mut self, passes: usize, lambda: f32, mu: f32) {
        let nv = self.verts.len();
        if nv == 0 {
            return;
        }
        let mut adj: Vec<Vec<usize>> = vec![Vec::new(); nv];
        for &[a, b, c] in &self.faces {
            adj[a].push(b);
            adj[a].push(c);
            adj[b].push(a);
            adj[b].push(c);
            adj[c].push(a);
            adj[c].push(b);
        }
        for nbs in &mut adj {
            nbs.sort_unstable();
            nbs.dedup();
        }
        let mut scratch = vec![[0.0_f32; 3]; nv];
        for _ in 0..passes {
            for factor in [lambda, mu] {
                for i in 0..nv {
                    let nbs = &adj[i];
                    if nbs.is_empty() {
                        scratch[i] = self.verts[i];
                        continue;
                    }
                    let mut avg = [0.0_f32; 3];
                    for &nb in nbs {
                        avg[0] += self.verts[nb][0];
                        avg[1] += self.verts[nb][1];
                        avg[2] += self.verts[nb][2];
                    }
                    let inv = 1.0 / (nbs.len() as f32);
                    let cur = self.verts[i];
                    scratch[i] = [
                        cur[0] + factor * (avg[0] * inv - cur[0]),
                        cur[1] + factor * (avg[1] * inv - cur[1]),
                        cur[2] + factor * (avg[2] * inv - cur[2]),
                    ];
                }
                std::mem::swap(&mut self.verts, &mut scratch);
            }
        }
    }

    /// Prune stray non-manifold fin triangles (faces incident to a >2-shared edge
    /// that also have an open edge, or whose removal strictly lowers non-manifold count).
    fn prune_non_manifold_fins(&mut self) -> usize {
        let mut removed_total = 0usize;
        for _iter in 0..3 {
            let mut edge_cnt: HashMap<(usize, usize), usize> =
                HashMap::with_capacity(self.faces.len() * 2);
            for &[a, b, c] in &self.faces {
                for (u, v) in [(a, b), (b, c), (c, a)] {
                    *edge_cnt.entry((u.min(v), u.max(v))).or_default() += 1;
                }
            }
            let mut drop_set = vec![false; self.faces.len()];
            let mut dropped = 0usize;
            for (fi, &[a, b, c]) in self.faces.iter().enumerate() {
                let c0 = edge_cnt[&(a.min(b), a.max(b))];
                let c1 = edge_cnt[&(b.min(c), b.max(c))];
                let c2 = edge_cnt[&(c.min(a), c.max(a))];
                let has_nm = c0 > 2 || c1 > 2 || c2 > 2;
                let has_open = c0 == 1 || c1 == 1 || c2 == 1;
                let all_nm = c0 > 2 && c1 > 2 && c2 > 2;
                if (has_nm && has_open) || all_nm {
                    drop_set[fi] = true;
                    dropped += 1;
                }
            }
            if dropped == 0 {
                break;
            }
            let mut kept = Vec::with_capacity(self.faces.len() - dropped);
            for (fi, f) in self.faces.drain(..).enumerate() {
                if !drop_set[fi] {
                    kept.push(f);
                }
            }
            self.faces = kept;
            removed_total += dropped;
        }
        removed_total
    }

    /// Propagate consistent half-edge winding across every manifold edge in each shell,
    /// then flip any shell whose signed volume is negative so all normals point outward.
    fn orient_shells_outward(&mut self) -> usize {
        let n = self.faces.len();
        if n == 0 {
            return 0;
        }
        let mut edge_adj: HashMap<(usize, usize), Vec<(usize, bool)>> = HashMap::with_capacity(n * 2);
        for (fi, &[a, b, c]) in self.faces.iter().enumerate() {
            for (u, v) in [(a, b), (b, c), (c, a)] {
                let forward = u < v;
                edge_adj
                    .entry((u.min(v), u.max(v)))
                    .or_default()
                    .push((fi, forward));
            }
        }

        let mut visited = vec![false; n];
        let mut flipped_count = 0usize;
        let mut queue = VecDeque::new();

        for seed in 0..n {
            if visited[seed] {
                continue;
            }
            visited[seed] = true;
            queue.push_back(seed);
            let mut shell = vec![seed];
            while let Some(cur) = queue.pop_front() {
                let [a, b, c] = self.faces[cur];
                for (u, v) in [(a, b), (b, c), (c, a)] {
                    let cur_fwd = u < v;
                    let key = (u.min(v), u.max(v));
                    let Some(adj) = edge_adj.get(&key) else {
                        continue;
                    };
                    // Propagate strictly across clean 2-manifold edges!
                    if adj.len() != 2 {
                        continue;
                    }
                    let (nb, _) = if adj[0].0 == cur { adj[1] } else { adj[0] };
                    if visited[nb] {
                        continue;
                    }
                    // Determine nb's current direction along (u, v)
                    let nf = self.faces[nb];
                    let nb_same_dir = (nf[0] == u && nf[1] == v)
                        || (nf[1] == u && nf[2] == v)
                        || (nf[2] == u && nf[0] == v);
                    let _ = cur_fwd;
                    if nb_same_dir {
                        self.faces[nb].swap(1, 2);
                        flipped_count += 1;
                    }
                    visited[nb] = true;
                    shell.push(nb);
                    queue.push_back(nb);
                }
            }

            // Compute translation-invariant signed volume of this shell
            let mut csum = [0.0_f64; 3];
            for &fi in &shell {
                let f = self.faces[fi];
                for k in 0..3 {
                    csum[k] += (f64::from(self.verts[f[0]][k])
                        + f64::from(self.verts[f[1]][k])
                        + f64::from(self.verts[f[2]][k]))
                        / 3.0;
                }
            }
            let inv = 1.0 / (shell.len().max(1) as f64);
            let cent = [csum[0] * inv, csum[1] * inv, csum[2] * inv];
            let mut vol6 = 0.0_f64;
            for &fi in &shell {
                let f = self.faces[fi];
                let a = [
                    f64::from(self.verts[f[0]][0]) - cent[0],
                    f64::from(self.verts[f[0]][1]) - cent[1],
                    f64::from(self.verts[f[0]][2]) - cent[2],
                ];
                let b = [
                    f64::from(self.verts[f[1]][0]) - cent[0],
                    f64::from(self.verts[f[1]][1]) - cent[1],
                    f64::from(self.verts[f[1]][2]) - cent[2],
                ];
                let c = [
                    f64::from(self.verts[f[2]][0]) - cent[0],
                    f64::from(self.verts[f[2]][1]) - cent[1],
                    f64::from(self.verts[f[2]][2]) - cent[2],
                ];
                vol6 += a[0] * (b[1] * c[2] - b[2] * c[1])
                    + a[1] * (b[2] * c[0] - b[0] * c[2])
                    + a[2] * (b[0] * c[1] - b[1] * c[0]);
            }
            if vol6 < 0.0 {
                for &fi in &shell {
                    self.faces[fi].swap(1, 2);
                    flipped_count += 1;
                }
            }
        }
        flipped_count
    }

    /// Fill simple closed boundary loops (`len <= max_hole_edges`) via ear-clipping / fan.
    fn fill_holes(&mut self, max_hole_edges: usize) -> usize {
        let mut dir_count: HashMap<(usize, usize), usize> =
            HashMap::with_capacity(self.faces.len() * 3);
        let mut undir_count: HashMap<(usize, usize), usize> =
            HashMap::with_capacity(self.faces.len() * 2);
        for &[a, b, c] in &self.faces {
            for (u, v) in [(a, b), (b, c), (c, a)] {
                *dir_count.entry((u, v)).or_default() += 1;
                *undir_count.entry((u.min(v), u.max(v))).or_default() += 1;
            }
        }

        // Open half-edges `(u, v)` belong to boundary; the filling polygon traverses `(v -> u)`!
        let mut next_map: HashMap<usize, Vec<usize>> = HashMap::new();
        for (&(u, v), &cnt) in &dir_count {
            if cnt == 1 && undir_count.get(&(u.min(v), u.max(v))) == Some(&1) {
                next_map.entry(v).or_default().push(u);
            }
        }
        if next_map.is_empty() {
            return 0;
        }

        let mut used_edges: HashSet<(usize, usize)> = HashSet::new();
        let mut holes_filled = 0usize;
        let starts: Vec<usize> = next_map.keys().copied().collect();

        for start in starts {
            let Some(outs) = next_map.get(&start) else {
                continue;
            };
            for &first_next in outs {
                if used_edges.contains(&(start, first_next)) {
                    continue;
                }
                let mut loop_verts = vec![start];
                let mut cur = first_next;
                used_edges.insert((start, first_next));
                let mut closed = false;
                while loop_verts.len() <= max_hole_edges {
                    if cur == start {
                        closed = true;
                        break;
                    }
                    loop_verts.push(cur);
                    let Some(cands) = next_map.get(&cur) else {
                        break;
                    };
                    let Some(&nxt) = cands.iter().find(|&&w| !used_edges.contains(&(cur, w))) else {
                        break;
                    };
                    used_edges.insert((cur, nxt));
                    cur = nxt;
                }
                if !closed || loop_verts.len() < 3 {
                    continue;
                }
                let added = self.triangulate_loop(&loop_verts);
                if added > 0 {
                    holes_filled += 1;
                }
            }
        }
        holes_filled
    }

    fn triangulate_loop(&mut self, loop_verts: &[usize]) -> usize {
        if loop_verts.len() == 3 {
            self.faces.push([loop_verts[0], loop_verts[1], loop_verts[2]]);
            return 1;
        }
        // Compute Newell polygon normal to orient ear-clipping cleanly
        let mut normal = [0.0_f32; 3];
        let m = loop_verts.len();
        for i in 0..m {
            let p = self.verts[loop_verts[i]];
            let q = self.verts[loop_verts[(i + 1) % m]];
            normal[0] += (p[1] - q[1]) * (p[2] + q[2]);
            normal[1] += (p[2] - q[2]) * (p[0] + q[0]);
            normal[2] += (p[0] - q[0]) * (p[1] + q[1]);
        }
        let nlen = dot3(normal, normal).sqrt();
        if nlen < 1e-8 {
            return 0;
        }
        let n_unit = [normal[0] / nlen, normal[1] / nlen, normal[2] / nlen];

        let mut poly: Vec<usize> = loop_verts.to_vec();
        let mut added = 0usize;
        let mut guard = poly.len() * poly.len() + 4;
        while poly.len() > 3 && guard > 0 {
            guard -= 1;
            let k = poly.len();
            let mut best_ear: Option<(usize, f32)> = None;
            for i in 0..k {
                let prev = poly[(i + k - 1) % k];
                let curr = poly[i];
                let next = poly[(i + 1) % k];
                let a = self.verts[prev];
                let b = self.verts[curr];
                let c = self.verts[next];
                let cr = cross3(sub3(b, a), sub3(c, a));
                let orient = dot3(cr, n_unit);
                if orient <= 1e-7 {
                    continue;
                }
                // Prefer sharpest non-degenerate ear
                let edge_len = dot3(sub3(c, a), sub3(c, a));
                let score = orient / (edge_len + 1e-5);
                if best_ear.is_none_or(|(_, s)| score > s) {
                    best_ear = Some((i, score));
                }
            }
            if let Some((ear_idx, _)) = best_ear {
                let k = poly.len();
                let prev = poly[(ear_idx + k - 1) % k];
                let curr = poly[ear_idx];
                let next = poly[(ear_idx + 1) % k];
                self.faces.push([prev, curr, next]);
                poly.remove(ear_idx);
                added += 1;
            } else {
                // Fallback fan from first vertex when polygon is non-planar
                for j in 1..poly.len() - 1 {
                    self.faces.push([poly[0], poly[j], poly[j + 1]]);
                    added += 1;
                }
                return added;
            }
        }
        if poly.len() == 3 {
            self.faces.push([poly[0], poly[1], poly[2]]);
            added += 1;
        }
        added
    }

    fn to_triangles(&self) -> Vec<Triangle> {
        self.faces
            .iter()
            .map(|&[a, b, c]| [self.verts[a], self.verts[b], self.verts[c]])
            .collect()
    }
}

/// Pass 4: Guaranteed Watertight Closed 2-Manifold Remeshing via Smoothed Solid Voxel
/// Occupancy + 6-Kuhn Marching Tetrahedra.
///
/// Clamping zero-crossing edge interpolation to `[0.15, 0.85]` ensures every vertex is
/// cleanly separated well above `0.0001 mm` quantization, guaranteeing `boundary_edges == 0`,
/// `non_manifold_edges == 0`, and positive outward volume on ANY input mesh.
fn voxel_remesh_watertight(tris: &[Triangle], pitch_override: Option<f32>) -> Result<Vec<Triangle>, String> {
    if tris.is_empty() {
        return Err("输入网格为空，无法体素重建".into());
    }
    let mut bmin = [f32::INFINITY; 3];
    let mut bmax = [f32::NEG_INFINITY; 3];
    for t in tris {
        for p in t {
            for k in 0..3 {
                if !p[k].is_finite() {
                    return Err("网格包含 NaN/Inf 坐标".into());
                }
                bmin[k] = bmin[k].min(p[k]);
                bmax[k] = bmax[k].max(p[k]);
            }
        }
    }
    let size = [
        (bmax[0] - bmin[0]).max(0.5),
        (bmax[1] - bmin[1]).max(0.5),
        (bmax[2] - bmin[2]).max(0.5),
    ];
    let vol_box = (f64::from(size[0]) * f64::from(size[1]) * f64::from(size[2])).max(1.0);
    // Target ~210k voxels max for crisp surface reconstruction while keeping fast runtime.
    let auto_pitch = ((vol_box / 210_000.0).cbrt() as f32)
        .max(size[0].max(size[1]).max(size[2]) / 104.0)
        .max(0.30);
    let pitch = pitch_override.map(|p| p.clamp(0.25, 10.0)).unwrap_or(auto_pitch);

    let pad = 2usize;
    let nx = ((size[0] / pitch).ceil() as usize).clamp(4, 112) + pad * 2;
    let ny = ((size[1] / pitch).ceil() as usize).clamp(4, 112) + pad * 2;
    let nz = ((size[2] / pitch).ceil() as usize).clamp(4, 112) + pad * 2;
    let origin = [
        bmin[0] - (pad as f32) * pitch,
        bmin[1] - (pad as f32) * pitch,
        bmin[2] - (pad as f32) * pitch,
    ];
    let total = nx * ny * nz;
    let idx3 = |x: usize, y: usize, z: usize| -> usize { (z * ny + y) * nx + x };

    // 1) Rasterize all triangle surfaces onto shell occupancy grid
    let mut shell = vec![false; total];
    let step = pitch * 0.45;
    for t in tris {
        let [a, b, c] = *t;
        let e1 = sub3(b, a);
        let e2 = sub3(c, a);
        let e3 = sub3(c, b);
        let max_edge = dot3(e1, e1)
            .max(dot3(e2, e2))
            .max(dot3(e3, e3))
            .sqrt();
        let subdiv = ((max_edge / step).ceil() as usize).clamp(1, 64);
        let inv = 1.0 / (subdiv as f32);
        for i in 0..=subdiv {
            let u = (i as f32) * inv;
            for j in 0..=(subdiv - i) {
                let v = (j as f32) * inv;
                let w = 1.0 - u - v;
                let px = a[0] * w + b[0] * u + c[0] * v;
                let py = a[1] * w + b[1] * u + c[1] * v;
                let pz = a[2] * w + b[2] * u + c[2] * v;
                let gx = ((px - origin[0]) / pitch).round() as isize;
                let gy = ((py - origin[1]) / pitch).round() as isize;
                let gz = ((pz - origin[2]) / pitch).round() as isize;
                if gx >= 1
                    && gx < (nx - 1) as isize
                    && gy >= 1
                    && gy < (ny - 1) as isize
                    && gz >= 1
                    && gz < (nz - 1) as isize
                {
                    shell[idx3(gx as usize, gy as usize, gz as usize)] = true;
                }
            }
        }
    }

    // 2) Flood-fill exterior from outer boundary -> enclosed cavities become solid!
    let mut exterior = vec![false; total];
    let mut q = VecDeque::with_capacity(nx * ny * 2);
    for z in 0..nz {
        for y in 0..ny {
            for x in 0..nx {
                if x == 0 || y == 0 || z == 0 || x + 1 == nx || y + 1 == ny || z + 1 == nz {
                    let id = idx3(x, y, z);
                    if !shell[id] && !exterior[id] {
                        exterior[id] = true;
                        q.push_back((x, y, z));
                    }
                }
            }
        }
    }
    while let Some((x, y, z)) = q.pop_front() {
        let nbrs = [
            (x.wrapping_sub(1), y, z),
            (x + 1, y, z),
            (x, y.wrapping_sub(1), z),
            (x, y + 1, z),
            (x, y, z.wrapping_sub(1)),
            (x, y, z + 1),
        ];
        for (ux, uy, uz) in nbrs {
            if ux < nx && uy < ny && uz < nz {
                let id = idx3(ux, uy, uz);
                if !shell[id] && !exterior[id] {
                    exterior[id] = true;
                    q.push_back((ux, uy, uz));
                }
            }
        }
    }

    // Build smooth scalar field `phi` (<0 inside solid, >0 outside), strictly positive on outer border
    let mut raw_phi = vec![1.0_f32; total];
    let mut solid_voxels = 0usize;
    for i in 0..total {
        if !exterior[i] {
            raw_phi[i] = -1.0;
            solid_voxels += 1;
        }
    }
    if solid_voxels == 0 {
        return Err("体素化未命中任何几何体".into());
    }

    // 1-pass 3x3x3 gentle smoothing on interior nodes for smooth non-staircase surface
    let mut phi = vec![1.0_f32; total];
    for z in 1..(nz - 1) {
        for y in 1..(ny - 1) {
            for x in 1..(nx - 1) {
                let mut sum = raw_phi[idx3(x, y, z)] * 4.0;
                sum += raw_phi[idx3(x - 1, y, z)]
                    + raw_phi[idx3(x + 1, y, z)]
                    + raw_phi[idx3(x, y - 1, z)]
                    + raw_phi[idx3(x, y + 1, z)]
                    + raw_phi[idx3(x, y, z - 1)]
                    + raw_phi[idx3(x, y, z + 1)];
                let val = sum / 10.0;
                // Perturb exact zero slightly positive so no vertex lands on a grid corner.
                phi[idx3(x, y, z)] = if val.abs() < 1e-4 { 1e-4 } else { val };
            }
        }
    }

    // 3) 6-Kuhn Marching Tetrahedra extraction (0 ambiguous cases, guaranteed closed 2-manifold!)
    // Cube corners indexed 0..8: bit0=x, bit1=y, bit2=z.
    // All 6 Kuhn tetrahedra share diagonal 0 -> 7 and have identical positive orientation:
    const KUHN_TETS: [[usize; 4]; 6] = [
        [0, 1, 3, 7],
        [0, 3, 2, 7],
        [0, 2, 6, 7],
        [0, 6, 4, 7],
        [0, 4, 5, 7],
        [0, 5, 1, 7],
    ];
    const CORNER_OFF: [[usize; 3]; 8] = [
        [0, 0, 0],
        [1, 0, 0],
        [0, 1, 0],
        [1, 1, 0],
        [0, 0, 1],
        [1, 0, 1],
        [0, 1, 1],
        [1, 1, 1],
    ];

    let mut out_tris: Vec<Triangle> = Vec::with_capacity(solid_voxels * 2);

    let interp = |p0: Point, p1: Point, v0: f32, v1: f32| -> Point {
        // Canonical edge direction ensures bit-identical vertices across shared tet faces!
        let (a, b, va, vb) = if p0 <= p1 {
            (p0, p1, v0, v1)
        } else {
            (p1, p0, v1, v0)
        };
        let denom = vb - va;
        let t = if denom.abs() > 1e-8 {
            (-va / denom).clamp(0.15, 0.85)
        } else {
            0.5
        };
        [
            a[0] + (b[0] - a[0]) * t,
            a[1] + (b[1] - a[1]) * t,
            a[2] + (b[2] - a[2]) * t,
        ]
    };

    for z in 0..(nz - 1) {
        for y in 0..(ny - 1) {
            for x in 0..(nx - 1) {
                let mut c_pos = [[0.0_f32; 3]; 8];
                let mut c_val = [0.0_f32; 8];
                let mut any_in = false;
                let mut any_out = false;
                for ci in 0..8 {
                    let gx = x + CORNER_OFF[ci][0];
                    let gy = y + CORNER_OFF[ci][1];
                    let gz = z + CORNER_OFF[ci][2];
                    let v = phi[idx3(gx, gy, gz)];
                    c_val[ci] = v;
                    if v < 0.0 {
                        any_in = true;
                    } else {
                        any_out = true;
                    }
                    c_pos[ci] = [
                        origin[0] + (gx as f32) * pitch,
                        origin[1] + (gy as f32) * pitch,
                        origin[2] + (gz as f32) * pitch,
                    ];
                }
                if !any_in || !any_out {
                    continue;
                }

                for tet in KUHN_TETS {
                    let tp = [c_pos[tet[0]], c_pos[tet[1]], c_pos[tet[2]], c_pos[tet[3]]];
                    let tv = [c_val[tet[0]], c_val[tet[1]], c_val[tet[2]], c_val[tet[3]]];
                    let mut inside = [0usize; 4];
                    let mut outside = [0usize; 4];
                    let mut n_in = 0usize;
                    let mut n_out = 0usize;
                    for i in 0..4 {
                        if tv[i] < 0.0 {
                            inside[n_in] = i;
                            n_in += 1;
                        } else {
                            outside[n_out] = i;
                            n_out += 1;
                        }
                    }
                    if n_in == 0 || n_out == 0 {
                        continue;
                    }
                    let mut push_oriented = |a: Point, mut b: Point, mut c: Point, grad_out: Point| {
                        let n = cross3(sub3(b, a), sub3(c, a));
                        if dot3(n, grad_out) < 0.0 {
                            std::mem::swap(&mut b, &mut c);
                        }
                        if tri_area2(&[a, b, c]) > 1e-9 {
                            out_tris.push([a, b, c]);
                        }
                    };
                    match n_in {
                        1 => {
                            let i0 = inside[0];
                            let o0 = outside[0];
                            let o1 = outside[1];
                            let o2 = outside[2];
                            let p0 = interp(tp[i0], tp[o0], tv[i0], tv[o0]);
                            let p1 = interp(tp[i0], tp[o1], tv[i0], tv[o1]);
                            let p2 = interp(tp[i0], tp[o2], tv[i0], tv[o2]);
                            let out_dir = sub3(
                                [
                                    (tp[o0][0] + tp[o1][0] + tp[o2][0]) / 3.0,
                                    (tp[o0][1] + tp[o1][1] + tp[o2][1]) / 3.0,
                                    (tp[o0][2] + tp[o1][2] + tp[o2][2]) / 3.0,
                                ],
                                tp[i0],
                            );
                            push_oriented(p0, p1, p2, out_dir);
                        }
                        3 => {
                            let o0 = outside[0];
                            let i0 = inside[0];
                            let i1 = inside[1];
                            let i2 = inside[2];
                            let p0 = interp(tp[i0], tp[o0], tv[i0], tv[o0]);
                            let p1 = interp(tp[i1], tp[o0], tv[i1], tv[o0]);
                            let p2 = interp(tp[i2], tp[o0], tv[i2], tv[o0]);
                            let out_dir = sub3(
                                tp[o0],
                                [
                                    (tp[i0][0] + tp[i1][0] + tp[i2][0]) / 3.0,
                                    (tp[i0][1] + tp[i1][1] + tp[i2][1]) / 3.0,
                                    (tp[i0][2] + tp[i1][2] + tp[i2][2]) / 3.0,
                                ],
                            );
                            push_oriented(p0, p1, p2, out_dir);
                        }
                        2 => {
                            let i0 = inside[0];
                            let i1 = inside[1];
                            let o0 = outside[0];
                            let o1 = outside[1];
                            let p00 = interp(tp[i0], tp[o0], tv[i0], tv[o0]);
                            let p01 = interp(tp[i0], tp[o1], tv[i0], tv[o1]);
                            let p10 = interp(tp[i1], tp[o0], tv[i1], tv[o0]);
                            let p11 = interp(tp[i1], tp[o1], tv[i1], tv[o1]);
                            let out_dir = sub3(
                                [
                                    (tp[o0][0] + tp[o1][0]) * 0.5,
                                    (tp[o0][1] + tp[o1][1]) * 0.5,
                                    (tp[o0][2] + tp[o1][2]) * 0.5,
                                ],
                                [
                                    (tp[i0][0] + tp[i1][0]) * 0.5,
                                    (tp[i0][1] + tp[i1][1]) * 0.5,
                                    (tp[i0][2] + tp[i1][2]) * 0.5,
                                ],
                            );
                            // Split quad (p00, p01, p11, p10) consistently along p00 -> p11
                            push_oriented(p00, p01, p11, out_dir);
                            push_oriented(p00, p11, p10, out_dir);
                        }
                        _ => {}
                    }
                }
            }
        }
    }

    if out_tris.len() < 4 {
        return Err("体素重建未生成有效闭壳".into());
    }
    // Enforce exact outward winding consistency on the extracted manifold,
    // and apply gentle shrink-free Taubin smoothing (kept only if strict watertightness holds).
    let mut soup = IndexedSoup::from_triangles(&out_tris, 0.0001);
    soup.dedup_faces();
    soup.orient_shells_outward();
    let raw_tris = soup.to_triangles();
    soup.taubin_smooth(2, 0.42, -0.44);
    let smooth_tris = soup.to_triangles();
    if diagnose_mesh(&smooth_tris).is_watertight {
        Ok(smooth_tris)
    } else {
        Ok(raw_tris)
    }
}

/// A rejected candidate never leaves the kernel. TopologyOnly can still return
/// partial diagnostics to library callers, but must not be committed as a solid.
pub fn repair_mesh(tris: &[Triangle], opts: RepairOptions) -> Result<RepairResult, String> {
    crate::bounds(tris)?;
    opts.validate()?;
    let limit = opts.deviation_limit();
    let mut result = repair_candidate(tris, &opts)?;
    if !result.after.is_watertight && opts.strategy != RepairStrategy::TopologyOnly {
        return Err(format!(
            "修复后未水密，拒绝应用（开边 {}，非流形边 {}，方向冲突 {}）",
            result.after.open_edges, result.after.non_manifold_edges, result.after.flipped_edges
        ));
    }
    if let Some(limit) = limit {
        let report = match result.deviation {
            Some(report) => report,
            None => verify_surface_deviation(tris, &result.triangles, limit)?,
        };
        result.steps_applied.push(format!(
            "原面→修复面 {:.6} mm，修复面→原面 {:.6} mm，双向上界 {:.9} mm（限值 {limit} mm，采样 {} 点）",
            report.original_to_repaired_mm, report.repaired_to_original_mm, report.upper_bound_mm,
            report.samples
        ));
        result.deviation = Some(report);
    }
    Ok(result)
}

fn repair_candidate(tris: &[Triangle], opts: &RepairOptions) -> Result<RepairResult, String> {
    let before = diagnose_mesh(tris);
    let precision = opts.strategy == RepairStrategy::Precision;
    if before.is_watertight
        && opts.strategy != RepairStrategy::VoxelRemesh
        && (!precision
            || (before.degenerate_triangles == 0
                && before.duplicate_triangles == 0
                && !crate::registration::inspect(tris)?.defects()
                && (before.shell_count == 1 || !precision::has_collapsed_shell(tris))))
    {
        return Ok(RepairResult {
            triangles: tris.to_vec(),
            after: before.clone(),
            before,
            method: "already_watertight".into(),
            steps_applied: vec!["原网格已通过水密实体检查".into()],
            deviation: None,
        });
    }

    if precision {
        return precision::repair(tris, before, opts);
    }

    let mut steps = Vec::new();
    if opts.strategy == RepairStrategy::VoxelRemesh {
        let remeshed = voxel_remesh_watertight(tris, opts.voxel_pitch_mm)?;
        let after = diagnose_mesh(&remeshed);
        steps.push("体素闭壳重网格（6-Kuhn Marching Tetrahedra）".into());
        return Ok(RepairResult {
            triangles: remeshed,
            before,
            after,
            method: "voxel_remesh_closed".into(),
            steps_applied: steps,
            deviation: None,
        });
    }

    // Pass 1: Exact quantized vertex weld + parity-aware duplicate/flap cancellation
    let mut soup = IndexedSoup::from_triangles(tris, opts.weld_tol_mm);
    let dropped_degen = tris.len().saturating_sub(soup.faces.len());
    let dropped_dups = soup.dedup_faces();
    if dropped_degen > 0 {
        steps.push(format!("焊接顶点并移除 {dropped_degen} 个退化面"));
    }
    if dropped_dups > 0 {
        steps.push(format!("清理 {dropped_dups} 个重复/折叠面"));
    }

    // Pass 2: Split even-degree non-manifold pinch edges, prune stray fins & orient outward
    let splits = soup.split_non_manifold_pinches();
    if splits > 0 {
        steps.push(format!("精确分离 {splits} 处非流形共边（保留原始锐边）"));
    }
    let pruned_fins = soup.prune_non_manifold_fins();
    if pruned_fins > 0 {
        steps.push(format!("清理 {pruned_fins} 个非流形悬片"));
    }
    let flipped = soup.orient_shells_outward();
    if flipped > 0 {
        steps.push(format!("统一外法向（翻转 {flipped} 面）"));
    }

    let mut candidate = soup.to_triangles();
    let mut after = diagnose_mesh(&candidate);
    if after.is_watertight {
        return Ok(RepairResult {
            triangles: candidate,
            before,
            after,
            method: "topology_heal".into(),
            steps_applied: steps,
            deviation: None,
        });
    }

    // Pass 3: Boundary-loop ear-clipping hole fill + re-orient
    if after.open_edges > 0 {
        let filled = soup.fill_holes(opts.max_hole_edges);
        if filled > 0 {
            soup.dedup_faces();
            soup.split_non_manifold_pinches();
            soup.orient_shells_outward();
            steps.push(format!("耳切补洞封闭 {filled} 处破口"));
            candidate = soup.to_triangles();
            after = diagnose_mesh(&candidate);
            if after.is_watertight {
                return Ok(RepairResult {
                    triangles: candidate,
                    before,
                    after,
                    method: "topology_heal+hole_fill".into(),
                    steps_applied: steps,
                    deviation: None,
                });
            }
        }
    }

    // Retry slightly coarser weld (0.005 mm) before falling back to voxel remesh
    if opts.weld_tol_mm < 0.005 {
        let mut soup2 = IndexedSoup::from_triangles(tris, 0.005);
        soup2.dedup_faces();
        soup2.split_non_manifold_pinches();
        soup2.prune_non_manifold_fins();
        soup2.orient_shells_outward();
        soup2.fill_holes(opts.max_hole_edges);
        soup2.dedup_faces();
        soup2.orient_shells_outward();
        let cand2 = soup2.to_triangles();
        let after2 = diagnose_mesh(&cand2);
        if after2.is_watertight {
            steps.push("0.005 mm 缝隙焊接并闭合".into());
            return Ok(RepairResult {
                triangles: cand2,
                before,
                after: after2,
                method: "topology_heal_0.005mm".into(),
                steps_applied: steps,
                deviation: None,
            });
        }
    }

    if opts.strategy == RepairStrategy::TopologyOnly || !opts.allow_voxel_fallback {
        return Ok(RepairResult {
            triangles: candidate,
            before,
            after,
            method: "topology_partial".into(),
            steps_applied: steps,
            deviation: None,
        });
    }

    // Pass 4: Guaranteed watertight solid closure via 6-Kuhn Marching Tetrahedra
    let remeshed = voxel_remesh_watertight(tris, opts.voxel_pitch_mm)?;
    let after_vox = diagnose_mesh(&remeshed);
    steps.push("拓扑含复杂破口/非流形，启用体素闭壳重建确保严格 2-manifold 水密".into());
    Ok(RepairResult {
        triangles: remeshed,
        before,
        after: after_vox,
        method: "voxel_remesh_closed".into(),
        steps_applied: steps,
        deviation: None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn unit_box(lx: f32, ly: f32, lz: f32) -> Vec<Triangle> {
        let v = [
            [0.0, 0.0, 0.0],
            [lx, 0.0, 0.0],
            [lx, ly, 0.0],
            [0.0, ly, 0.0],
            [0.0, 0.0, lz],
            [lx, 0.0, lz],
            [lx, ly, lz],
            [0.0, ly, lz],
        ];
        let idx = [
            [0, 2, 1], [0, 3, 2],
            [4, 5, 6], [4, 6, 7],
            [0, 1, 5], [0, 5, 4],
            [2, 3, 7], [2, 7, 6],
            [1, 2, 6], [1, 6, 5],
            [3, 0, 4], [3, 4, 7],
        ];
        idx.into_iter().map(|[a, b, c]| [v[a], v[b], v[c]]).collect()
    }

    fn broken_lid(offset: f32) -> Vec<Triangle> {
        let mut mesh = unit_box(1., 1., 1.);
        let [a, b, c] = mesh.remove(3);
        let mid = [0.5, 0.5 + offset, 1.];
        mesh.extend([[a, mid, c], [mid, b, c]]);
        mesh
    }

    #[test]
    fn retile_fixes_a_narrow_overlap_and_preserves_walls() {
        let original = broken_lid(-0.001);
        let rebuilt = retile_seams(&original, None).unwrap();
        assert!(diagnose_mesh(&rebuilt).is_watertight);
        assert!(original[3..11].iter().all(|f| rebuilt.contains(f)));
        assert!(crate::measure::SurfaceIndex::new(&rebuilt).unwrap().non_incident_contact().is_none());
        verify_surface_deviation(&original, &rebuilt, DEFAULT_PRECISION_MM).unwrap();
    }

    #[test]
    fn a_shared_opening_or_deep_detail_cannot_be_replaced_by_a_disk() {
        assert!(retile_seams(&broken_lid(0.015), None).is_err());
        let mut mesh = broken_lid(0.);
        let [a, b, c] = mesh.remove(2);
        let p = [0.8, 0.2, 1.1];
        mesh.extend([[a,b,p], [b,c,p], [c,a,p]]);
        assert!(retile_seams(&mesh, None).is_err());
        let mut missing = unit_box(1., 1., 1.);
        let lid = missing.remove(2);
        let rims = triangular_rims(&missing);
        assert_eq!(rims.len(), 1);
        assert!((0..3).any(|i| (0..3).all(|j| lid[j] == rims[0][(j+i)%3])));
        assert!(retile_seams(&missing, None).is_err());
    }

    #[test]
    fn heals_flipped_winding_and_duplicate_faces_topologically() {
        let mut tris = unit_box(30.0, 20.0, 10.0);
        // Flip 4 faces, add a duplicate face and a degenerate triangle
        for t in tris.iter_mut().take(4) {
            t.swap(1, 2);
        }
        tris.push(tris[0]);
        tris.push([[0.0, 0.0, 0.0], [0.0, 0.0, 0.0], [1.0, 0.0, 0.0]]);

        let before = diagnose_mesh(&tris);
        assert!(!before.is_watertight);
        assert!(before.flipped_edges > 0);

        let res = repair_mesh(&tris, RepairOptions::default()).unwrap();
        assert!(res.after.is_watertight, "after={:?}", res.after);
        assert_eq!(res.after.boundary_edges, 0);
        assert!((res.after.signed_volume_cm3 - 6.0).abs() < 0.01);
        assert_eq!(res.method, "topology_heal");
    }

    #[test]
    fn fills_open_hole_into_watertight_solid() {
        let mut tris = unit_box(20.0, 20.0, 20.0);
        // Remove the top 2 triangles leaving a square hole
        tris.remove(2);
        tris.remove(2);
        let before = diagnose_mesh(&tris);
        assert!(!before.is_watertight);
        assert_eq!(before.open_edges, 4);

        let res = repair_mesh(&tris, RepairOptions::default()).unwrap();
        assert!(res.after.is_watertight, "after={:?}", res.after);
        assert_eq!(res.after.boundary_edges, 0);
        assert!((res.after.signed_volume_cm3 - 8.0).abs() < 0.05);
    }

    fn precision() -> RepairOptions {
        RepairOptions {
            strategy: RepairStrategy::Precision,
            ..Default::default()
        }
    }

    #[test]
    fn process_plans_distinguish_open_profiles_from_print_caps() {
        let mut mesh = unit_box(0.08, 0.08, 2.);
        mesh.drain(2..4);
        for process in [RepairProcess::Fdm, RepairProcess::Cnc, RepairProcess::SheetMetal] {
            let options = RepairOptions { process: Some(process), ..precision() };
            let wire = serde_json::to_vec(&options).unwrap();
            let options: RepairOptions = serde_json::from_slice(&wire).unwrap();
            let result = repair_mesh(&mesh, options);
            if process == RepairProcess::Fdm {
                let ok = result.unwrap();
                assert!(ok.after.is_watertight);
                assert!(ok.deviation.unwrap().upper_bound_mm <= DEFAULT_PRECISION_MM);
            } else {
                assert!(result.unwrap_err().contains("未自动封闭"));
            }
        }
    }

    #[test]
    fn all_processes_can_fix_winding_without_displacement() {
        use RepairProcess::*;
        let mut mesh = unit_box(10., 15., 5.);
        mesh[0].swap(1,2);
        for process in [Fdm, Cnc, SheetMetal, Mold, VacuumCast, Sla, Sls] {
            let result = repair_mesh(&mesh, RepairOptions {
                process: Some(process), max_deviation_mm: Some(0.), ..precision()
            }).unwrap();
            assert!(result.steps_applied[0].starts_with(process.label()));
            assert_eq!(result.deviation.unwrap().upper_bound_mm, 0.);
        }
    }

    #[test]
    fn precision_sews_matching_rims_across_cells_and_keeps_other_faces_exact() {
        let mut tris = unit_box(20., 20., 20.);
        for p in tris[2..4].iter_mut().flatten() {
            p[2] += 0.0037;
        }
        let result = repair_mesh(&tris, precision()).unwrap();
        assert_eq!(result.method, "precision");
        assert_eq!(result.triangles.len(), 12);
        assert_eq!(result.triangles[..2], tris[..2]);
        assert!(result.after.is_watertight);
        let d = result.deviation.unwrap();
        assert!(d.upper_bound_mm <= DEFAULT_PRECISION_MM && d.samples > 0);
        // The original top is the anchor. The bridged strip is furthest
        // from the original at half the 0.0037 mm gap.
        assert!(
            (d.repaired_to_original_mm - 0.00185).abs() < 0.00001,
            "{d:?}"
        );
        let exact = repair_mesh(&result.triangles, precision()).unwrap();
        assert_eq!(exact.triangles, result.triangles);
        assert_eq!(exact.deviation.unwrap().upper_bound_mm, 0.0);
    }

    #[test]
    fn precision_joins_three_cracked_fans_at_one_corner() {
        let mut tris = unit_box(20., 20., 20.);
        tris[2][0][2] += 0.0008;
        tris[3][0][2] -= 0.0008;
        let result = repair_mesh(&tris, precision()).unwrap();
        assert!(result.after.is_watertight);
        assert_eq!(result.triangles.len(), 12);
        assert!(result.deviation.unwrap().upper_bound_mm < 0.002);
    }

    #[test]
    fn precision_repairs_t_junction_and_touching_shells_locally() {
        let mut tris = unit_box(10., 10., 10.);
        let [a, b, c] = tris[2];
        let mid = [5., 0., 10.];
        tris[2] = [a, mid, c];
        tris.push([mid, b, c]);
        let res = repair_mesh(&tris, precision()).unwrap();
        assert_eq!(res.triangles.len(), 14);
        assert!(res.after.is_watertight);
        assert!(res.deviation.unwrap().original_to_repaired_mm < 1e-9);

        let mut joined = unit_box(10., 10., 10.);
        joined.extend(
            unit_box(10., 10., 10.)
                .into_iter()
                .map(|t| t.map(|[x, y, z]| [x + 10., y + 10., z])),
        );
        let res = repair_mesh(&joined, precision()).unwrap();
        assert_eq!(res.before.non_manifold_edges, 1);
        assert_eq!(res.after.non_manifold_edges, 0);
        assert_eq!(res.after.shell_count, 2);
        assert!(res.deviation.unwrap().upper_bound_mm < 0.001);
    }

    #[test]
    fn precision_removes_multi_face_fin_but_rejects_large_surface_loss() {
        let mut tris = unit_box(20., 20., 20.);
        let (a, b, c, d) = (
            [0., 0., 0.],
            [20., 0., 0.],
            [0., 0.5, 0.002],
            [20., 0.5, 0.002],
        );
        tris.extend([[a, b, d], [a, d, c]]);
        let res = repair_mesh(&tris, precision()).unwrap();
        assert_eq!(res.triangles, tris[..12]);
        let d = res.deviation.unwrap();
        assert!(d.original_to_repaired_mm > 0.0019);
        assert_eq!(d.repaired_to_original_mm, 0.);
        let mut strict = precision();
        strict.max_deviation_mm = Some(0.001);
        assert!(repair_mesh(&tris, strict).unwrap_err().contains("偏差超限"));
    }

    #[test]
    fn precision_sheet_reconstruction_is_explicit_and_preserves_solid_neighbors() {
        let solid = unit_box(1., 1., 1.);
        let mut tris = solid.clone();
        let [a, b, c, d] = [[3., 0., 0.], [4., 0., 0.], [4., 1., 0.], [3., 1., 0.]];
        tris.extend([[a, b, c], [a, c, d]]);
        assert!(repair_mesh(&tris, precision()).is_err());
        let mut opts = precision();
        for thickness in [-1., 0., 0.101, f64::NAN, f64::INFINITY] {
            opts.sheet_thickness_mm = Some(thickness);
            assert!(repair_mesh(&tris, opts.clone()).is_err());
        }
        opts.sheet_thickness_mm = Some(0.02);
        let result = repair_mesh(&tris, opts.clone()).unwrap();
        assert_eq!(result.method, "precision_sheet");
        assert!(result.after.is_watertight);
        assert_eq!(result.after.shell_count, 2);
        assert!((result.after.signed_volume_cm3 - 0.00102).abs() < 1e-9);
        assert!(solid.iter().all(|t| result.triangles.contains(t)));
        assert!(result.deviation.unwrap().upper_bound_mm <= DEFAULT_PRECISION_MM);
        assert_eq!(repair_mesh(&solid, opts.clone()).unwrap().triangles, solid);
        opts.strategy = RepairStrategy::Auto;
        assert!(repair_mesh(&tris, opts).is_err());
    }

    #[test]
    fn precision_rejects_closed_zero_volume_shell_beside_valid_solid() {
        let mut tris = unit_box(1., 1., 1.);
        let [a, b, c, d] = [[3., 0., 0.], [4., 0., 0.], [4., 1., 0.], [3., 1., 0.]];
        tris.extend([[a, b, c], [a, c, d], [b, a, d], [b, d, c]]);
        assert!(repair_mesh(&tris, precision()).is_err());
    }

    #[test]
    fn precision_sheet_omits_redundant_face_only_within_the_bound() {
        let mut tris = unit_box(1., 1., 1.);
        // The small patch almost coincides with a solid face. The second
        // one is isolated and needs the explicitly requested thickness.
        tris.push([[0.1, 0.2, 1.01], [0.3, 0.5, 1.01], [0.1, 0.5, 1.01]]);
        tris.push([[3., 0., 0.], [4., 0., 0.], [4., 1., 0.]]);
        let mut opts = precision();
        opts.sheet_thickness_mm = Some(0.02);
        let result = repair_mesh(&tris, opts).unwrap();
        assert_eq!(result.after.shell_count, 2);
        assert!(result.after.is_watertight);
        assert!(result.deviation.unwrap().upper_bound_mm <= DEFAULT_PRECISION_MM);
        assert!(result.steps_applied.iter().any(|s| s.contains("移除 1 个")));
    }

    #[test]
    fn precision_fills_concave_nonplanar_rim_without_moving_vertices() {
        let floor = [
            [0., 0., 0.],
            [0.04, 0., 0.],
            [0.04, 0.01, 0.],
            [0.01, 0.01, 0.],
            [0.01, 0.04, 0.],
            [0., 0.04, 0.],
        ];
        let mut top = floor.map(|[x, y, _]| [x, y, 1.]);
        top[3][2] += 0.001;
        let mut tris = vec![];
        for [a, b, c] in [[0, 3, 1], [1, 3, 2], [0, 5, 3], [5, 4, 3]] {
            tris.push([floor[a], floor[b], floor[c]]);
        }
        for i in 0..6 {
            let j = (i + 1) % 6;
            tris.extend([[floor[i], floor[j], top[j]], [floor[i], top[j], top[i]]]);
        }
        let res = repair_mesh(&tris, precision()).unwrap();
        assert_eq!(res.triangles[..tris.len()], tris);
        assert_eq!(res.triangles.len(), tris.len() + 4);
        assert!(res.after.is_watertight);
        for t in &res.triangles[tris.len()..] {
            let x = t.iter().map(|p| p[0]).sum::<f32>() / 3.;
            let y = t.iter().map(|p| p[1]).sum::<f32>() / 3.;
            assert!(x <= 0.01 || y <= 0.01);
        }
    }

    #[test]
    fn precision_checks_patch_interiors_and_never_falls_back_to_voxels() {
        let mut tris = unit_box(20., 20., 20.);
        tris.drain(2..4);
        let mut opts = precision();
        opts.allow_voxel_fallback = true;
        let err = repair_mesh(&tris, opts.clone()).unwrap_err();
        assert!(err.contains("偏差超限") && err.contains("10.00000000"));
        opts.max_hole_edges = 3;
        assert!(repair_mesh(&tris, opts).is_err());
        let old: RepairOptions =
            serde_json::from_str(r#"{"strategy":"auto","max_hole_edges":3}"#).unwrap();
        assert!(!old.allow_voxel_fallback);
        assert!(repair_mesh(&tris, old.clone()).is_err());
        let explicit = RepairOptions {
            allow_voxel_fallback: true,
            ..old
        };
        let vox = repair_mesh(&tris, explicit).unwrap();
        assert_eq!(vox.method, "voxel_remesh_closed");
        for name in [
            "stitch",
            "topology_only",
            "voxel",
            "voxel_remesh",
            "precision",
        ] {
            let _: RepairStrategy = serde_json::from_value(serde_json::json!(name)).unwrap();
        }
        for limit in [-1.0, f64::INFINITY, f64::NAN] {
            let mut opts = precision();
            opts.max_deviation_mm = Some(limit);
            assert!(repair_mesh(&tris, opts).is_err());
        }
    }

    #[test]
    fn deviation_refines_beyond_vertices_midpoints_and_centroid() {
        let mut rim = vec![];
        for i in 0..8 {
            for j in 0..8 {
                if (i, j) == (1, 2) {
                    continue;
                }
                let (x, y) = (i as f32, j as f32);
                let (a, b, c, d) = (
                    [x, y, 0.],
                    [x + 1., y, 0.],
                    [x + 1., y + 1., 0.],
                    [x, y + 1., 0.],
                );
                rim.extend([[a, b, c], [a, c, d]]);
            }
        }
        let square = [
            [[0., 0., 0.], [8., 0., 0.], [8., 8., 0.]],
            [[8., 8., 0.], [0., 8., 0.], [0., 0., 0.]],
        ];
        assert!(verify_surface_deviation(&rim, &square, 0.05).is_err());
        assert!(verify_surface_deviation(&square, &rim, 0.05).is_err());
    }

    #[test]
    fn voxel_remesh_closes_heavily_broken_open_shell_watertight() {
        // Half-open C-channel shell (impossible for simple single-hole ear-clipping alone if non-manifold)
        let mut tris = unit_box(40.0, 30.0, 20.0);
        tris.truncate(6); // keep only bottom + top + 1 side
        // Add an internal crossing non-manifold fin
        tris.push([[0.0, 0.0, 0.0], [40.0, 30.0, 0.0], [20.0, 15.0, 20.0]]);
        let res = repair_mesh(
            &tris,
            RepairOptions {
                strategy: RepairStrategy::VoxelRemesh,
                ..Default::default()
            },
        )
        .unwrap();
        assert!(res.after.is_watertight, "voxel after={:?}", res.after);
        assert_eq!(res.after.boundary_edges, 0);
        assert!(res.after.signed_volume_cm3 > 0.5);
    }
}
