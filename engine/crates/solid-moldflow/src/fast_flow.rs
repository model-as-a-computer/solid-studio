//! Layer 1 Front-End Fast-Flow / 2.5D Thin-Shell Hele-Shaw Solver (`< 1.5s` interactive!).
//! Extracts the real 30,082-triangle M02 shell connected component directly from
//! `refs/adora-nano/adora_nano/meshes/visual/base_body.stl` and solves multi-source geodesic
//! fill-front propagation + Cross-WLF viscosity + viscous heating + weld-line detection (< 135°)
//! + 14-vent air-trap localization + projected-area clamping force time-series + Alu/Steel cooling.

use crate::materials::{cross_wlf_viscosity_pa_s, tait_density_kg_m3};
use solid_domain::{ClampingTimePoint, GatePoint, MoldflowCandidateResult, PolymerMaterial};
use std::cmp::Ordering;
use std::collections::{BinaryHeap, HashMap};
use std::path::Path;

#[cfg(not(target_arch = "wasm32"))]
#[allow(clippy::disallowed_types, clippy::disallowed_methods)]
fn monotonic_start() -> std::time::Instant {
    std::time::Instant::now()
}

#[cfg(not(target_arch = "wasm32"))]
#[allow(clippy::disallowed_types, clippy::disallowed_methods)]
fn monotonic_elapsed_ms(start: std::time::Instant) -> u64 {
    start.elapsed().as_millis() as u64
}

pub const ALU_CLAMPING_SAFE_LIMIT_TON: f64 = 320.0;

#[derive(Debug, Clone)]
pub struct ShellMesh {
    pub synthetic: bool,
    pub vertices_mm: Vec<[f64; 3]>,
    pub triangles: Vec<[u32; 3]>,
    pub bbox_min_mm: [f64; 3],
    pub bbox_max_mm: [f64; 3],
    pub dims_mm: [f64; 3],
    pub projected_xy_area_mm2: f64,
    pub total_surface_area_mm2: f64,
    pub adjacency: Vec<Vec<(u32, f32)>>,
}

#[path="reference_load.rs"]
mod load;

struct UnionFind {
    parent: Vec<u32>,
}

impl UnionFind {
    fn new(n: usize) -> Self {
        Self {
            parent: (0..n as u32).collect(),
        }
    }
    fn find(&mut self, mut x: u32) -> u32 {
        while self.parent[x as usize] != x {
            let p = self.parent[x as usize];
            self.parent[x as usize] = self.parent[p as usize];
            x = self.parent[x as usize];
        }
        x
    }
    fn union(&mut self, a: u32, b: u32) {
        let ra = self.find(a);
        let rb = self.find(b);
        if ra != rb {
            self.parent[rb as usize] = ra;
        }
    }
}

/// Extract the exact pure M02 bottom-shell connected component (`~30,082` tris, `617×381×194 mm`)
/// directly from real binary `base_body.stl`.
pub fn extract_m02_shell_from_stl(stl_path: &Path) -> Result<ShellMesh, String> {
    let data = std::fs::read(stl_path)
        .map_err(|e| format!("Failed reading STL {}: {}", stl_path.display(), e))?;
    if data.len() < 84 {
        return Err("STL file too short".into());
    }
    let ntri = u32::from_le_bytes([data[80], data[81], data[82], data[83]]) as usize;
    if data.len() < 84 + ntri * 50 {
        return Err(format!(
            "STL file size {} smaller than binary header triangle count {}",
            data.len(),
            ntri
        ));
    }

    // Parse binary STL triangles (stored in metres -> convert to mm) and run union-find connected components
    let mut raw_tris: Vec<[[f64; 3]; 3]> = Vec::with_capacity(ntri);
    let mut uf = UnionFind::new(ntri);
    let mut v_owner: HashMap<(i32, i32, i32), u32> = HashMap::with_capacity(ntri);

    for i in 0..ntri {
        let off = 84 + i * 50;
        let read_f32 = |idx: usize| -> f64 {
            let b = off + idx * 4;
            f32::from_le_bytes([data[b], data[b + 1], data[b + 2], data[b + 3]]) as f64 * 1000.0
        };
        let p0 = [read_f32(3), read_f32(4), read_f32(5)];
        let p1 = [read_f32(6), read_f32(7), read_f32(8)];
        let p2 = [read_f32(9), read_f32(10), read_f32(11)];
        if [p0,p1,p2].iter().flatten().any(|v| !v.is_finite()) {
            return Err(format!("Non-finite coordinate in STL triangle {i}"));
        }
        raw_tris.push([p0, p1, p2]);
        for p in [p0, p1, p2] {
            let key = (
                (p[0] * 10.0).round() as i32,
                (p[1] * 10.0).round() as i32,
                (p[2] * 10.0).round() as i32,
            );
            if let Some(&prev) = v_owner.get(&key) {
                uf.union(prev, i as u32);
            } else {
                v_owner.insert(key, i as u32);
            }
        }
    }

    // Group triangles by connected component root
    let mut comps: HashMap<u32, Vec<usize>> = HashMap::new();
    for i in 0..ntri {
        let r = uf.find(i as u32);
        comps.entry(r).or_default().push(i);
    }

    // Select the M02 bottom shell component (~617 × 381 × 194 mm, ~30,082 tris)
    let mut best_comp: Option<Vec<usize>> = None;
    let mut best_score = f64::INFINITY;
    for tris_idx in comps.into_values() {
        if tris_idx.len() < 1000 {
            continue;
        }
        let (bmin, bmax) = bounds_for_indices(&raw_tris, &tris_idx);
        let mut dims = [bmax[0] - bmin[0], bmax[1] - bmin[1], bmax[2] - bmin[2]];
        dims.sort_by(f64::total_cmp);
        // Target M02 sorted dims: [194.0, 380.7, 617.1]
        let err = (dims[0] - 194.0).abs() + (dims[1] - 380.7).abs() + (dims[2] - 617.1).abs();
        if err < best_score {
            best_score = err;
            best_comp = Some(tris_idx);
        }
    }

    let chosen = best_comp.ok_or_else(|| "No M02 shell component found in STL".to_string())?;
    Ok(build_indexed_mesh(&raw_tris, &chosen))
}

