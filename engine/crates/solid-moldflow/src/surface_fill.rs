//! Geometry-specific fast filling comparison. Geodesic shell flow, an
//! equivalent slit thickness (2V/A), family-estimated Cross-WLF viscosity
//! and an optional volume-cooling study for completed gate edits.
//! Transient drags use only a one-dimensional time estimate. This reduced model cannot
//! certify a press, predict a 3D short shot or replace a volume-flow solve.
use crate::bvh_undercut::TriMeshMm;
use crate::materials_db::{cross_wlf_eta_50, resolve_mold_grade, tait_specific_vol_50};
use crate::packing_cooling::{solve_bound, PackingCoolingRequest};
use serde::{Deserialize, Serialize};
use solid_domain::mold_inputs::{Feed, MoldInputs, ToolMetal};
use solid_geometry::{contains, dfm, Point, Triangle};
use std::{
    cmp::Ordering,
    collections::{BinaryHeap, HashMap},
    path::Path,
};
mod front_review;
mod marching;
pub use front_review::{FrontReview, LateZone, Meeting, LATE_PHASE};
pub const METHOD: &str = "surface_fast_marching_cross_wlf_v2";
pub const LABELS: [&str; 4] = ["G0 三点冷流道", "G1 四点热流道", "G2 双阀顺序", "G3 五点热流道"];
pub use solid_domain::mold_inputs::Gate;

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct Layout {
    pub selected: usize,
    pub gates: [Vec<Gate>; 4],
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct Metrics {
    pub candidate: usize,
    pub material_id: String,
    pub family_note: String,
    pub cavities: u8,
    pub arrival_max_s: f64,
    pub pressure_mpa: f64,
    pub clamp_t: f64,
    pub lowest_front_c: f64,
    pub melt_c: f64,
    pub runner_cm3: f64,
    pub travel_mm: f64,
    pub gate_shear_s: f64,
    pub weld_length_mm: f64,
    pub cooling_s: f64,
    pub cycle_s: f64,
    pub runner_tool_cny: f64,
    pub piece_cny: f64,
    pub press_cny_hr: f64,
    pub material_cny: f64,
    pub thermal: Option<CyclePrices>,
    pub warning: String,
}

#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq)]
pub struct Cycle {
    pub cooling_s: f64,
    pub cycle_s: f64,
    pub piece_cny: f64,
}

#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq)]
pub struct CyclePrices {
    pub tool: ToolMetal,
    pub straight: Cycle,
    pub conformal: Cycle,
}

impl CyclePrices {
    pub fn select(self, conformal: bool) -> Cycle {
        if conformal {
            self.conformal
        } else {
            self.straight
        }
    }
}

impl Metrics {
    fn apply_cycle(&mut self, prices: CyclePrices, conformal: bool) {
        let active = prices.select(conformal);
        self.thermal = Some(prices);
        self.cooling_s = active.cooling_s;
        self.cycle_s = active.cycle_s;
        self.piece_cny = active.piece_cny;
    }

    pub fn quote(&self) -> [f64; 2] {
        [(self.piece_cny * 1e6).round() / 1e6, self.runner_tool_cny]
    }
    pub fn estimated_cost(&self, batch: u32, base_tool_cny: f64, combined: bool, capacity: u32) -> f64 {
        let tooling = solid_domain::mold_inputs::combined_tool(base_tool_cny, self.runner_tool_cny, combined)
            * solid_domain::mold_inputs::sets(capacity, batch as f64);
        solid_geometry::machining::quote(true, self.piece_cny, tooling, batch.max(1) as f64).0
    }
}

/// Deliberately excludes the display mesh and transient scalar fields.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Plan {
    pub mesh_sha256: String,
    pub layout: Layout,
    pub material_id: String,
    pub cavities: u8,
    /// [cycle/material price, runner tooling]. Rounded CNY for stable saved
    /// revisions. Release always solves again and checks this quote.
    pub quote: [f64; 2],
    #[serde(default)]
    pub thermal: Option<CyclePrices>,
}

impl Plan {
    pub fn feed(&self) -> Option<Feed> {
        let selected = self.layout.selected;
        Some(Feed {
            mesh_sha256: self.mesh_sha256.clone(),
            candidate: selected,
            gates: self.layout.gates.get(selected)?.clone(),
        })
    }
    pub fn rate(&self, tool: ToolMetal, conformal: bool) -> Option<[f64; 2]> {
        let prices = self.thermal.filter(|t| t.tool == tool)?;
        let piece = prices.select(conformal).piece_cny;
        (piece > 0. && self.quote[1] >= 0.).then_some([piece, self.quote[1]])
    }
}

