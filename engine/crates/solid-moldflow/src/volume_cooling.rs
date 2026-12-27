//! Cell-centred finite-volume conduction on the actual occupied polymer.
//! Each exposed face exchanges heat with one lumped tool path to the
//! nearest coolant segment. Water flows through the two loops in series.
//! No melt convection, flow-induced crystallization or lateral tool
//! diffusion is simulated. This is a single-cycle engineering estimate.
use crate::materials_db::tait_specific_vol_50;
use crate::{bvh_undercut::TriMeshMm, hex_grid};
use solid_domain::{CoolingBalance, CoolingChannelLoop, MaterialEntry50, SinkMarkSpot};

type Point = [f64; 3];
use crate::charging::{Charge, PointLoad, Projection};
use solid_domain::mold_inputs::ThermalStart;
const CONTACT_H: f64 = 2000.; // W / (m^2 K), nominal polymer/tool interface

fn index([nx, ny, _]: [usize; 3], [i, j, k]: [usize; 3]) -> usize {
    (k * ny + j) * nx + i
}

struct Cell {
    index: usize,
    fraction: f64,
    parent: usize,
    center: Point,
    capacity: f64,
    conductance: f64,
}

struct Interface {
    cell: usize,
    center: Point,
    area: f64,
    half_wall: f64,
}

pub(super) struct Grid {
    dims: [usize; 3],
    pitch: Point,
    parent_dims: [usize; 3],
    cells: Vec<Cell>,
    links: Vec<(usize, usize, f64)>,
    exterior: Vec<Interface>,
    volume_mm3: f64,
    mesh_volume_mm3: f64,
}

pub(super) struct Solution {
    pub balance: CoolingBalance,
    pub time_s: f64,
    pub peak_c: f64,
    pub wall_peak_c: f64,
    pub wall_delta_c: f64,
    // Capacity-weighted ejection temperatures on the nested mechanical mesh.
    pub temperatures: Vec<Option<f64>>,
    at_freeze: Vec<f64>,
}

struct Contact {
    part: usize,
    tool_c: f64,
    capacity: f64,
    g_part: f64,
    g_water: f64,
    surface_ratio: f64,
    segment: usize,
    position: f64,
}

struct Segment {
    a: Point,
    direction: Point,
    length2: f64,
    radius_mm: f64,
    area: f64,
    incident_area: f64,
}

fn dot(a: Point, b: Point) -> f64 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

fn path_segments(channels: &[CoolingChannelLoop]) -> Vec<Segment> {
    let mut segments = Vec::new();
    for ch in channels {
        for w in ch.points.windows(2) {
            let a = w[0].pos_mm.map(f64::from);
            let direction = std::array::from_fn(|k| w[1].pos_mm[k] as f64 - a[k]);
            let length2 = dot(direction, direction);
            let radius_mm = ch.diameter_mm as f64 * 0.5;
            let area = std::f64::consts::TAU * radius_mm * length2.sqrt() * 1e-6;
            segments.push(Segment {
                a,
                direction,
                length2,
                radius_mm,
                area,
                incident_area: 0.,
            });
        }
    }
    segments
}