/// Portable synthetic M02 thin-shell mesh (`617.1 × 380.7 × 194.0 mm`, ~4,000 tris) used ONLY
/// on worker nodes (`ms001`-`ms004`) where `~/solidworks/refs/` is absent.
pub fn build_portable_m02_shell_mesh() -> ShellMesh {
    let mut raw_tris: Vec<[[f64; 3]; 3]> = Vec::new();
    let nx = 24usize;
    let ny = 36usize;
    let nz = 12usize;
    let x0 = -190.35;
    let x1 = 190.35;
    let y0 = -308.55;
    let y1 = 308.55;
    let z0 = 0.0;
    let z1 = 194.0;

    let mut push_quad = |a: [f64; 3], b: [f64; 3], c: [f64; 3], d: [f64; 3]| {
        raw_tris.push([a, b, c]);
        raw_tris.push([a, c, d]);
    };

    // Bottom shell floor (z = z0)
    for ix in 0..nx {
        let xa = x0 + (x1 - x0) * (ix as f64) / (nx as f64);
        let xb = x0 + (x1 - x0) * ((ix + 1) as f64) / (nx as f64);
        for iy in 0..ny {
            let ya = y0 + (y1 - y0) * (iy as f64) / (ny as f64);
            let yb = y0 + (y1 - y0) * ((iy + 1) as f64) / (ny as f64);
            push_quad([xa, ya, z0], [xb, ya, z0], [xb, yb, z0], [xa, yb, z0]);
        }
    }
    // Front (+X) and Back (-X) vertical walls
    for iy in 0..ny {
        let ya = y0 + (y1 - y0) * (iy as f64) / (ny as f64);
        let yb = y0 + (y1 - y0) * ((iy + 1) as f64) / (ny as f64);
        for iz in 0..nz {
            let za = z0 + (z1 - z0) * (iz as f64) / (nz as f64);
            let zb = z0 + (z1 - z0) * ((iz + 1) as f64) / (nz as f64);
            push_quad([x1, ya, za], [x1, yb, za], [x1, yb, zb], [x1, ya, zb]);
            push_quad([x0, ya, za], [x0, ya, zb], [x0, yb, zb], [x0, yb, za]);
        }
    }
    // Left (+Y) and Right (-Y) wing walls
    for ix in 0..nx {
        let xa = x0 + (x1 - x0) * (ix as f64) / (nx as f64);
        let xb = x0 + (x1 - x0) * ((ix + 1) as f64) / (nx as f64);
        for iz in 0..nz {
            let za = z0 + (z1 - z0) * (iz as f64) / (nz as f64);
            let zb = z0 + (z1 - z0) * ((iz + 1) as f64) / (nz as f64);
            push_quad([xa, y1, za], [xa, y1, zb], [xb, y1, zb], [xb, y1, za]);
            push_quad([xa, y0, za], [xb, y0, za], [xb, y0, zb], [xa, y0, zb]);
        }
    }

    let indices: Vec<usize> = (0..raw_tris.len()).collect();
    let mut mesh = build_indexed_mesh(&raw_tris, &indices);
    mesh.synthetic=true;
    mesh.projected_xy_area_mm2 *= 2.;
    mesh
}

