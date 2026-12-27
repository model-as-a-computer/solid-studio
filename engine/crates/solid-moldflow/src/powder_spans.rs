//! Run-length representation of the same voxel screen used for small parts.
//! Adjacent rows are face-connected exactly where open X intervals overlap.
//! A ball on this lattice is a collection of X intervals, one per (dy,dz).
//! Memory scales with the number of surface crossings, not the bed volume.
use super::BORE;

type Span = (usize, usize);
const MAX_RUNS: usize = 3_000_000;
const COMPLEXITY: &str = "Powder screen exceeds the surface complexity budget";

pub(super) struct Rows {
    dims: [usize; 3],
    offsets: Vec<usize>,
    spans: Vec<Span>,
}

fn root(parent: &mut [usize], mut k: usize) -> usize {
    while parent[k] != k {
        parent[k] = parent[parent[k]];
        k = parent[k];
    }
    k
}

fn merge(row: &mut Vec<Span>) {
    row.sort_unstable();
    let mut n = 0;
    for i in 0..row.len() {
        let (a, b) = row[i];
        if n > 0 && row[n - 1].1 >= a {
            row[n - 1].1 = row[n - 1].1.max(b);
        } else {
            row[n] = (a, b);
            n += 1;
        }
    }
    row.truncate(n);
}

fn invert(width: usize, row: &[Span], gaps: &mut Vec<Span>) {
    gaps.clear();
    let mut x = 0;
    for &(a, b) in row {
        if x < a {
            gaps.push((x, a));
        }
        x = b;
    }
    if x < width {
        gaps.push((x, width));
    }
}

impl Rows {
    pub(super) fn new(dims: [usize; 3]) -> Self {
        let mut offsets = Vec::with_capacity(dims[1] * dims[2] + 1);
        offsets.push(0);
        Self {
            dims,
            offsets,
            spans: Vec::new(),
        }
    }
    pub(super) fn push(&mut self, row: &[Span]) -> Result<(), String> {
        if row.len() > MAX_RUNS - self.spans.len() {
            return Err(COMPLEXITY.into());
        }
        self.spans.extend_from_slice(row);
        self.offsets.push(self.spans.len());
        Ok(())
    }
    fn row(&self, i: usize) -> &[Span] {
        &self.spans[self.offsets[i]..self.offsets[i + 1]]
    }
    fn count(&self) -> usize {
        self.spans.iter().map(|&(a, b)| b - a).sum()
    }
    fn first(&self) -> Option<[usize; 3]> {
        let i = self.offsets.iter().position(|&x| x != 0)? - 1;
        Some([self.spans[0].0, i % self.dims[1], i / self.dims[1]])
    }
    // Label all free runs, then separate the padded corner's component.
    fn connected_void(&self) -> Result<(Self, Self), String> {
        let [nx, ny, nz] = self.dims;
        let mut void = Self::new(self.dims);
        let mut gaps = Vec::new();
        for i in 0..ny * nz {
            invert(nx, self.row(i), &mut gaps);
            void.push(&gaps)?;
        }
        if void.first() != Some([0; 3]) {
            return Err("Missing exterior powder padding".into());
        }
        let mut parent: Vec<_> = (0..void.spans.len()).collect();
        for i in 0..ny * nz {
            for step in [1, ny] {
                if i < step || (step == 1 && i % ny == 0) {
                    continue;
                }
                let mut a = void.offsets[i - step];
                let mut b = void.offsets[i];
                while a < void.offsets[i - step + 1] && b < void.offsets[i + 1] {
                    let (x0, x1) = void.spans[a];
                    let (y0, y1) = void.spans[b];
                    if x0 < y1 && y0 < x1 {
                        let u = root(&mut parent, a);
                        let v = root(&mut parent, b);
                        parent[u.max(v)] = u.min(v);
                    }
                    if x1 <= y1 {
                        a += 1;
                    }
                    if y1 <= x1 {
                        b += 1;
                    }
                }
            }
        }
        let mut inside = Self::new(self.dims);
        let mut outside = Self::new(self.dims);
        for i in 0..ny * nz {
            for k in void.offsets[i]..void.offsets[i + 1] {
                let out = if root(&mut parent, k) == 0 {
                    &mut outside
                } else {
                    &mut inside
                };
                out.spans.push(void.spans[k]);
            }
            inside.offsets.push(inside.spans.len());
            outside.offsets.push(outside.spans.len());
        }
        Ok((outside, inside))
    }
    // Integer squared distances avoid rounding the probe radius to a
    // different number of voxels along diagonals.
    fn grow(&self, squared: usize, cover: Option<&Self>) -> Result<Self, String> {
        let [nx, ny, nz] = self.dims;
        let radius = (squared as f64).sqrt() as isize;
        let mut offsets = vec![];
        for dz in -radius..=radius {
            for dy in -radius..=radius {
                let d = (dz * dz + dy * dy) as usize;
                if d <= squared {
                    offsets.push((dz, dy, ((squared - d) as f64).sqrt() as usize));
                }
            }
        }
        offsets.sort_by_key(|&(_, _, r)| std::cmp::Reverse(r));
        let mut result = Self::new(self.dims);
        let mut row = vec![];
        let mut budget = 320_000_000_usize;
        for i in 0..ny * nz {
            row.clear();
            if let Some(filled) = cover {
                row.extend_from_slice(filled.row(i));
            }
            let y = i % ny;
            let z = i / ny;
            for &(dz, dy, dx) in &offsets {
                let a = (y as isize + dy) as usize;
                let b = (z as isize + dz) as usize;
                if a >= ny || b >= nz {
                    continue;
                }
                let other = self.row(b * ny + a);
                budget = budget.checked_sub(other.len()).ok_or(COMPLEXITY)?;
                for &(lo, hi) in other {
                    let span = (lo.saturating_sub(dx), nx.min(hi + dx));
                    if let Some(last) = row.last_mut() {
                        if last.0 <= span.1 && span.0 <= last.1 {
                            last.0 = last.0.min(span.0);
                            last.1 = last.1.max(span.1);
                            continue;
                        }
                    }
                    row.push(span);
                }
                // Try the central row first: it often covers the whole
                // line with the solid, especially for a large flat wall.
                if row.len() > 1 && dx == radius as usize {
                    merge(&mut row);
                }
                if row.as_slice() == [(0, nx)] {
                    break;
                }
            }
            merge(&mut row);
            result.push(&row)?;
        }
        Ok(result)
    }
    fn constricted(&self, min_clear: f64) -> Result<Self, String> {
        // Probe centres strictly closer than min_clear are blocked.
        let blocked = self.grow((min_clear * min_clear).ceil() as usize - 1, None)?;
        let (exterior, enclosed) = blocked.connected_void()?;
        drop(blocked);
        let covered = exterior.grow((3. * min_clear * min_clear).floor() as usize, Some(self))?;
        let mut trapped = Self::new(self.dims);
        let mut gaps = Vec::new();
        for i in 0..self.dims[1] * self.dims[2] {
            invert(self.dims[0], covered.row(i), &mut gaps);
            // Count the union: empty cells too far from any reachable
            // probe, and free probe centres in an isolated component.
            gaps.extend_from_slice(enclosed.row(i));
            merge(&mut gaps);
            trapped.push(&gaps)?;
        }
        Ok(trapped)
    }
    pub(super) fn screen(
        &self,
        pitch: f64,
        volume: f64,
    ) -> Result<(&'static str, usize, Option<[usize; 3]>), String> {
        let (_, sealed) = self.connected_void()?;
        if !sealed.spans.is_empty() {
            return Ok(("sealed", sealed.count(), sealed.first()));
        }
        if (self.count() as f64 * pitch.powi(3) - volume).abs() > 0.12 * volume {
            return Err("insufficient sampling for measured solid volume".into());
        }
        let trapped = self.constricted(BORE / (2. * pitch) + 3_f64.sqrt() / 2.)?;
        Ok((
            if trapped.spans.is_empty() {
                "clear"
            } else {
                "constricted"
            },
            trapped.count(),
            trapped.first(),
        ))
    }
}