impl Grid {
    pub(super) fn new(m: &TriMeshMm, mat: &MaterialEntry50) -> Result<Self, String> {
        let parent_dims = hex_grid::warpage_dimensions(m.span_mm());
        // At least six cells through the short dimension. Align boundaries
        // exactly with HEX8 elements so volume averaging preserves energy.
        let refine = parent_dims.map(|d| 6usize.div_ceil(d).max(2));
        let dims = std::array::from_fn(|i| parent_dims[i] * refine[i]);
        Self::with_dims(m, mat, dims, refine)
    }
    // Use the same material and void samples for pressure, temperature
    // and stiffness. Sampling the mechanical grid a second time can put
    // a loaded element in a void or discard a thin occupied section.
    pub(super) fn mechanical_fill(&self) -> Vec<f64> {
        let n = self.parent_dims.iter().product::<usize>();
        let subcells = self.dims.iter().product::<usize>() / n;
        let mut fill = vec![0.; n];
        for cell in &self.cells {
            fill[cell.parent] += cell.fraction / subcells as f64;
        }
        fill
    }
    fn with_dims(
        m: &TriMeshMm,
        mat: &MaterialEntry50,
        dims: [usize; 3],
        refine: [usize; 3],
    ) -> Result<Self, String> {
        let parent_dims = std::array::from_fn(|i| dims[i] / refine[i]);
        let occ = hex_grid::fractions(m, dims)?;
        let span = m.span_mm();
        let h: Point = std::array::from_fn(|k| span[k] / dims[k] as f64);
        let volume = h.iter().product::<f64>();
        let heat_capacity = volume * 1e-9 * mat.density_g_cm3 * 1000. * mat.cp_j_kgk;
        let volume_mm3 = volume * occ.iter().sum::<f64>();
        let mesh_volume_mm3 = m.signed_volume_mm3();
        let mut lookup = vec![usize::MAX; occ.len()];
        let mut cells = Vec::new();
        let at = |i: usize| [i % dims[0], (i / dims[0]) % dims[1], i / (dims[0] * dims[1])];
        for (i, &f) in occ.iter().enumerate() {
            if f <= 0. {
                continue;
            }
            let p = at(i);
            let center = std::array::from_fn(|k| m.bbox_min[k] + (p[k] as f64 + 0.5) * h[k]);
            let parent = index(parent_dims, std::array::from_fn(|k| p[k] / refine[k]));
            lookup[i] = cells.len();
            cells.push(Cell {
                index: i,
                fraction: f,
                center,
                parent,
                capacity: f * heat_capacity,
                conductance: 0.,
            });
        }
        let mut links = Vec::new();
        let mut exterior = Vec::new();
        for (i, &f) in occ.iter().enumerate() {
            if f <= 0. {
                continue;
            }
            let id = lookup[i];
            let p = at(i);
            for k in 0..3 {
                let area = volume / h[k] * 1e-6;
                for upper in [false, true] {
                    let mut q = p;
                    q[k] = if upper { p[k] + 1 } else { p[k].wrapping_sub(1) };
                    let j = (q[k] < dims[k]).then(|| index(dims, q));
                    let common = j.map_or(0., |j| f.min(occ[j]));
                    if upper && common > 0. {
                        let other = lookup[j.unwrap()];
                        let g = mat.k_w_mk * common * area / (h[k] * 1e-3);
                        cells[id].conductance += g;
                        cells[other].conductance += g;
                        links.push((id, other, g));
                    }
                    if f - common > 1e-9 {
                        let mut center = cells[id].center;
                        center[k] += if upper { 0.5 * h[k] } else { -0.5 * h[k] };
                        exterior.push(Interface {
                            center,
                            cell: id,
                            area: (f - common) * area,
                            half_wall: 0.5 * h[k] * 1e-3,
                        });
                    }
                }
            }
        }
        if cells.len() < 4 || exterior.is_empty() {
            return Err("No resolvable polymer volume or cooling faces".into());
        }
        Ok(Self {
            dims,
            pitch: h,
            parent_dims,
            cells,
            links,
            exterior,
            volume_mm3,
            mesh_volume_mm3,
        })
    }

    pub(super) fn charge(
        &self,
        mut start: ThermalStart,
        melt_c: f64,
        pressure: f64,
        drop: f64,
        projection: Option<Projection<'_>>,
    ) -> Result<Charge, String> {
        // For an unlocated gate keep the lengthwise packing assumption,
        // using the mean value inside each HEX8 and no fibre rotation.
        let span: Point = std::array::from_fn(|k| self.pitch[k] * self.dims[k] as f64);
        let mut axis = 0;
        for k in 1..3 {
            if span[k] > span[axis] {
                axis = k;
            }
        }
        let stride = self.parent_dims[..axis].iter().product::<usize>();
        let parent_length = self.parent_dims[axis];
        let mut groups = vec![(0., PointLoad::default()); self.parent_dims.iter().product()];
        let mut cells = Vec::with_capacity(self.cells.len());
        for c in &self.cells {
            let v = if let Some(map) = &projection {
                map.sample(c.center, pressure, drop)
            } else {
                let end = ((c.parent / stride) % parent_length) as f64;
                let mut orientation = [0.; 6];
                orientation[axis] = 1.;
                PointLoad {
                    temperature: melt_c,
                    pressure_mpa: pressure - drop * (end + 0.5) / parent_length as f64,
                    orientation,
                }
            };
            cells.push(v);
            let (w, p) = &mut groups[c.parent];
            *w += c.capacity;
            p.pressure_mpa += v.pressure_mpa * c.capacity;
            p.temperature += v.temperature * c.capacity;
            for k in 0..6 {
                p.orientation[k] += v.orientation[k] * c.capacity
            }
        }
        let parent = groups
            .into_iter()
            .map(|(w, p)| {
                (w > 0.).then(|| PointLoad {
                    temperature: p.temperature / w,
                    pressure_mpa: p.pressure_mpa / w,
                    orientation: p.orientation.map(|v| v / w),
                })
            })
            .collect();
        let bounds = |value: fn(&PointLoad) -> f64| {
            let (mut lo, mut hi, mut total, mut cap) = (f64::INFINITY, f64::NEG_INFINITY, 0., 0.);
            for (c, v) in self.cells.iter().zip(&cells) {
                let x = value(v);
                lo = lo.min(x);
                hi = hi.max(x);
                total += x * c.capacity;
                cap += c.capacity;
            }
            [lo, total / cap, hi]
        };
        start.initial_temperature_c = bounds(|v| v.temperature);
        start.packing_mpa = bounds(|v| v.pressure_mpa);
        if !start.valid() {
            return Err("Invalid projected fill conditions".into());
        }
        Ok(Charge { start, parent, cells })
    }

