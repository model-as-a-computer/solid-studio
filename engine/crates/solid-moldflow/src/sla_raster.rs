//! The outer exposure boundary comes directly from triangle sections at
//! pixel centres. The internal lattice and hollowing use a separately
//! reported engineering grid. Emit spans instead of allocating an 8K bitmap
//! for every physical layer.
use super::{
    Sld1Rect, CELL_EMPTY, CELL_LATTICE, RECT_ROLE_LATTICE, RECT_ROLE_SUPPORT, RECT_ROLE_WALL,
};

pub const RES_X: u16 = 7680;
pub const RES_Y: u16 = 4320;
pub const PITCH: f64 = 0.0285;
pub const BED_X: f64 = RES_X as f64 * PITCH;
pub const BED_Y: f64 = RES_Y as f64 * PITCH;
pub const HEIGHT: f64 = 260.;
pub type Triangle = [[f64; 3]; 3];
pub(crate) type Section = Vec<([f64; 2], [f64; 2])>;

pub fn sections(
    tris: &[Triangle],
    layers: usize,
    dz: f64,
    height: f64,
) -> Result<Vec<Section>, String> {
    let mut bins = vec![Section::new(); layers];
    let mut count = 0;
    for tri in tris {
        let first = tri.iter().map(|p| p[2]).fold(f64::INFINITY, f64::min);
        let last = tri.iter().map(|p| p[2]).fold(f64::NEG_INFINITY, f64::max);
        if last <= first {
            continue;
        }
        let start = (first / dz).floor().max(0.) as usize;
        let end = ((last / dz).ceil() as usize).min(layers);
        for i in start..end {
            // Use the midpoint of the occupied fraction of the last layer.
            let p = i as f64 * dz;
            let z = p + ((p + dz).min(height) - p) * 0.5;
            let mut points = [[0.; 2]; 2];
            let mut n = 0;
            for k in 0..3 {
                let mut a = tri[k];
                let mut b = tri[(k + 1) % 3];
                if a[2] > b[2] {
                    std::mem::swap(&mut a, &mut b);
                }
                if z < a[2] || z >= b[2] {
                    continue;
                }
                let t = (z - a[2]) / (b[2] - a[2]);
                points[n] = [a[0] + (b[0] - a[0]) * t, a[1] + (b[1] - a[1]) * t];
                n += 1;
            }
            if n == 2 && points[0][1] != points[1][1] {
                bins[i].push((points[0], points[1]));
                count += 1;
                if count > 18_000_000 {
                    return Err("SLA section complexity exceeds the in-memory limit".into());
                }
            }
        }
    }
    Ok(bins)
}

/// Coordinates are half-open everywhere, including in SLD1 records.
fn pixel(mm: f64, origin: f64, pitch: f64) -> usize {
    ((mm - origin) / pitch - 0.5).ceil().max(0.) as usize
}

fn crossings(
    section: &Section,
    origin: [f64; 2],
    pitch: f64,
    ny: usize,
) -> Result<Vec<Vec<f64>>, String> {
    let mut remaining = 4_000_000usize;
    let mut rows = vec![Vec::new(); ny];
    for &(mut a, mut b) in section {
        if a[1] > b[1] {
            std::mem::swap(&mut a, &mut b);
        }
        let first = pixel(a[1], origin[1], pitch);
        let last = pixel(b[1], origin[1], pitch).min(ny);
        remaining = remaining
            .checked_sub(last.saturating_sub(first))
            .ok_or("Section crossing budget exceeded")?;
        let slope = (b[0] - a[0]) / (b[1] - a[1]);
        for row in first..last {
            let y = origin[1] + (row as f64 + 0.5) * pitch;
            rows[row].push(a[0] + (y - a[1]) * slope);
        }
    }
    Ok(rows)
}

pub struct Grid {
    pub nx: usize,
    pub ny: usize,
    pub origin: [f64; 2],
    pub pitch: f64,
}

impl Grid {
    // Emit one row of disjoint, half-open intervals at a time. The SLS
    // probe consumes these directly. SLA needs the corresponding masks.
    pub(crate) fn scan(
        &self,
        bins: &[Section],
        mut visit: impl FnMut(usize, usize, &[(usize, usize)]) -> Result<(), String>,
    ) -> Result<(), String> {
        let mut runs: Vec<(usize, usize)> = Vec::new();
        for (i, bin) in bins.iter().enumerate() {
            let rows = crossings(bin, self.origin, self.pitch, self.ny)?;
            for (y, mut row) in rows.into_iter().enumerate() {
                if row.len() % 2 != 0 {
                    return Err(format!("Open cross-section on layer {}", i + 1));
                }
                row.sort_unstable_by(f64::total_cmp);
                runs.clear();
                for span in row.chunks_exact(2) {
                    let x0 = pixel(span[0], self.origin[0], self.pitch);
                    let x1 = pixel(span[1], self.origin[0], self.pitch);
                    if x1 > self.nx {
                        return Err("Section outside processing grid".into());
                    }
                    if x1 <= x0 {
                        continue;
                    }
                    if let Some(last) = runs.last_mut() {
                        if last.1 == x0 {
                            last.1 = x1;
                            continue;
                        }
                    }
                    runs.push((x0, x1));
                }
                visit(i, y, &runs)?;
            }
        }
        Ok(())
    }