#[cfg(test)]
#[test]
fn probe_and_connected_labels_match_dense_reference_cell_for_cell() {
    use super::tests::{distance, exterior};
    let dims = [35, 33, 30];
    let [nx, ny, nz] = dims;
    for pitch in [0.3_f64, 0.4, 0.5] {
        let mut mask = vec![false; nx * ny * nz];
        let mut runs = Rows::new(dims);
        for i in 0..ny * nz {
            let y = i % ny;
            let z = i / ny;
            let mut row = vec![];
            for x in 0..nx {
                // A cavity with two tiny apertures, rough protrusions and a
                // separate enclosed void checks overlap and union accounting.
                if (7..28).contains(&x)
                    && (7..26).contains(&y)
                    && (7..23).contains(&z)
                    && (!(10..24).contains(&x)
                        || !(10..23).contains(&y)
                        || !(10..20).contains(&z)
                        || (x * 73 + y * 11 + z * 29) % 97 == 0)
                    && !(x < 12 && y == 14 && z == 13)
                    && !(x == 22 && y == 11 && z < 12)
                    && !(x == 26 && y == 16 && z == 13)
                {
                    mask[i * nx + x] = true;
                    row.push((x, x + 1));
                }
            }
            merge(&mut row);
            runs.push(&row).unwrap();
        }
        let min_clear = BORE / (2. * pitch) + 3_f64.sqrt() / 2.;
        let blocked: Vec<_> = distance(&mask, dims)
            .into_iter()
            .map(|d| d < min_clear * min_clear)
            .collect();
        let out = exterior(&mask, dims);
        let reachable = exterior(&blocked, dims);
        let reach = distance(&reachable, dims);
        let (seen, closed) = runs.connected_void().unwrap();
        let trapped = runs.constricted(min_clear).unwrap();
        let at = |r: &Rows, k: usize| {
            r.row(k / nx)
                .iter()
                .any(|&(a, b)| a <= k % nx && k % nx < b)
        };
        for k in 0..mask.len() {
            assert_eq!(at(&seen, k), out[k]);
            assert_eq!(at(&closed, k), !mask[k] && !out[k]);
            assert_eq!(
                at(&trapped, k),
                !mask[k]
                    && ((!blocked[k] && !reachable[k]) || reach[k] > 3. * min_clear * min_clear)
            );
        }
    }
}