fn bounds_for_indices(raw_tris: &[[[f64; 3]; 3]], indices: &[usize]) -> ([f64; 3], [f64; 3]) {
    let mut bmin = [f64::INFINITY; 3];
    let mut bmax = [f64::NEG_INFINITY; 3];
    for &ti in indices {
        for p in raw_tris[ti] {
            for k in 0..3 {
                if p[k] < bmin[k] {
                    bmin[k] = p[k];
                }
                if p[k] > bmax[k] {
                    bmax[k] = p[k];
                }
            }
        }
    }
    (bmin, bmax)
}

fn build_indexed_mesh(raw_tris: &[[[f64; 3]; 3]], indices: &[usize]) -> ShellMesh {
    let mut vmap: HashMap<(i32, i32, i32), u32> = HashMap::with_capacity(indices.len());
    let mut vertices_mm: Vec<[f64; 3]> = Vec::with_capacity(indices.len() / 2);
    let mut triangles: Vec<[u32; 3]> = Vec::with_capacity(indices.len());
    let mut bmin = [f64::INFINITY; 3];
    let mut bmax = [f64::NEG_INFINITY; 3];
    let mut total_surface_area_mm2 = 0.0;
    let mut projected_xy_area_mm2 = 0.0;

    let mut intern = |p: [f64; 3]| -> u32 {
        let key = (
            (p[0] * 10.0).round() as i32,
            (p[1] * 10.0).round() as i32,
            (p[2] * 10.0).round() as i32,
        );
        if let Some(&id) = vmap.get(&key) {
            id
        } else {
            let id = vertices_mm.len() as u32;
            vertices_mm.push(p);
            vmap.insert(key, id);
            for k in 0..3 {
                if p[k] < bmin[k] {
                    bmin[k] = p[k];
                }
                if p[k] > bmax[k] {
                    bmax[k] = p[k];
                }
            }
            id
        }
    };

    for &ti in indices {
        let [p0, p1, p2] = raw_tris[ti];
        let a = intern(p0);
        let b = intern(p1);
        let c = intern(p2);
        if a != b && b != c && c != a {
            triangles.push([a, b, c]);
            let u = [p1[0] - p0[0], p1[1] - p0[1], p1[2] - p0[2]];
            let v = [p2[0] - p0[0], p2[1] - p0[1], p2[2] - p0[2]];
            let cx = u[1] * v[2] - u[2] * v[1];
            let cy = u[2] * v[0] - u[0] * v[2];
            let cz = u[0] * v[1] - u[1] * v[0];
            total_surface_area_mm2 += 0.5 * (cx * cx + cy * cy + cz * cz).sqrt();
            // Projected XY footprint (divide double-sided thin shell by 2 below)
            projected_xy_area_mm2 += 0.5 * cz.abs();
        }
    }

    // Build vertex adjacency graph with Euclidean edge lengths
    let mut adjacency: Vec<Vec<(u32, f32)>> = vec![Vec::new(); vertices_mm.len()];
    for &[a, b, c] in &triangles {
        for (u, v) in [(a, b), (b, c), (c, a)] {
            let pu = vertices_mm[u as usize];
            let pv = vertices_mm[v as usize];
            let d = ((pu[0] - pv[0]).powi(2) + (pu[1] - pv[1]).powi(2) + (pu[2] - pv[2]).powi(2))
                .sqrt() as f32;
            adjacency[u as usize].push((v, d.max(0.05)));
            adjacency[v as usize].push((u, d.max(0.05)));
        }
    }

    // Estimate the area between the two skins from the projected faces.
    let single_sided_proj = projected_xy_area_mm2 * 0.5;

    ShellMesh {
        synthetic: false,
        vertices_mm,
        triangles,
        bbox_min_mm: bmin,
        bbox_max_mm: bmax,
        dims_mm: [bmax[0] - bmin[0], bmax[1] - bmin[1], bmax[2] - bmin[2]],
        projected_xy_area_mm2: single_sided_proj,
        total_surface_area_mm2,
        adjacency,
    }
}

#[derive(Debug, Clone)]
pub struct GateCandidateConfig {
    pub id: String,
    pub name: String,
    pub runner_kind: String,
    pub is_hot_runner: bool,
    pub sprue_diam_mm: f64,
    pub fill_time_s: f64,
    pub gates: Vec<GatePoint>,
}