#[derive(Debug, Serialize, Deserialize, PartialEq)]
pub struct Solution {
    pub metrics: Metrics,
    /// Per refined vertex [arrival seconds, flow-front temperature C,
    /// end-of-filling cavity pressure MPa].
    pub scalars: Vec<[f32; 3]>,
    pub source_gate: Vec<u8>,
    pub fronts: FrontReview,
}

#[derive(Debug)]
pub struct Surface {
    pub mesh_sha256: String,
    pub original: Vec<Triangle>,
    pub nodes: Vec<Point>,
    pub triangles: Vec<[u32; 3]>,
    pub thickness_mm: f64,
    pub volume_mm3: f64,
    pub projected_mm2: f64,
    pub area_mm2: f64,
    pub lo: Point,
    pub hi: Point,
    pub(super) adjacent: Vec<Vec<(u32, f32)>>,
    stencils: Vec<Vec<[u32; 2]>>,
    areas: Vec<f32>,
    subfaces: usize,
}
fn minus(p: Point, q: Point) -> Point {
    [p[0] - q[0], p[1] - q[1], p[2] - q[2]]
}
fn dot(p: Point, q: Point) -> f32 {
    p[0] * q[0] + p[1] * q[1] + p[2] * q[2]
}
fn distance(p: Point, q: Point) -> f32 {
    let d = minus(p, q);
    dot(d, d).sqrt()
}
fn area_vector([a, b, c]: Triangle) -> Point {
    let p = minus(b, a);
    let q = minus(c, a);
    [
        p[1] * q[2] - q[1] * p[2],
        p[2] * q[0] - q[2] * p[0],
        p[0] * q[1] - q[0] * p[1],
    ]
    .map(|x| x * 0.5)
}
#[derive(Clone, Copy, Debug, PartialEq)]
struct Arrival {
    at: f32,
    index: usize,
}
impl Eq for Arrival {}
impl PartialOrd for Arrival {
    fn partial_cmp(&self, b: &Self) -> Option<Ordering> {
        Some(self.cmp(b))
    }
}
impl Ord for Arrival {
    fn cmp(&self, b: &Self) -> Ordering {
        b.at.total_cmp(&self.at).then(self.index.cmp(&b.index))
    }
}
fn intern(index: &mut HashMap<[u32; 3], u32>, nodes: &mut Vec<Point>, p: Point) -> u32 {
    *index
        .entry(p.map(|v| if v == 0. { 0 } else { v.to_bits() }))
        .or_insert_with(|| {
            let id = nodes.len();
            nodes.push(p);
            id as u32
        })
}
impl Surface {
    pub fn from_path(path: &Path) -> Result<Self, String> {
        let m = solid_ingest::indexed_mesh::read_mm(path)?;
        Self::new(m.into_iter().map(|t| t.map(|v| v.map(|x| x as f32))).collect())
    }
    pub fn new(original: Vec<Triangle>) -> Result<Self, String> {
        if original.len() > 800_000 {
            return Err("充模网格超过 80 万面，请简化后重试".into());
        }
        let (lo, hi) = solid_geometry::bounds(&original)?;
        let volume_mm3 = dfm::volume_mm3(&original)?;
        let mut area_mm2 = 0.;
        let mut projected_mm2 = 0.;
        let mut nodes = vec![];
        let mut index = HashMap::new();
        let mut triangles = vec![];
        for t in &original {
            let normal = area_vector(*t);
            area_mm2 += dot(normal, normal).sqrt() as f64;
            projected_mm2 += 0.5 * normal[2].abs() as f64;
            triangles.push(t.map(|p| intern(&mut index, &mut nodes, p)));
        }
        let thickness_mm = 2. * volume_mm3 / area_mm2;
        if !(thickness_mm > 0.001 && thickness_mm.is_finite() && projected_mm2 > 0.) {
            return Err("无法测量充模厚度或投影面积".into());
        }
        // Even a box from a twelve-facet STL needs interior samples. Uniform
        // shared-edge bisection keeps the adjacency and parent faces exact.
        let mut subfaces = 1;
        while triangles.len() * 4 <= 14000 && subfaces < 1024 {
            let mut next = Vec::with_capacity(triangles.len() * 4);
            for [a, b, c] in triangles {
                let [x, y, z] = [(a, b), (b, c), (c, a)].map(|(i, j)| {
                    let p = nodes[i as usize];
                    let q = nodes[j as usize];
                    let v = std::array::from_fn(|k| (p[k] + q[k]) * 0.5);
                    intern(&mut index, &mut nodes, v)
                });
                next.extend([[a, x, z], [b, y, x], [c, z, y], [x, y, z]]);
            }
            triangles = next;
            subfaces *= 4;
        }
        let mut adjacent = vec![Vec::<(u32, f32)>::new(); nodes.len()];
        let mut stencils = vec![vec![]; nodes.len()];
        let mut areas = Vec::with_capacity(triangles.len());
        for tri in &triangles {
            for j in 0..3 {
                let i = tri[j] as usize;
                let k = tri[(j + 1) % 3];
                let d = distance(nodes[i], nodes[k as usize]);
                if d < 1e-8 {
                    return Err("充模网格包含退化边".into());
                }
                // Each oriented edge has a reverse on a closed manifold.
                adjacent[i].push((k, d));
                stencils[i].push([k, tri[(j + 2) % 3]]);
            }
            let normal = area_vector(tri.map(|i| nodes[i as usize]));
            areas.push(dot(normal, normal).sqrt());
        }
        Ok(Self {
            mesh_sha256: dfm::digest(&original),
            original,
            nodes,
            triangles,
            thickness_mm,
            volume_mm3,
            projected_mm2,
            area_mm2,
            lo,
            hi,
            adjacent,
            stencils,
            areas,
            subfaces,
        })
    }
    // Intersect a downward ray with the real triangles. Fall back to a
    // surface centroid for concavities where the projected ray misses.
    fn top(&self, u: f32, v: f32, placed: &[Gate], d: f32) -> Result<Gate, String> {
        let x = self.lo[0] + u * (self.hi[0] - self.lo[0]);
        let y = self.lo[1] + v * (self.hi[1] - self.lo[1]);
        let target = [x, y, self.hi[2]];
        let mut best = f32::INFINITY;
        let mut hit = None;
        let mut consider = |face: usize, point_mm: Point, score: f32| {
            if score < best
                && placed
                    .iter()
                    .all(|g| distance(g.point_mm, point_mm) >= (g.diameter_mm + d) * 0.5)
            {
                best = score;
                hit = Some(Gate {
                    face,
                    point_mm,
                    diameter_mm: d,
                    delay_s: 0.,
                });
            }
        };
        for (face, t) in self.original.iter().enumerate() {
            let n = area_vector(*t);
            if n[2] > 1e-8 {
                let z = t[0][2] - (n[0] * (x - t[0][0]) + n[1] * (y - t[0][1])) / n[2];
                let p = [x, y, z];
                if contains(t, p) {
                    consider(face, p, self.hi[2] - z);
                }
            }
            let p = std::array::from_fn(|i| (t[0][i] + t[1][i] + t[2][i]) / 3.);
            consider(face, p, distance(p, target) + (self.hi[2] - self.lo[2]));
        }
        hit.ok_or_else(|| "目标面无法容纳该组独立浇口".into())
    }
    pub fn layout(&self) -> Result<Layout, String> {
        let pattern: [&[(f32, f32)]; 4] = [
            &[(0.50, 0.50), (0.25, 0.5), (0.75, 0.5)],
            &[(0.26, 0.26), (0.74, 0.74), (0.26, 0.74), (0.74, 0.26)],
            &[(0.25, 0.50), (0.75, 0.5)],
            &[(0.5, 0.50), (0.2, 0.2), (0.8, 0.2), (0.2, 0.8), (0.8, 0.8)],
        ];
        let mut gates: [Vec<Gate>; 4] = Default::default();
        let dia = (self.thickness_mm * 0.8).clamp(0.65, 4.) as f32;
        for (i, points) in pattern.iter().enumerate() {
            for &(u, v) in *points {
                let mut g = self.top(u, v, &gates[i], dia)?;
                if i == 2 && !gates[i].is_empty() {
                    g.delay_s = 0.14;
                }
                gates[i].push(g);
            }
        }
        Ok(Layout { selected: 1, gates })
    }
    pub fn validate(&self, i: usize, gates: &[Gate]) -> Result<(), String> {
        if i >= 4 || gates.len() != [3, 4, 2, 5][i] {
            return Err("浇口方案与数量不一致".into());
        }
        for (j, g) in gates.iter().enumerate() {
            if !(0.4..=8.).contains(&g.diameter_mm)
                || !(0.0..=3.).contains(&g.delay_s)
                || !g.point_mm.iter().all(|x| x.is_finite())
                || !self.original.get(g.face).is_some_and(|t| contains(t, g.point_mm))
            {
                return Err(format!("浇口 {} 不在当前实体面上，或输入超出范围", j + 1));
            }
            if gates[..j]
                .iter()
                .any(|p| distance(g.point_mm, p.point_mm) < 0.5 * (p.diameter_mm + g.diameter_mm))
            {
                return Err("浇口重叠，请重新定位".into());
            }
        }
        if !gates.iter().any(|g| g.delay_s == 0.) {
            return Err("至少一个浇口应在零时刻开启".into());
        }
        Ok(())
    }
    pub fn solve(
        &self,
        grade: &str,
        cavities: u8,
        candidate: usize,
        gates: &[Gate],
    ) -> Result<Solution, String> {
        self.solve_with_temperatures(grade, cavities, candidate, gates, None)
    }