    pub fn masks(&self, bins: &[Section]) -> Result<Vec<Vec<u8>>, String> {
        let area = self
            .nx
            .checked_mul(self.ny)
            .ok_or("Invalid processing grid")?;
        let mut out = vec![vec![0; area]; bins.len()];
        self.scan(bins, |z, y, runs| {
            let start = y * self.nx;
            for &(x0, x1) in runs {
                out[z][start + x0..start + x1].fill(1);
            }
            Ok(())
        })?;
        Ok(out)
    }
}

type Run = (u16, u16, u8);
fn push(spans: &mut Vec<Run>, start: u16, end: u16, role: u8) {
    if start >= end {
        return;
    }
    if let Some(t) = spans.last_mut() {
        if t.2 == role && t.1 == start {
            t.1 = end;
            return;
        }
    }
    spans.push((start, end, role));
}
fn column(mm: f64) -> u16 {
    pixel(mm, -BED_X / 2., PITCH).min(RES_X as usize) as u16
}

/// Compress the cavities and lattice by row. Only the region inside a
/// measured wall may be replaced with a cavity or lattice span.
fn edits(g: &Grid, solid: &[u8], actual: &[u8]) -> Vec<Vec<Run>> {
    let mut rows = vec![Vec::new(); g.ny];
    for (y, row) in rows.iter_mut().enumerate() {
        for x in 0..g.nx {
            let k = y * g.nx + x;
            if solid[k] == 0 || !(actual[k] == CELL_EMPTY || actual[k] == CELL_LATTICE) {
                continue;
            }
            let a = g.origin[0] + x as f64 * g.pitch;
            push(row, column(a), column(a + g.pitch), actual[k]);
        }
    }
    rows
}
fn mask_row(spans: &mut Vec<Run>, row: &[f64], changes: &[Run]) -> usize {
    let mut count = 0;
    let mut j = 0;
    for span in row.chunks_exact(2) {
        let mut x = column(span[0]);
        let end = column(span[1]);
        count += (end - x) as usize;
        while j < changes.len() {
            let (lo, hi, role) = changes[j];
            if lo >= end {
                break;
            }
            if hi > x {
                push(spans, x, lo, RECT_ROLE_WALL);
                if role == CELL_LATTICE {
                    push(spans, x.max(lo), end.min(hi), RECT_ROLE_LATTICE);
                }
                x = x.max(hi);
            }
            if hi > end {
                break;
            }
            j += 1;
        }
        push(spans, x, end, RECT_ROLE_WALL);
    }
    count
}

/// Support spans stop at the first surface hit. Any shared pixels belong
/// to the part, so a contact cannot increase the reported cross section twice.
fn union_supports(runs: &mut Vec<Run>, row: &[f64]) {
    if row.is_empty() {
        return;
    }
    let mut more = Vec::new();
    for s in row.chunks_exact(2) {
        let mut x = column(s[0]);
        let end = column(s[1]);
        for &(a, b, _) in runs.iter() {
            if a >= end {
                break;
            }
            if b <= x {
                continue;
            }
            push(&mut more, x, a, RECT_ROLE_SUPPORT);
            x = b.max(x);
        }
        push(&mut more, x, end, RECT_ROLE_SUPPORT);
    }
    runs.append(&mut more);
    runs.sort_unstable();
}