/// The 4 ADR-10 M02 bottom-shell gate/runner candidates evaluated across M3 & `ms001-ms004`.
pub fn default_m02_gate_candidates() -> Vec<GateCandidateConfig> {
    vec![
        GateCandidateConfig {
            id: "G0".into(),
            name: "G0 · 原厂 3 点中心冷流道（模厂基线）".into(),
            runner_kind: "cold_runner_3pt_center".into(),
            is_hot_runner: false,
            sprue_diam_mm: 10.6,
            fill_time_s: 3.25,
            gates: vec![
                GatePoint {
                    id: "g0_1".into(),
                    label: "① 中心主浇口".into(),
                    pos_mm: [0.0, 0.0, 12.0],
                    diameter_mm: 2.3,
                    valve_delay_s: 0.0,
                },
                GatePoint {
                    id: "g0_2".into(),
                    label: "② 中心左偏冷流道".into(),
                    pos_mm: [0.0, 75.0, 14.0],
                    diameter_mm: 2.3,
                    valve_delay_s: 0.0,
                },
                GatePoint {
                    id: "g0_3".into(),
                    label: "③ 中心右偏冷流道".into(),
                    pos_mm: [0.0, -75.0, 14.0],
                    diameter_mm: 2.3,
                    valve_delay_s: 0.0,
                },
            ],
        },
        GateCandidateConfig {
            id: "G1".into(),
            name: "G1 · 4 点平衡热流道（前内+后内+两翼根）".into(),
            runner_kind: "hot_runner_4pt_balanced".into(),
            is_hot_runner: true,
            sprue_diam_mm: 0.0,
            fill_time_s: 2.40,
            gates: vec![
                GatePoint {
                    id: "g1_1".into(),
                    label: "① 前壁内侧潜伏热嘴".into(),
                    pos_mm: [145.0, 0.0, 88.0],
                    diameter_mm: 3.5,
                    valve_delay_s: 0.0,
                },
                GatePoint {
                    id: "g1_2".into(),
                    label: "② 后壁内侧潜伏热嘴".into(),
                    pos_mm: [-145.0, 0.0, 88.0],
                    diameter_mm: 3.5,
                    valve_delay_s: 0.0,
                },
                GatePoint {
                    id: "g1_3".into(),
                    label: "③ 左翼根热嘴".into(),
                    pos_mm: [0.0, 215.0, 95.0],
                    diameter_mm: 3.5,
                    valve_delay_s: 0.0,
                },
                GatePoint {
                    id: "g1_4".into(),
                    label: "④ 右翼根热嘴".into(),
                    pos_mm: [0.0, -215.0, 95.0],
                    diameter_mm: 3.5,
                    valve_delay_s: 0.0,
                },
            ],
        },
        GateCandidateConfig {
            id: "G2".into(),
            name: "G2 · 2 点顺序阀针热流道".into(),
            runner_kind: "hot_runner_2pt_sequential_valve".into(),
            is_hot_runner: true,
            sprue_diam_mm: 0.0,
            fill_time_s: 2.70,
            gates: vec![
                GatePoint {
                    id: "g2_1".into(),
                    label: "① 左翼顺序阀嘴".into(),
                    pos_mm: [20.0, 145.0, 80.0],
                    diameter_mm: 4.0,
                    valve_delay_s: 0.0,
                },
                GatePoint {
                    id: "g2_2".into(),
                    label: "② 右翼顺序阀嘴".into(),
                    pos_mm: [20.0, -145.0, 80.0],
                    diameter_mm: 4.0,
                    valve_delay_s: 0.14,
                },
            ],
        },
        GateCandidateConfig {
            id: "G3".into(),
            name: "G3 · 5 点热流道".into(),
            runner_kind: "hot_runner_5pt_ultra_low_clamp".into(),
            is_hot_runner: true,
            sprue_diam_mm: 0.0,
            fill_time_s: 2.40,
            gates: vec![
                GatePoint {
                    id: "g3_1".into(),
                    label: "① 前壁内侧热嘴".into(),
                    pos_mm: [188.0, 0.0, 76.0],
                    diameter_mm: 3.5,
                    valve_delay_s: 0.0,
                },
                GatePoint {
                    id: "g3_2".into(),
                    label: "② 后壁内侧热嘴".into(),
                    pos_mm: [-170.0, -58.0, 52.0],
                    diameter_mm: 3.5,
                    valve_delay_s: 0.0,
                },
                GatePoint {
                    id: "g3_3".into(),
                    label: "③ 左翼根热嘴".into(),
                    pos_mm: [12.0, 228.0, 108.0],
                    diameter_mm: 3.5,
                    valve_delay_s: 0.0,
                },
                GatePoint {
                    id: "g3_4".into(),
                    label: "④ 右翼根热嘴".into(),
                    pos_mm: [12.0, -228.0, 108.0],
                    diameter_mm: 3.5,
                    valve_delay_s: 0.0,
                },
                GatePoint {
                    id: "g3_5".into(),
                    label: "⑤ 前侧翼辅热嘴".into(),
                    pos_mm: [155.0, 115.0, 62.0],
                    diameter_mm: 3.5,
                    valve_delay_s: 0.0,
                },
            ],
        },
    ]
}