    // Only a detached comparison can use process temperatures from a
    // separately supplied report. Active plans use their saved grade.
    pub(crate) fn solve_with_temperatures(
        &self,
        grade: &str,
        cavities: u8,
        candidate: usize,
        gates: &[Gate],
        temperatures: Option<[f64; 3]>,
    ) -> Result<Solution, String> {
        self.validate(candidate, gates)?;
        if !(1..=16).contains(&cavities) {
            return Err("模穴数超出范围".into());
        }
        let mut m = resolve_mold_grade(Some(grade))?;
        if let Some([melt, mold, eject]) = temperatures {
            if grade != "pc_abs"
                || !(220.0..=250.0).contains(&melt)
                || !(50.0..=100.0).contains(&mold)
                || !(mold < eject && eject < melt)
            {
                return Err("工厂报告工况不适用于 PC-345K 表面模型".into());
            }
            m.melt_temp_c = melt;
            m.mold_temp_c = mold;
            m.eject_temp_c = eject;
        }
        let n = gates.len() as f64;
        let hot = candidate != 0;
        let h = self.thickness_mm;
        let m3kg = tait_specific_vol_50(&m, m.melt_temp_c, 35e6);
        let diffusivity = m.k_w_mk * m3kg * 1e6 / m.cp_j_kgk;
        let tau = h * h / (std::f64::consts::PI.powi(2) * diffusivity);
        if !(tau.is_finite() && tau > 0.) {
            return Err("无效热扩散参数".into());
        }
        // Solve the slit velocity under a common nominal 80 MPa/m pressure
        // gradient with shear-dependent viscosity, capped by a 180 mm/s
        // comparison speed. Channel height is the measured equivalent wall.
        let mut speed = 100.;
        for _ in 0..12 {
            let viscosity = cross_wlf_eta_50(&m, m.melt_temp_c, 6. * speed / h);
            speed = (80e6 * (h * 0.001).powi(2) * 1000. / (12. * viscosity)).min(180.);
        }
        if !speed.is_finite() || speed <= 1e-6 {
            return Err("无法求解该材料的流速".into());
        }
        let marching::Times {
            first: time,
            owner,
            per_gate,
        } = self.propagate(gates, speed as f32)?;
        let total = time.iter().copied().fold(0., f32::max) as f64;
        if total <= 0. {
            return Err("无可测量流长".into());
        }
        let mut gate_volumes = vec![0.; gates.len()];
        for (i, t) in self.triangles.iter().enumerate() {
            for &u in t {
                gate_volumes[owner[u as usize] as usize] +=
                    self.volume_mm3 * self.areas[i] as f64 / (3. * self.area_mm2);
            }
        }
        let fronts = self.front_review(&time, &owner, &per_gate, speed as f32, total as f32);
        let mut gate_dp: f64 = 0.;
        let mut gate_shear: f64 = 0.;
        let mut runner = 0.;
        let center = std::array::from_fn(|k| {
            if k == 2 {
                self.hi[2]
            } else {
                (self.lo[k] + self.hi[k]) / 2.
            }
        });
        let mut warning = String::new();
        for (j, g) in gates.iter().enumerate() {
            if gate_volumes[j] <= 0. {
                warning = format!("浇口 {} 未供料", j + 1);
                continue;
            }
            let q = gate_volumes[j] / (total - g.delay_s as f64).max(1e-8);
            let d = g.diameter_mm as f64;
            let shear = 32. * q / (std::f64::consts::PI * d.powi(3));
            let eta = cross_wlf_eta_50(&m, m.melt_temp_c, shear);
            let length = distance(center, g.point_mm) as f64 + 2. * d;
            let runner_d = d * 1.8;
            let dp = 128. * eta * q / std::f64::consts::PI * (d / d.powi(4) + length / runner_d.powi(4));
            gate_dp = gate_dp.max(dp / 1e6);
            gate_shear = gate_shear.max(shear);
            runner += length * std::f64::consts::PI * (runner_d / 2.).powi(2) * 0.001;
        }
        let temp = |t: f64| m.mold_temp_c + (m.melt_temp_c - m.mold_temp_c) * (-t / tau).exp();
        let mut travel: f64 = 0.;
        let mut cavity_dp: f64 = 0.;
        let mut lowest = m.melt_temp_c;
        let mut scalars = Vec::with_capacity(self.nodes.len());
        let shear = 6. * speed / h;
        for (&t, &v) in time.iter().zip(&owner) {
            let dt = (t as f64 - gates[v as usize].delay_s as f64).max(0.);
            let mm = dt * speed;
            let c = temp(dt);
            let eta = cross_wlf_eta_50(&m, (m.melt_temp_c + c) * 0.5, shear);
            let dp = 12. * eta * speed * mm / h.powi(2) / 1e6;
            travel = travel.max(mm);
            lowest = lowest.min(c);
            cavity_dp = cavity_dp.max(dp);
            scalars.push([t, c as f32, dp as f32]);
        }
        let mut pressure_area = 0.;
        for p in &mut scalars {
            p[2] = (cavity_dp - p[2] as f64).max(0.) as f32;
        }
        for tri in &self.triangles {
            let proj = area_vector(tri.map(|i| self.nodes[i as usize]))[2].abs() as f64 * 0.5;
            let mean = tri.iter().map(|i| scalars[*i as usize][2] as f64).sum::<f64>() / 3.;
            pressure_area += mean * proj;
        }
        let clamp_t = pressure_area * cavities as f64 / 9806.65;
        let pressure_mpa = cavity_dp + gate_dp;
        let cooling_s =
            tau * ((m.melt_temp_c - m.mold_temp_c) / (m.eject_temp_c - m.mold_temp_c).max(1.)).ln();
        let cycle_s = total + cooling_s + 4.;
        let hourly = 95. + self.projected_mm2 / 100. * 0.12 * cavities as f64 + 0.32 * clamp_t;
        let resin_cm3 = self.volume_mm3 / 1000. + if hot { 0. } else { runner };
        let material_cny = resin_cm3 * m.density_g_cm3 * m.cost_cny_per_kg / 1000.;
        let piece_cny = material_cny + hourly * cycle_s / (3600. * cavities as f64);
        let runner_tool_cny = if hot {
            (n * 1200. + if candidate == 2 { 2100. } else { 0. }) * cavities as f64
        } else {
            0.
        };
        if lowest < m.eject_temp_c {
            warning = "预计流动前沿已低于顶出温度，需复核短射".into();
        }
        if ![pressure_mpa, clamp_t, total, lowest, piece_cny, cycle_s]
            .iter()
            .all(|x| x.is_finite())
        {
            return Err("充模结果无效".into());
        }
        Ok(Solution {
            metrics: Metrics {
                candidate,
                material_id: m.material_id,
                family_note: m.summary_zh,
                cavities,
                arrival_max_s: total,
                pressure_mpa,
                clamp_t,
                lowest_front_c: lowest,
                melt_c: m.melt_temp_c,
                runner_cm3: runner,
                travel_mm: travel,
                gate_shear_s: gate_shear,
                weld_length_mm: fronts.length_mm(),
                cooling_s,
                cycle_s,
                runner_tool_cny,
                piece_cny,
                press_cny_hr: hourly,
                material_cny,
                thermal: None,
                warning,
            },
            scalars,
            source_gate: owner,
            fronts,
        })
    }
    /// Settle both cooling options only for completed layouts. Reuse
    /// the surface solution and project it on the occupied polymer grid.
    pub fn study(
        &self,
        grade: &str,
        cavities: u8,
        candidate: usize,
        gates: &[Gate],
        tool: ToolMetal,
        conformal: bool,
    ) -> Result<Solution, String> {
        let mut result = self.solve(grade, cavities, candidate, gates)?;
        let mesh = TriMeshMm::from_tris(
            self.original
                .iter()
                .map(|t| t.map(|p| p.map(f64::from)))
                .collect(),
        )?;
        let feed = Feed {
            mesh_sha256: self.mesh_sha256.clone(),
            candidate,
            gates: gates.to_vec(),
        };
        let req = PackingCoolingRequest {
            mesh_path: Path::new(""),
            part_id: "comparison",
            material_id: Some(grade),
            mold_inputs: MoldInputs {
                tool,
                cavities,
                feed: Some(feed),
            },
            batch_qty: 1,
            packing_pressure_mpa: None,
            coolant_flow_lpm: None,
            coolant_inlet_c: None,
            write_openfoam_case: false,
            run_openfoam: false,
            out_dir: None,
        };
        let (v, _) = solve_bound(&mesh, "", &req, 0, Some((self, &result)))?;
        if !v.complete() {
            return Err("浇口冷却估算不完整".into());
        }
        let m = &mut result.metrics;
        let price = |c: &solid_domain::CoolingStrategySummary| {
            let piece = m.material_cny + m.press_cny_hr * c.total_cycle_s / (3600. * cavities as f64);
            Cycle {
                cooling_s: c.cooling_time_s,
                cycle_s: c.total_cycle_s,
                piece_cny: (piece * 1e6).round() / 1e6,
            }
        };
        let prices = CyclePrices {
            tool,
            straight: price(&v.straight),
            conformal: price(&v.conformal),
        };
        m.apply_cycle(prices, conformal);
        Ok(result)
    }
    pub fn compare_studies(
        &self,
        grade: &str,
        cavities: u8,
        layout: &Layout,
        tool: ToolMetal,
        conformal: bool,
    ) -> Result<Vec<Solution>, String> {
        if layout.selected >= 4 {
            return Err("无效浇口方案".into());
        }
        layout
            .gates
            .iter()
            .enumerate()
            .map(|(i, g)| self.study(grade, cavities, i, g, tool, conformal))
            .collect()
    }