    /// Screen for an unfeedable hot core. Integrate the remaining PVT
    /// volume loss above the freezing threshold across each occupied line.
    /// Use the shortest connected section at each cell. Sharing the loss
    /// equally between two skins assumes no in-plane relaxation or voids.
    /// This is a potential depression, not a prediction of surface finish.
    pub(super) fn sink_spots(
        &self,
        solution: &Solution,
        mat: &MaterialEntry50,
        freeze_c: f64,
        charge: &Charge,
    ) -> (Vec<SinkMarkSpot>, f64) {
        let n = self.dims.iter().product::<usize>();
        let mut active = vec![None; n];
        let mut remaining = vec![0.; n];
        let mut hot = 0.;
        let cold = tait_specific_vol_50(mat, 25., 101325.);
        for (j, (cell, &temp)) in self.cells.iter().zip(&solution.at_freeze).enumerate() {
            active[cell.index] = Some(j);
            if temp > freeze_c {
                let v = tait_specific_vol_50(mat, temp, charge.cells[j].pressure_mpa * 1e6);
                remaining[cell.index] = (1. - cold / v).max(0.);
                hot += cell.fraction;
            }
        }
        let mut shortest = vec![(f64::INFINITY, 0.); self.cells.len()];
        for (k, stride) in [1, self.dims[0], self.dims[0] * self.dims[1]]
            .into_iter()
            .enumerate()
        {
            let step = self.pitch[k];
            for start in 0..n {
                if (start / stride) % self.dims[k] != 0 {
                    continue;
                }
                let mut line = Vec::new();
                let mut thickness = 0.;
                let mut loss = 0.;
                for pos in 0..=self.dims[k] {
                    let i = start + pos * stride;
                    if pos < self.dims[k] {
                        if let Some(j) = active[i] {
                            let w = step * self.cells[j].fraction;
                            line.push(j);
                            thickness += w;
                            loss += w * remaining[i];
                            continue;
                        }
                    }
                    for j in line.drain(..) {
                        if thickness < shortest[j].0 {
                            shortest[j] = (thickness, loss * 0.5)
                        }
                    }
                    thickness = 0.;
                    loss = 0.;
                }
            }
        }
        let mut rows = self.cells.iter().zip(shortest).collect::<Vec<_>>();
        rows.sort_by(|a, b| b.1 .1.total_cmp(&a.1 .1).then(b.1 .0.total_cmp(&a.1 .0)));
        let mut spots: Vec<SinkMarkSpot> = Vec::new();
        let sep = self.pitch.iter().copied().fold(0., f64::max) * 1.5;
        for (cell, (thickness, loss)) in rows {
            if spots.iter().any(|s| {
                let delta: Point = std::array::from_fn(|k| s.pos_mm[k] as f64 - cell.center[k]);
                dot(delta, delta) < sep * sep
            }) {
                continue;
            }
            spots.push(SinkMarkSpot {
                pos_mm: cell.center.map(|x| x as f32),
                local_wall_mm: thickness,
                sink_depth_mm: loss,
                severity: if loss > 0.08 {
                    "critical"
                } else if loss > 0.05 {
                    "warn"
                } else {
                    "ok"
                }
                .into(),
            });
            if spots.len() == 6 {
                break;
            }
        }
        (
            spots,
            100. * hot / self.cells.iter().map(|c| c.fraction).sum::<f64>(),
        )
    }