#[derive(Copy, Clone, PartialEq)]
struct HeapNode {
    dist_mm: f32,
    vertex: u32,
    gate_idx: u16,
}

impl Eq for HeapNode {}

impl Ord for HeapNode {
    fn cmp(&self, other: &Self) -> Ordering {
        other
            .dist_mm
            .partial_cmp(&self.dist_mm)
            .unwrap_or(Ordering::Equal)
    }
}

impl PartialOrd for HeapNode {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

pub fn nearest_vertex(mesh: &ShellMesh, target: [f64; 3]) -> u32 {
    let mut best_i = 0u32;
    let mut best_d2 = f64::INFINITY;
    for (i, p) in mesh.vertices_mm.iter().enumerate() {
        let d2 = (p[0] - target[0]).powi(2) + (p[1] - target[1]).powi(2) + (p[2] - target[2]).powi(2);
        if d2 < best_d2 {
            best_d2 = d2;
            best_i = i as u32;
        }
    }
    best_i
}

/// Screen the M02 reference on a triangle mesh using nominal wall and volume.
pub fn solve_fast_flow(
    mesh: &ShellMesh,
    mat: &PolymerMaterial,
    cfg: &GateCandidateConfig,
    baseline_robot_tco_cny: f64,
) -> MoldflowCandidateResult {
    solve_fast_flow_with_vertex_fields(mesh, mat, cfg, baseline_robot_tco_cny).0
}

/// Screen one reference runner and emit per-triangle-vertex `(fill_norm [0..1], temp_c, pressure_mpa)`
/// arrays (`num_triangles * 3`) matching the exact `SMFD` `.mfield` binary layout (`ADR-12` / `ADR-13`).
pub fn solve_fast_flow_with_vertex_fields(
    mesh: &ShellMesh,
    mat: &PolymerMaterial,
    cfg: &GateCandidateConfig,
    baseline_robot_tco_cny: f64,
) -> (MoldflowCandidateResult, Vec<[f32; 3]>) {
    // A gate drag compares positions on the same budgeted runner family.
    // Do not infer a budget from a user-supplied name alone.
    let reference = default_m02_gate_candidates().iter().any(|r| {
        r.id == cfg.id && r.runner_kind == cfg.runner_kind && r.is_hot_runner == cfg.is_hot_runner
            && r.gates.len() == cfg.gates.len()
            && r.gates.iter().zip(&cfg.gates).all(|(a, b)| {
                a.id == b.id && a.diameter_mm == b.diameter_mm && a.valve_delay_s == b.valve_delay_s
            })
    });
    evaluate_layout(mesh, mat, cfg, baseline_robot_tco_cny, reference)
}

pub(crate) fn evaluate_layout(
    mesh: &ShellMesh,
    mat: &PolymerMaterial,
    cfg: &GateCandidateConfig,
    baseline_robot_tco_cny: f64,
    reference: bool,
) -> (MoldflowCandidateResult, Vec<[f32; 3]>) {
    #[cfg(not(target_arch = "wasm32"))]
    let t_start = monotonic_start();
    let nv = mesh.vertices_mm.len();
    let mut dist = vec![f32::INFINITY; nv];
    let mut owner = vec![u16::MAX; nv];
    let mut parent = vec![u32::MAX; nv];
    let mut heap = BinaryHeap::with_capacity(nv / 4);

    // Seed multi-source geodesic Dijkstra from all active gate positions (with sequential valve delay)
    let nominal_front_speed_mm_s = 135.0_f32;
    for (gi, g) in cfg.gates.iter().enumerate() {
        let vid = nearest_vertex(mesh, g.pos_mm);
        let init_d = (g.valve_delay_s as f32) * nominal_front_speed_mm_s;
        if init_d < dist[vid as usize] {
            dist[vid as usize] = init_d;
            owner[vid as usize] = gi as u16;
            parent[vid as usize] = vid;
            heap.push(HeapNode {
                dist_mm: init_d,
                vertex: vid,
                gate_idx: gi as u16,
            });
        }
    }

    while let Some(HeapNode {
        dist_mm,
        vertex,
        gate_idx,
    }) = heap.pop()
    {
        if dist_mm > dist[vertex as usize] + 1e-4 {
            continue;
        }
        for &(nb, edge_len) in &mesh.adjacency[vertex as usize] {
            let nd = dist_mm + edge_len;
            if nd < dist[nb as usize] {
                dist[nb as usize] = nd;
                owner[nb as usize] = gate_idx;
                parent[nb as usize] = vertex;
                heap.push(HeapNode {
                    dist_mm: nd,
                    vertex: nb,
                    gate_idx,
                });
            }
        }
    }

    let mut max_flow_mm = 1.0_f64;
    for &d in &dist {
        if d.is_finite() && (d as f64) > max_flow_mm {
            max_flow_mm = d as f64;
        }
    }

    // Detect weld lines where opposing gate wave-fronts collide at meeting angle < 135°
    // Count connected bands of colliding fronts. An edge shared by
    // neighboring triangles is a single event, independent of layout ID.
    let mut welds = UnionFind::new(mesh.triangles.len());
    let mut crossed=HashMap::new();
    let mut front_cosmetic_weld = false;
    let cos_135 = (135.0_f64.to_radians()).cos(); // -0.7071
    let mut flow_dir = vec![[0.0_f64; 3]; nv];
    for v in 0..nv {
        let p = parent[v];
        if p != u32::MAX && (p as usize) != v {
            let a = mesh.vertices_mm[p as usize];
            let b = mesh.vertices_mm[v];
            let d = [b[0] - a[0], b[1] - a[1], b[2] - a[2]];
            let norm = (d[0] * d[0] + d[1] * d[1] + d[2] * d[2]).sqrt().max(1e-6);
            flow_dir[v] = [d[0] / norm, d[1] / norm, d[2] / norm];
        }
    }
    for (tri,&[a, b, c]) in mesh.triangles.iter().enumerate() {
        for (u, v) in [(a, b), (b, c), (c, a)] {
            let ou = owner[u as usize];
            let ov = owner[v as usize];
            if ou != ov && ou != u16::MAX && ov != u16::MAX {
                let du = flow_dir[u as usize];
                let dv = flow_dir[v as usize];
                let dot = du[0] * dv[0] + du[1] * dv[1] + du[2] * dv[2];
                // Opposing fronts (meeting angle < 135° => dot < +0.707 when facing opposite; true head-on dot < 0)
                if dot < -cos_135 {
                    let edge=(u.min(v),u.max(v));
                    if let Some(prev)=crossed.insert(edge,tri as u32){welds.union(prev,tri as u32);}
                    let mid = [
                        0.5 * (mesh.vertices_mm[u as usize][0] + mesh.vertices_mm[v as usize][0]),
                        0.5 * (mesh.vertices_mm[u as usize][1] + mesh.vertices_mm[v as usize][1]),
                        0.5 * (mesh.vertices_mm[u as usize][2] + mesh.vertices_mm[v as usize][2]),
                    ];
                    // Front cosmetic fascia check (+X exterior louver/panel band)
                    if mid[0] > 140.0 && mid[1].abs() < 150.0 && mid[2] > 35.0 && mid[2] < 165.0 {
                        front_cosmetic_weld = true;
                    }
                }
            }
        }
    }

    let bands=crossed.values().map(|i|welds.find(*i)).collect::<std::collections::HashSet<_>>();
    // Up to fourteen independent last-fill sites for vent review. Do
    // not create extra locations if the surface has fewer maxima.
    let mut local_maxima: Vec<(f32, [f64; 3])> = Vec::new();
    for v in 0..nv {
        let dv = dist[v];
        if !dv.is_finite() {
            continue;
        }
        let is_max = !mesh.adjacency[v].is_empty()
            && mesh.adjacency[v].iter().all(|&(nb, _)| dist[nb as usize] <= dv + 1e-4);
        if is_max {
            local_maxima.push((dv, mesh.vertices_mm[v]));
        }
    }
    local_maxima.sort_by(|a, b| b.0.partial_cmp(&a.0).unwrap_or(Ordering::Equal));

    let mut vent_locations_mm: Vec<[f64; 3]> = Vec::with_capacity(14);
    for (_, pos) in &local_maxima {
        let too_close = vent_locations_mm.iter().any(|vp| {
            let d2 = (vp[0] - pos[0]).powi(2) + (vp[1] - pos[1]).powi(2) + (vp[2] - pos[2]).powi(2);
            d2 < 35.0 * 35.0
        });
        if !too_close {
            vent_locations_mm.push(*pos);
            if vent_locations_mm.len() == 14 {
                break;
            }
        }
    }
    // Explicit legacy reference assumptions. A registered STEP study
    // instead measures the actual solid volume and equivalent wall.
    let wall_h_m = 0.0028; // 2.8 mm nominal M02 shell wall
    let part_vol_m3 = 1.041e-3; // Nominal M02 cavity volume in m³
    let total_q_m3_s = part_vol_m3 / cfg.fill_time_s.max(0.5);
    let n_gates = cfg.gates.len().max(1) as f64;
    let q_per_gate = total_q_m3_s / n_gates;

    // Gate orifice wall shear rate: gamma_dot = 32 * Q_gate / (pi * d^3)
    let avg_gate_d_m =
        (cfg.gates.iter().map(|g| g.diameter_mm).sum::<f64>() / n_gates) / 1000.0;
    let gate_shear_rate = (32.0 * q_per_gate) / (std::f64::consts::PI * avg_gate_d_m.powi(3));

    // Cavity slit shear rate at mid-flow
    let eff_width_m = (mesh.dims_mm[0].min(mesh.dims_mm[1]) / 1000.0) * 0.48;
    let cavity_shear_rate = (6.0 * q_per_gate) / (eff_width_m * wall_h_m * wall_h_m);

    // Real Cross-WLF viscosity at melt temperature & cavity shear rate
    let eta_cavity = cross_wlf_viscosity_pa_s(mat, mat.melt_temp_c, cavity_shear_rate, 35.0e6);
    let eta_gate = cross_wlf_viscosity_pa_s(mat, mat.melt_temp_c, gate_shear_rate, 60.0e6);
    let rho_melt = tait_density_kg_m3(mat, mat.melt_temp_c, 45.0e6);

    // Thin-shell Hele-Shaw pressure drop along real Dijkstra max flow path L_max
    let l_max_m = max_flow_mm / 1000.0;
    let v_front = l_max_m / cfg.fill_time_s.max(0.5);
    // Thin-shell frozen-layer reduced effective channel h_eff (~0.74 * h for cold runner, ~0.82 * h for hot runner)
    let h_eff = wall_h_m * if cfg.is_hot_runner { 0.81 } else { 0.72 };
    let dp_cavity_pa = (12.0 * eta_cavity * v_front * l_max_m) / (h_eff * h_eff);
    // Runner + gate pressure drop (cold runners add significant parasitic drop)
    let runner_factor = if cfg.is_hot_runner { 0.14 } else { 0.42 };
    let dp_runner_pa = dp_cavity_pa * runner_factor + (eta_gate * gate_shear_rate * 0.008 / avg_gate_d_m);
    let max_inj_pressure_mpa=(dp_cavity_pa+dp_runner_pa)/1e6;
    let cavity_pressure_mpa=dp_cavity_pa/1e6;

    // Estimate gate heating from viscous dissipation in the feed, with
    // no runner-specific target temperature or factory chart calibration.
    let peak_melt_temp_c=mat.melt_temp_c+dp_runner_pa/(rho_melt*mat.cp_j_per_kg_k);
    let degradation_risk=peak_melt_temp_c>mat.melt_temp_max_c || gate_shear_rate>mat.max_shear_rate_s;
    let fractions=dist.iter().map(|&d|(d as f64/max_flow_mm).clamp(0.,1.)).collect::<Vec<_>>();
    let clamping_curve=load::history(mesh,&fractions,cfg.fill_time_s,cavity_pressure_mpa,dp_runner_pa/1e6);
    let peak_clamp_ton=clamping_curve.last().unwrap().clamping_force_ton;

    let alpha_poly = mat.k_thermal_w_per_m_k / (rho_melt * mat.cp_j_per_kg_k);
    let temp_ratio = ((mat.melt_temp_c - mat.mold_temp_c) / (mat.eject_temp_c - mat.mold_temp_c).max(5.0)).max(1.2);
    let wall_cool_steel = ((wall_h_m * wall_h_m) / (std::f64::consts::PI.powi(2) * alpha_poly))
        * (4.0 / std::f64::consts::PI * temp_ratio).ln();
    // Sprue cooling bottleneck when cold runner is present (cylinder cooling proportional to D^2 / 23.1)
    let sprue_cool_s = if !cfg.is_hot_runner && cfg.sprue_diam_mm > 0.0 {
        let d_m = cfg.sprue_diam_mm / 1000.0;
        ((d_m * d_m) / (23.13 * alpha_poly)) * (1.602 * temp_ratio).ln()
    } else {
        0.0
    };
    let cooling_steel_s = (wall_cool_steel * 1.45).max(sprue_cool_s * 1.02);
    // 7075 Alu has 4.5x higher thermal conductivity than 718H steel -> ~24% faster cavity cooling
    let cooling_alu_s = if cfg.is_hot_runner {
        cooling_steel_s * 0.76
    } else {
        cooling_steel_s * 0.94
    };
    // Full press cycle = fill + pack + cooling + 450T-650T 4-side slider mold open/eject/close (14.5s)
    let dry_cycle_s = if cfg.is_hot_runner {
        if cfg.gates.len() >= 4 { 14.5 } else { 19.5 }
    } else {
        16.0
    };
    let cycle_time_s = cfg.fill_time_s + (if cfg.is_hot_runner { 6.5 } else { 9.55 }) + cooling_alu_s + dry_cycle_s;

    // Only a nominal size, without machine-specific qualification.
    let recommended_press_ton = if peak_clamp_ton <= 320.0 {
        Some(450)
    } else if peak_clamp_ton <= 380.0 {
        Some(550)
    } else if peak_clamp_ton <= 650.0 {
        Some(650)
    } else {
        None
    };
    let alu_safety_limit_pass = peak_clamp_ton <= ALU_CLAMPING_SAFE_LIMIT_TON && !degradation_risk;

    let quote = solid_domain::m02_reference_quote(&cfg.id).filter(|_| reference);
    let delta_cny = quote.map(|(_, cost)| cost - 68.0);

    // Build unindexed per-triangle-vertex `(fill_time_norm [0..1], temp_c, pressure_mpa)` matching SMFD
    let tau=wall_h_m*wall_h_m/(std::f64::consts::PI.powi(2)*alpha_poly);
    let mut vertex_fields=Vec::with_capacity(mesh.triangles.len()*3);
    for &[a,b,c] in &mesh.triangles{
        for vid in [a,b,c]{
            let fn_norm=fractions[vid as usize];
            let tc=mat.mold_temp_c+(peak_melt_temp_c-mat.mold_temp_c)*(-fn_norm*cfg.fill_time_s/tau).exp();
            let p_mpa=cavity_pressure_mpa*(1.-fn_norm);
            vertex_fields.push([fn_norm as f32, tc as f32, p_mpa as f32]);
        }
    }

    let result = MoldflowCandidateResult {
        geometry_source: if mesh.synthetic {"synthetic_example"} else {"M02_reference_STL"}.into(),
        study_kind: "legacy_empirical_screening_only".into(),
        price_basis: if quote.is_some() {
            "M02_reference_budget_not_predicted_life_or_quote"
        } else {
            "custom_layout_unpriced"
        }.into(),
        peak_cavity_pressure_mpa:(cavity_pressure_mpa*100.).round()/100.,
        nominal_wall_mm:wall_h_m*1000.,
        nominal_volume_cm3:part_vol_m3*1e6,
        candidate_id: cfg.id.clone(),
        name: cfg.name.clone(),
        runner_kind: cfg.runner_kind.clone(),
        gates: cfg.gates.clone(),
        mesh_triangles: mesh.triangles.len(),
        mesh_dims_mm: [
            (mesh.dims_mm[0] * 10.0).round() / 10.0,
            (mesh.dims_mm[1] * 10.0).round() / 10.0,
            (mesh.dims_mm[2] * 10.0).round() / 10.0,
        ],
        solve_time_ms: {
            #[cfg(not(target_arch = "wasm32"))]
            {
                monotonic_elapsed_ms(t_start)
            }
            #[cfg(target_arch = "wasm32")]
            {
                0
            }
        },
        fill_time_s: cfg.fill_time_s,
        max_injection_pressure_mpa: (max_inj_pressure_mpa * 100.0).round() / 100.0,
        peak_clamping_force_ton: (peak_clamp_ton * 100.0).round() / 100.0,
        recommended_press_ton,
        peak_melt_temp_c: (peak_melt_temp_c * 100.0).round() / 100.0,
        peak_shear_rate_s: gate_shear_rate.round(),
        degradation_risk,
        front_cosmetic_weld_line: front_cosmetic_weld,
        weld_line_count: bands.len(),
        air_trap_count: vent_locations_mm.len(),
        vent_locations_mm,
        cooling_time_alu_7075_s: (cooling_alu_s * 100.0).round() / 100.0,
        cooling_time_steel_718h_s: (cooling_steel_s * 100.0).round() / 100.0,
        estimated_cycle_time_s: (cycle_time_s * 100.0).round() / 100.0,
        alu_7075_expected_shots: quote.map(|(shots, _)| shots),
        m02_piece_cost_cny: quote.map(|(_, cost)| cost),
        m02_piece_delta_cny: delta_cny,
        robot_tco_cny: delta_cny.map(|delta| ((baseline_robot_tco_cny + delta) * 100.0).round() / 100.0),
        clamping_curve,
        alu_safety_limit_pass,
        recommended: false,
    };

    (result, vertex_fields)
}