    /// Recompute the field archive on the member accepted by Studio. A
    /// same-length list of temperatures from a prior layout is insufficient.
    /// Work one layout at a time so verification need not retain four more
    /// copies of a large surface.
    pub fn verify_study(
        &self,
        job: &serde_json::Value,
        plan: &Plan,
        tool: ToolMetal,
        conformal: bool,
    ) -> Result<(), String> {
        let parse = |e: serde_json::Error| format!("充模数据格式不符 · {e}");
        if job["method"] != METHOD
            || plan.mesh_sha256 != self.mesh_sha256
            || job["mesh_sha256"] != self.mesh_sha256
            || plan.layout.selected >= 4
            || job["verified_volume_solve"] != false
            || job["cycle_model"] != "rust_fvm_3d_tool_paths"
            || job["thickness_mm"].as_f64() != Some(self.thickness_mm)
            || job["fields"] != serde_json::json!(["arrival_s", "front_temperature_c", "cavity_pressure_mpa"])
            || Layout::deserialize(&job["layout"]).map_err(parse)? != plan.layout
            || Vec::<Point>::deserialize(&job["vertices_mm"]).map_err(parse)? != self.nodes
            || Vec::<[u32; 3]>::deserialize(&job["triangles"]).map_err(parse)? != self.triangles
        {
            return Err("充模网格、解算方法或浇口与已审阅版本不符".into());
        }
        let rows = job["solutions"]
            .as_array()
            .filter(|rows| rows.len() == 4)
            .ok_or("缺少四组浇口结果")?;
        for (i, gates) in plan.layout.gates.iter().enumerate() {
            let issued = Solution::deserialize(&rows[i]).map_err(parse)?;
            let solved = self.study(&plan.material_id, plan.cavities, i, gates, tool, conformal)?;
            if issued != solved
                || (i == plan.layout.selected
                    && (solved.metrics.thermal != plan.thermal
                        || Some(solved.metrics.quote()) != plan.rate(tool, conformal)))
            {
                return Err(format!(
                    "G{i} · 充模场、汇合线、排气复核区或周期报价与复算结果不同"
                ));
            }
        }
        Ok(())
    }