    /// Keep the entire bore clear. Surface probes at the control points
    /// alone miss steps, ribs and walls crossed by a connecting chord.
    pub(super) fn clear_path(
        &self,
        mesh: &TriMeshMm,
        points: &mut [Point],
        upper: bool,
        radius: f64,
        offset: f64,
    ) {
        let sign = if upper { 1. } else { -1. };
        for i in 1..points.len() {
            let [a, b] = [points[i - 1], points[i]];
            let within = radius + 2.;
            let lo = [0, 1].map(|k| a[k].min(b[k]) - within);
            let hi = [0, 1].map(|k| a[k].max(b[k]) + within);
            let mut bound = f64::NEG_INFINITY;
            for t in &mesh.tris {
                if (0..2).any(|k| t.iter().all(|p| p[k] < lo[k]) || t.iter().all(|p| p[k] > hi[k])) {
                    continue;
                }
                for p in t {
                    bound = bound.max(sign * p[2] + offset)
                }
            }
            for f in &self.exterior {
                if (0..2).all(|k| (lo[k]..=hi[k]).contains(&f.center[k])) {
                    bound = bound.max(sign * f.center[2] + within);
                }
            }
            for p in &mut points[i - 1..=i] {
                p[2] = sign * (sign * p[2]).max(bound);
            }
        }
    }

    fn conduction_rates(&self, temp: &[f64], rates: &mut [f64]) {
        rates.fill(0.);
        for &(i, j, g) in &self.links {
            let q = g * (temp[i] - temp[j]);
            rates[i] -= q;
            rates[j] += q;
        }
    }