pub struct Exposure {
    pub rects: Vec<Sld1Rect>,
    pub solid: usize,
    pub wall: usize,
    pub lattice: usize,
    pub support: usize,
}
pub fn layer(
    g: &Grid,
    section: &Section,
    supports: &Section,
    solid: &[u8],
    actual: &[u8],
) -> Result<Exposure, String> {
    let origin = [-BED_X / 2., -BED_Y / 2.];
    let mut rows = crossings(section, origin, PITCH, RES_Y as usize)?;
    let mut support_rows = if supports.is_empty() {
        Vec::new()
    } else {
        crossings(supports, origin, PITCH, RES_Y as usize)?
    };
    let mut out = Exposure {
        rects: Vec::new(),
        solid: 0,
        wall: 0,
        lattice: 0,
        support: 0,
    };
    let work = edits(g, solid, actual);
    let mut prev = Vec::<(Run, usize)>::new();
    let mut next = Vec::new();
    let mut spans = Vec::new();
    for (r, row) in rows.iter_mut().enumerate() {
        let y = r as u16;
        let has_support = !support_rows.is_empty() && !support_rows[r].is_empty();
        if row.is_empty() && !has_support {
            prev.clear();
            continue;
        }
        if row.len() % 2 != 0 {
            return Err(format!("Unclosed part at row {r}"));
        }
        row.sort_unstable_by(f64::total_cmp);
        let vy = ((origin[1] + (r as f64 + 0.5) * PITCH - g.origin[1]) / g.pitch).floor() as isize;
        let changes = work.get(vy as usize).map(Vec::as_slice).unwrap_or(&[]);
        spans.clear();
        out.solid += mask_row(&mut spans, row, changes);
        if has_support {
            let sr = &mut support_rows[r];
            if sr.len() % 2 != 0 {
                return Err(format!("Unclosed support at row {r}"));
            }
            sr.sort_unstable_by(f64::total_cmp);
            union_supports(&mut spans, sr);
        }
        next.clear();
        let mut first = 0;
        for &run in &spans {
            let (x0, x1, role) = run;
            let pixels = (x1 - x0) as usize;
            match role {
                RECT_ROLE_LATTICE => out.lattice += pixels,
                RECT_ROLE_SUPPORT => out.support += pixels,
                _ => out.wall += pixels,
            }
            while first < prev.len() && prev[first].0 < run {
                first += 1;
            }
            let id = if first < prev.len() && prev[first].0 == run {
                let i = prev[first].1;
                out.rects[i].y1 = y + 1;
                i
            } else {
                let i = out.rects.len();
                out.rects.push(Sld1Rect {
                    x0,
                    y0: y,
                    x1,
                    y1: y + 1,
                    role,
                });
                i
            };
            next.push((run, id));
        }
        std::mem::swap(&mut prev, &mut next);
    }
    Ok(out)
}

/// Plan separate, tapered posts up to the *first* visible surface from the
/// plate. Screen the entire shaft and the wider pad with additional rays.
/// The tips are contacts, not a proof of force or support sufficiency.
pub fn supports(
    body: &[Triangle],
    dims: [f64; 2],
    drains: &[[f32; 3]],
) -> Result<(Vec<Triangle>, Vec<[f64; 3]>), String> {
    use crate::bvh_undercut::{MeshBvh, TriMeshMm};
    let m = TriMeshMm::from_tris(body.to_vec())?;
    let b = MeshBvh::build(&m);
    let hit = |x: f64, y: f64| {
        b.ray_closest_hit([x, y, -1.], [0., 0., 1.], 0., HEIGHT + 1., usize::MAX)
            .map(|(d, i)| (d - 1., i))
    };
    let [nx, ny] = dims.map(|d| (d / 7.).ceil().max(2.) as usize);
    let mut mesh = Vec::new();
    let mut tips = Vec::<[f64; 3]>::new();
    const SIDES: usize = 12;
    let dir = |i: usize| {
        let a = (i % SIDES) as f64 * std::f64::consts::TAU / SIDES as f64;
        [a.cos(), a.sin()]
    };
    for iy in 0..ny {
        let y = ((iy as f64 + 0.5) / ny as f64 - 0.5) * dims[1];
        for ix in 0..nx {
            let x = ((ix as f64 + 0.5) / nx as f64 - 0.5) * dims[0];
            let Some((z, i)) = hit(x, y) else {
                continue;
            };
            if z < 2.
                || m.normals[i][2] > -0.35
                || x.abs() + 1.6 > BED_X / 2.
                || y.abs() + 1.6 > BED_Y / 2.
            {
                continue;
            }
            if tips.iter().any(|p| (x - p[0]).hypot(y - p[1]) < 3.2)
                || drains
                    .iter()
                    .any(|p| (x - p[0] as f64).hypot(y - p[1] as f64) < 3.6)
            {
                continue;
            }
            let rings = [
                (1.45, 0.),
                (1.45, 0.35),
                (0.55, 0.80),
                (0.55, z - 1.),
                (0.12, z - 0.20),
            ];
            let vertex = |i: usize, (r, h): (f64, f64)| {
                let d = dir(i);
                [x + r * d[0], y + r * d[1], h]
            };
            if rings.iter().any(|&ring| {
                (0..SIDES).any(|j| {
                    let [px, py, h] = vertex(j, ring);
                    hit(px, py).is_some_and(|(limit, _)| limit + 1e-6 < h)
                })
            }) {
                continue;
            }
            let tip = [x, y, z];
            for j in 0..SIDES {
                mesh.push([[x, y, 0.], vertex(j + 1, rings[0]), vertex(j, rings[0])]);
                for pair in rings.windows(2) {
                    let a = vertex(j, pair[0]);
                    let c = vertex(j + 1, pair[1]);
                    mesh.push([a, vertex(j + 1, pair[0]), c]);
                    mesh.push([a, c, vertex(j, pair[1])]);
                }
                mesh.push([vertex(j, rings[4]), vertex(j + 1, rings[4]), tip]);
            }
            tips.push(tip);
        }
    }
    Ok((mesh, tips))
}