    pub fn compare(&self, grade: &str, cavities: u8, layout: &Layout) -> Result<Vec<Solution>, String> {
        if layout.selected >= 4 {
            return Err("无效浇口方案".into());
        }
        layout
            .gates
            .iter()
            .enumerate()
            .map(|(i, g)| self.solve(grade, cavities, i, g))
            .collect()
    }
    /// Exact covered fraction for piecewise-linear arrival time on each
    /// triangle. This reports surface coverage, not elapsed-time percentage.
    pub fn coverage(&self, sol: &Solution, phase: f32) -> f32 {
        if phase <= 0. {
            return 0.;
        }
        if phase >= 1. {
            return 1.;
        }
        let t = phase * sol.metrics.arrival_max_s as f32;
        let mut area = 0.;
        for (i, tri) in self.triangles.iter().enumerate() {
            let times = tri.map(|j| sol.scalars[j as usize][0]);
            area += front_review::covered(times, t) * self.areas[i] as f64;
        }
        (area / self.area_mm2).clamp(0., 1.) as f32
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn plate(x: f64) -> Surface {
        let mut tris = vec![];
        crate::bvh_undercut::append_box_tris(&mut tris, [x, -15., 3.5], [x + 88., 37., 6.5]);
        Surface::new(tris.into_iter().map(|t| t.map(|p| p.map(|x| x as f32))).collect()).unwrap()
    }
    #[test]
    fn front_diagnostics_are_connected_to_the_solution_and_original_faces() {
        let mesh = plate(10.);
        let layout = mesh.layout().unwrap();
        for s in mesh.compare("pc_abs", 1, &layout).unwrap() {
            let fronts = &s.fronts;
            let total = s.metrics.arrival_max_s;
            let mut area = 0.;
            assert!(!fronts.vent_review.is_empty());
            for zone in &fronts.vent_review {
                assert!(zone.area_mm2 > 0. && zone.arrival_s > fronts.late_start_s);
                assert_eq!(s.scalars[zone.last_vertex][0], zone.arrival_s);
                assert_eq!(mesh.nodes[zone.last_vertex], zone.point_mm);
                assert!(contains(&mesh.original[zone.face], zone.point_mm));
                area += zone.area_mm2;
            }
            assert_eq!(
                fronts.vent_review.iter().map(|z| z.arrival_s).fold(0., f32::max) as f64,
                total
            );
            let uncovered = 1. - mesh.coverage(&s, LATE_PHASE) as f64;
            assert!((area / mesh.area_mm2 - uncovered).abs() < 1e-5);
            assert!(s.metrics.weld_length_mm > 0.);
            assert_eq!(fronts.length_mm(), s.metrics.weld_length_mm);
            for segment in &fronts.meetings {
                let tri = mesh.triangles[segment.triangle];
                let gates = tri.map(|v| s.source_gate[v as usize]);
                assert_ne!(segment.gates[0], segment.gates[1]);
                for g in segment.gates {
                    assert!(gates.contains(&g));
                }
                for p in segment.endpoints_mm {
                    assert!(contains(&tri.map(|v| mesh.nodes[v as usize]), p));
                }
            }
        }
    }

    #[test]
    fn three_gate_junction_and_shifted_meeting_are_located_on_the_propagation_graph() {
        let mesh = plate(10.);
        let mut arrival = vec![1.; mesh.nodes.len()];
        let mut owner = vec![0; mesh.nodes.len()];
        let [a, b, c] = mesh.triangles[0].map(|i| i as usize);
        owner[b] = 1;
        owner[c] = 2;
        arrival[a] = 0.;
        let speed = distance(mesh.nodes[a], mesh.nodes[b]) * 0.5;
        // At edge (a,b) the first gate leads by 1.5 s at a,
        // the second by 0.5 s at b. They meet at 75% of the edge.
        let mut clocks = vec![vec![1.; mesh.nodes.len()]; 3];
        clocks[0][a] = 0.;
        clocks[1][a] = 1.5;
        clocks[0][b] = 1.5;
        clocks[0][c] = 2.;
        clocks[1][c] = 2.;
        clocks[2][a] = 2.;
        clocks[2][b] = 2.;
        let result = mesh.front_review(&arrival, &owner, &clocks, speed, 1.);
        let lines = &result.meetings[..3];
        assert_eq!(lines[0].gates, [0, 1]);
        assert_eq!(lines[1].gates, [1, 2]);
        assert_eq!(lines[2].gates, [0, 2]);
        assert!(lines
            .iter()
            .all(|s| s.triangle == 0 && s.endpoints_mm[1] == lines[0].endpoints_mm[1]));
        let f = distance(lines[0].endpoints_mm[0], mesh.nodes[a]) / distance(mesh.nodes[a], mesh.nodes[b]);
        assert!((f - 0.75).abs() < 1e-5);
        assert_eq!(result.vent_review.len(), 1);
        owner.fill(0);
        assert!(mesh
            .front_review(&arrival, &owner, &clocks, speed, 1.)
            .meetings
            .is_empty());
    }

    #[test]
    fn flow_is_solved_on_the_selected_member_and_has_physical_fields() {
        let mesh = plate(10.);
        let mut layout = mesh.layout().unwrap();
        let solutions = mesh.compare("pc_abs", 1, &layout).unwrap();
        assert_eq!(solutions.len(), 4);
        assert!(mesh.nodes.len() > 1000);
        for (i, sol) in solutions.iter().enumerate() {
            let m = &sol.metrics;
            assert!(m.clamp_t > 0. && m.pressure_mpa > 0. && m.lowest_front_c < m.melt_c && m.piece_cny > 0.);
            assert_eq!(m.candidate, i);
            assert_eq!(sol.scalars.len(), mesh.nodes.len());
            assert!(sol.scalars.iter().flatten().all(|v| v.is_finite()));
            assert_eq!(mesh.coverage(sol, 0.), 0.);
            assert_eq!(mesh.coverage(sol, 1.), 1.);
            let mut previous = 0.;
            for k in 1..=10 {
                let c = mesh.coverage(sol, k as f32 / 10.);
                assert!(c >= previous);
                previous = c;
            }
        }
        let s = &solutions[1];
        assert!((mesh.coverage(s, 0.72) - 0.72).abs() > 0.005);
        let mut g = mesh.top(0.46, 0.83, &layout.gates[1][1..], 2.).unwrap();
        g.diameter_mm = layout.gates[1][0].diameter_mm;
        layout.gates[1][0] = g;
        let start = std::time::Instant::now();
        let moved = mesh.solve("pc_abs", 1, 1, &layout.gates[1]).unwrap();
        println!("Updated {} vertices in {:?}", mesh.nodes.len(), start.elapsed());
        assert_ne!(s.scalars, moved.scalars);
        assert_ne!(s.metrics.clamp_t, moved.metrics.clamp_t);
        assert_ne!(s.metrics.piece_cny, moved.metrics.piece_cny);
        let pom = mesh.solve("pom_500p", 1, 1, &layout.gates[1]).unwrap();
        assert_ne!(moved.metrics.pressure_mpa, pom.metrics.pressure_mpa);
        assert_ne!(moved.metrics.melt_c, pom.metrics.melt_c);
        assert_ne!(moved.metrics.piece_cny, pom.metrics.piece_cny);
        let two = mesh.solve("pom_500p", 2, 1, &layout.gates[1]).unwrap();
        assert_eq!(two.metrics.clamp_t, pom.metrics.clamp_t * 2.);
        assert!(mesh.solve("unknown", 1, 1, &layout.gates[1]).is_err());
        layout.gates[1][0].point_mm[2] -= 2.;
        assert!(mesh.compare("pc_abs", 1, &layout).is_err());
    }
    #[test]
    fn translating_the_mesh_preserves_flow_and_moving_gate_requires_matching_face() {
        let a = plate(0.);
        let b = plate(-128.);
        let la = a.layout().unwrap();
        let lb = b.layout().unwrap();
        let x = a.solve("abs", 1, 0, &la.gates[0]).unwrap();
        let y = b.solve("abs", 1, 0, &lb.gates[0]).unwrap();
        assert!((x.metrics.pressure_mpa - y.metrics.pressure_mpa).abs() < 1e-5);
        assert_ne!(a.mesh_sha256, b.mesh_sha256);
        assert!(b.solve("abs", 1, 0, &la.gates[0]).is_err());
    }
}