    pub(super) fn solve(
        &self,
        mat: &MaterialEntry50,
        channels: &mut [CoolingChannelLoop],
        inlet: f64,
        h_water: f64,
        capacity_rate: f64,
        freeze_s: f64,
        charge: &Charge,
    ) -> Result<Solution, String> {
        if !(inlet < mat.eject_temp_c
            && mat.eject_temp_c < mat.melt_temp_c
            && capacity_rate > 0.
            && h_water > 0.)
        {
            return Err("Ejection temperature is unreachable with this resin and coolant".into());
        }
        let [tool_k, rho, cp] = charge.start.mold_inputs.tool.thermal();
        let tool_capacity = rho * cp;
        let mut segments = path_segments(channels);
        let mut contacts = Vec::with_capacity(self.exterior.len());
        let mut min_distance = f64::INFINITY;
        let mut max_distance = 0f64;
        let mut conductance: Vec<_> = self.cells.iter().map(|v| v.conductance).collect();
        for face in &self.exterior {
            let mut best = f64::INFINITY;
            let mut location = (0, 0.);
            for (i, s) in segments.iter().enumerate() {
                if s.length2 <= 0. {
                    continue;
                }
                let offset: Point = std::array::from_fn(|k| face.center[k] - s.a[k]);
                let t = (dot(offset, s.direction) / s.length2).clamp(0., 1.);
                let d: Point = std::array::from_fn(|k| offset[k] - t * s.direction[k]);
                let gap = dot(d, d).sqrt() - s.radius_mm;
                if gap < best {
                    best = gap;
                    location = (i, t)
                }
            }
            if !best.is_finite() || best <= 0. {
                return Err("Coolant channel intersects an occupied thermal cell or has no length".into());
            }
            min_distance = min_distance.min(best);
            max_distance = max_distance.max(best);
            let l = best * 1e-3;
            let r_tool = 0.5 * l / tool_k;
            let r_part = face.half_wall / mat.k_w_mk + 1. / CONTACT_H + r_tool;
            let g_part = face.area / r_part;
            let (segment, position) = location;
            segments[segment].incident_area += face.area;
            conductance[face.cell] += g_part;
            contacts.push(Contact {
                part: face.cell,
                tool_c: mat.mold_temp_c,
                capacity: tool_capacity * face.area * l,
                g_part,
                g_water: 0.,
                surface_ratio: r_tool / r_part,
                segment,
                position,
            });
        }
        let mut tau = self
            .cells
            .iter()
            .zip(&conductance)
            .map(|(c, g)| c.capacity / g)
            .fold(f64::INFINITY, f64::min);
        for (face, b) in self.exterior.iter().zip(&mut contacts) {
            // Split the available wetted channel area among all adjacent
            // tool paths. Integrating dT/dA exactly bounds the water rise.
            let seg = &segments[b.segment];
            let ua = face.area
                / (0.5 * b.capacity / (tool_capacity * face.area * tool_k)
                    + seg.incident_area / (h_water * seg.area));
            b.g_water = -capacity_rate * (-ua / capacity_rate).exp_m1();
            tau = tau.min(b.capacity / (b.g_part + b.g_water));
        }
        contacts.sort_by(|a, b| a.segment.cmp(&b.segment).then(a.position.total_cmp(&b.position)));
        // The explicit update is a convex combination at dt <= C/sum G.
        let dt = 0.70 * tau;
        if !dt.is_finite() || dt <= 0. {
            return Err("Invalid cooling time step".into());
        }
        let n = self.cells.len();
        let mut temp: Vec<f64> = charge.cells.iter().map(|v| v.temperature).collect();
        let mut at_freeze = Vec::new();
        let mut rates = vec![0.; n];
        let mut tool_rate = vec![0.; contacts.len()];
        let mut water_gain = vec![0.; segments.len()];
        let mut water_rate = vec![0.; segments.len()];
        let mut seconds = 0.;
        let mut steps = 0;
        let mut wall_peak = mat.mold_temp_c;
        let target = mat.eject_temp_c;
        let mut peak = charge.start.initial_temperature_c[2];
        while peak > target || seconds < freeze_s {
            if steps >= 20000 {
                return Err("Cooling did not reach ejection temperature within the time-step budget".into());
            }
            self.conduction_rates(&temp, &mut rates);
            water_rate.fill(0.);
            let mut coolant = inlet;
            for (b, r) in contacts.iter().zip(&mut tool_rate) {
                let diff = temp[b.part] - b.tool_c;
                let q = diff * b.g_part;
                let transfer = b.g_water * (b.tool_c - coolant);
                wall_peak = wall_peak.max(b.tool_c + b.surface_ratio * diff);
                rates[b.part] -= q;
                *r = (q - transfer) / b.capacity;
                water_rate[b.segment] += transfer;
                coolant += transfer / capacity_rate;
            }
            // End at the last temperature crossing, or the end of packing
            // if it takes longer. Apply that fraction to every energy flux.
            let mut step = (freeze_s - seconds).clamp(0., dt);
            for ((t, r), cell) in temp.iter().zip(&mut rates).zip(&self.cells) {
                *r /= cell.capacity;
                if *t + dt * (*r) > target {
                    step = dt
                } else if *t > target {
                    step = step.max((*t - target) / (-*r))
                }
            }
            if !step.is_finite() || step <= 0. {
                return Err("Invalid thermal time increment".into());
            }
            if at_freeze.is_empty() && seconds + step >= freeze_s {
                at_freeze = temp
                    .iter()
                    .zip(&rates)
                    .map(|(t, r)| t + r * (freeze_s - seconds))
                    .collect();
            }
            peak = f64::NEG_INFINITY;
            for (t, r) in temp.iter_mut().zip(&rates) {
                *t += r * step;
                peak = peak.max(*t);
            }
            for (b, r) in contacts.iter_mut().zip(&tool_rate) {
                b.tool_c += r * step;
            }
            for (q, r) in water_gain.iter_mut().zip(&water_rate) {
                *q += r * step;
            }
            steps += 1;
            seconds += step;
        }

        if at_freeze.len() != n {
            return Err("Missing gate freeze temperatures".into());
        }
        let mut min_wall = f64::INFINITY;
        let mut max_wall = f64::NEG_INFINITY;
        for b in &contacts {
            let wall = b.tool_c + b.surface_ratio * (temp[b.part] - b.tool_c);
            min_wall = min_wall.min(wall);
            max_wall = max_wall.max(wall);
        }
        let from_part = self
            .cells
            .iter()
            .zip(&temp)
            .zip(&charge.cells)
            .map(|((c, t), v)| c.capacity * (v.temperature - t))
            .sum::<f64>();
        let from_tool = contacts
            .iter()
            .map(|b| b.capacity * (mat.mold_temp_c - b.tool_c))
            .sum::<f64>();
        let to_water = water_gain.iter().sum::<f64>();
        let residual =
            (from_part + from_tool - to_water).abs() / from_part.abs().max(to_water.abs()).max(1e-10);
        if !residual.is_finite() || residual > 1e-7 || !peak.is_finite() || from_part <= 0. {
            return Err(format!("Cooling energy balance failed ({residual:.3e})"));
        }
        // Time-averaged coolant temperature, evaluated along the same
        // path used for the water energy balance.
        let mut segment = 0;
        let mut water = inlet;
        for ch in channels {
            for (i, p) in ch.points.iter_mut().enumerate() {
                if i != 0 {
                    water += water_gain[segment] / (seconds * capacity_rate);
                    segment += 1;
                }
                p.temp_c = water as f32;
            }
        }
        let mut grouped = vec![(0., 0.); self.parent_dims.iter().product()];
        let mut peak_location = [0.; 3];
        for (c, &t) in self.cells.iter().zip(&temp) {
            let group = &mut grouped[c.parent];
            group.0 += t * c.capacity;
            group.1 += c.capacity;
            if t == peak {
                peak_location = c.center;
            }
        }
        let temperatures = grouped
            .into_iter()
            .map(|(q, c)| (c > 0.).then(|| q / c))
            .collect();
        let mean = charge.start.initial_temperature_c[1]
            - from_part / self.cells.iter().map(|c| c.capacity).sum::<f64>();
        let balance = CoolingBalance {
            start: charge.start.clone(),
            dimensions: self.dims,
            active_cells: n,
            boundary_faces: contacts.len(),
            steps,
            dt_s: dt,
            peak_location_mm: peak_location,
            mean_temperature_c: mean,
            volume_mm3: self.volume_mm3,
            mesh_volume_mm3: self.mesh_volume_mm3,
            heat_from_polymer_j: from_part,
            heat_from_tool_j: from_tool,
            heat_to_water_j: to_water,
            relative_energy_error: residual,
            min_channel_clearance_mm: min_distance,
            max_channel_clearance_mm: max_distance,
        };
        Ok(Solution {
            balance,
            at_freeze,
            time_s: seconds,
            peak_c: peak,
            wall_peak_c: wall_peak.max(max_wall),
            wall_delta_c: max_wall - min_wall,
            temperatures,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{bvh_undercut::append_box_tris, materials_db::resolve_mold_grade};

    // Uniform slab with prescribed temperatures on the two Z faces,
    // insulated around its edges. Average the exact Fourier series at Fo=.1.
    #[test]
    fn finite_volume_conduction_converges_to_the_slab_solution() {
        let mut tris = Vec::new();
        append_box_tris(&mut tris, [0.; 3], [32., 16., 4.]);
        let mesh = TriMeshMm::from_tris(tris).unwrap();
        let mat = resolve_mold_grade(Some("pc_abs")).unwrap();
        let alpha = mat.k_w_mk / (mat.density_g_cm3 * 1000. * mat.cp_j_kgk);
        let pi = std::f64::consts::PI;
        let exact = (1..30)
            .step_by(2)
            .map(|k| {
                let d = (k as f64 * pi).powi(2);
                8. * (-0.1 * d).exp() / d
            })
            .sum::<f64>();
        let mut previous = 1.;
        for nz in [6, 12, 24] {
            let grid = Grid::with_dims(&mesh, &mat, [2, 2, nz], [1; 3]).unwrap();
            let count = nz * nz;
            let dt = 0.1 * 0.004f64.powi(2) / alpha / count as f64;
            let mut t = vec![1.; grid.cells.len()];
            let mut rates = vec![0.; t.len()];
            for _ in 0..count {
                grid.conduction_rates(&t, &mut rates);
                assert!(rates.iter().sum::<f64>().abs() < 1e-10);
                for face in &grid.exterior {
                    if face.center[2] < 1e-8 || face.center[2] > 4. - 1e-8 {
                        rates[face.cell] -= mat.k_w_mk * face.area * t[face.cell] / face.half_wall;
                    }
                }
                for (i, cell) in grid.cells.iter().enumerate() {
                    t[i] += dt * rates[i] / cell.capacity;
                }
            }
            let error = (t.iter().sum::<f64>() / t.len() as f64 - exact).abs();
            assert!(error < previous / 3.8, "nz={nz}, error={error}");
            previous = error;
        }
        assert!(previous < 0.001);
    }
}
