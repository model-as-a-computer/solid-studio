//! Mesh measurements for review. Use the STEP fitter without exporting STEP.
//! Only a complete cylindrical band with both end rims can support a fit.
use super::{
    cross64 as cross, dot64 as dot, norm3 as length, ortho_frame, try_fit_cylinder, unit3,
    Deserialize, HashMap, Serialize, Triangle, PI,
};
type V = [f64; 3];
mod irregular;
fn sub(a: V, b: V) -> V {
    std::array::from_fn(|k| a[k] - b[k])
}
fn at(p: V, a: V, t: f64) -> V {
    std::array::from_fn(|k| p[k] + t * a[k])
}
fn radial(p: V, a: V) -> f64 {
    length(cross(p, a))
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Band {
    /// True for a continuous middle section with uneven end rims.
    #[serde(default)]
    pub trimmed: bool,
    pub bore: bool,
    pub center_mm: V,
    pub axis: V,
    pub diameter_mm: f64,
    pub length_mm: f64,
    pub max_radial_error_mm: f64,
    pub first_face: usize,
    pub faces: usize,
}

/// Pair exact edges rather than welding neighbouring parts. Grow a strip
/// from the generator common to two non-coplanar facets. Faces may be split
/// along arbitrary diagonals. Reject partial arcs and missing side walls.
pub fn bands(mesh: &[Triangle]) -> Vec<Band> {
    measure_walls(mesh, false)
}

pub fn measure_walls(mesh: &[Triangle], closed: bool) -> Vec<Band> {
    let n = mesh.len();
    let mut neighbors = vec![[n; 3]; n];
    let mut edges = HashMap::new();
    let mut normals = Vec::with_capacity(n);
    for (i, t) in mesh.iter().enumerate() {
        let [a, b, c] = t.map(|p| p.map(f64::from));
        normals.push(unit3(cross(sub(b, a), sub(c, a))).unwrap_or([0.; 3]));
        let v = t.map(|p| p.map(|x| if x == 0. { 0 } else { x.to_bits() }));
        for e in 0..3 {
            let (a, b) = (v[e], v[(e + 1) % 3]);
            use std::collections::hash_map::Entry;
            match edges.entry((a.min(b), a.max(b))) {
                Entry::Vacant(slot) => {
                    slot.insert((i, e, a < b));
                }
                Entry::Occupied(mut slot) => {
                    let (j, k, forward) = *slot.get();
                    // Only two opposite half-edges may connect a band.
                    if j == n {
                        continue;
                    }
                    if neighbors[j][k] != n || forward == (a < b) {
                        let old = neighbors[j][k];
                        if old < n {
                            for nb in &mut neighbors[old] {
                                if *nb == j {
                                    *nb = n;
                                }
                            }
                        }
                        neighbors[j][k] = n;
                        slot.insert((n, 0, false));
                    } else {
                        neighbors[i][e] = j;
                        neighbors[j][k] = i;
                    }
                }
            }
        }
    }
    drop(edges);
    let mut result = Vec::new();
    let mut marked = vec![false; n];
    let mut visited = vec![n; n];
    for i in 0..n {
        if marked[i] {
            continue;
        }
        let Some(j) = neighbors[i].iter().copied().find(|&j| {
            j < n && !marked[j] && (0.75..0.9997).contains(&dot(normals[i], normals[j]))
        }) else {
            continue;
        };
        let Some(axis) = unit3(cross(normals[i], normals[j])) else {
            continue;
        };
        let mut strip = vec![i];
        visited[i] = i;
        let mut cursor = 0;
        while cursor < strip.len() {
            let f = strip[cursor];
            cursor += 1;
            for k in neighbors[f] {
                if k < n
                    && visited[k] != i
                    && !marked[k]
                    && dot(axis, normals[k]).abs() < 0.012
                    && dot(normals[f], normals[k]) >= 0.75
                {
                    visited[k] = i;
                    strip.push(k);
                }
            }
        }
        if strip.len() < 16 {
            continue;
        }
        for &f in &strip {
            marked[f] = true;
        }
        let Some(c) = try_fit_cylinder(&strip, mesh, &normals) else {
            continue;
        };
        let mut error = 0_f64;
        let mut angles = Vec::new();
        let (x, y) = ortho_frame(c.axis);
        let mut rims = [0; 2];
        let valid = strip.iter().all(|&f| {
            let v = mesh[f].map(|p| sub(p.map(f64::from), c.origin_bottom));
            for e in 0..3 {
                let p = v[e];
                error = error.max((radial(p, c.axis) - c.radius).abs());
                if (dot(p, normals[f]) < 0.) != c.is_hole {
                    return false;
                }
                let nb = neighbors[f][e];
                if nb < n && visited[nb] == i {
                    continue;
                }
                let z = dot(p, c.axis);
                let end = usize::from(z > c.height * 0.5);
                let target = if end == 1 { c.height } else { 0. };
                if (z - target).abs() > 0.02 || (dot(v[(e + 1) % 3], c.axis) - target).abs() > 0.02
                {
                    return false;
                }
                rims[end] += 1;
                if end == 0 {
                    angles.push(dot(y, p).atan2(dot(x, p)));
                }
            }
            true
        });
        if !valid || rims.iter().any(|&k| k < 10) || error > 0.025_f64.min(c.radius * 0.02) {
            continue;
        }
        angles.sort_by(f64::total_cmp);
        angles.push(angles[0] + 2. * PI);
        if angles.windows(2).any(|ab| ab[1] - ab[0] > 0.735) {
            continue;
        }
        result.push(Band {
            trimmed: false,
            bore: c.is_hole,
            axis: c.axis,
            center_mm: at(c.origin_bottom, c.axis, c.height * 0.5),
            diameter_mm: c.radius * 2.,
            length_mm: c.height,
            max_radial_error_mm: error,
            first_face: i,
            faces: strip.len(),
        });
    }
    if closed {
        irregular::append(mesh, &normals, &neighbors, &mut result);
    }
    result
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct AxialFit {
    pub diameter_gap_mm: f64,
    pub end_offset_mm: f64,
    pub overlap_mm: f64,
    pub angle_deg: f64,
}

fn alignment(a: &Band, b: &Band, diagnostic: bool) -> Option<AxialFit> {
    let cos = dot(a.axis, b.axis);
    if cos.abs() < if diagnostic { 0.9982 } else { 0.99999 } {
        return None;
    }
    let delta = sub(b.center_mm, a.center_mm);
    let z = dot(delta, a.axis);
    let half = b.length_mm * 0.5 * cos.abs();
    let lo = (z - half).max(-a.length_mm * 0.5);
    let hi = (z + half).min(a.length_mm * 0.5);
    let overlap = hi - lo;
    if overlap < 0.25_f64.max(a.length_mm.min(b.length_mm) * 0.25) {
        return None;
    }
    let distance = |t| radial(at(delta, b.axis, (t - z) / cos), a.axis);
    let offset = distance(lo).max(distance(hi));
    if offset
        > if diagnostic {
            (a.diameter_mm * 0.04).min(0.6)
        } else {
            0.05
        }
    {
        return None;
    }
    Some(AxialFit {
        diameter_gap_mm: b.diameter_mm - a.diameter_mm,
        end_offset_mm: offset,
        overlap_mm: overlap,
        angle_deg: cos.abs().min(1.).acos().to_degrees(),
    })
}

/// Signed nominal diameter difference only. Faceting and offsets can
/// dominate it. This does not calculate physical clearance or a fit class.
pub fn axial_fit(shaft: &Band, bore: &Band) -> Option<AxialFit> {
    compare(shaft, bore, false)
}

/// A second, wider search flags alignment discrepancies on two closed
/// solids only. It must never contribute to the number of fit candidates.
pub fn misalignment(shaft: &Band, bore: &Band) -> Option<AxialFit> {
    if axial_fit(shaft, bore).is_some() {
        return None;
    }
    compare(shaft, bore, true)
}

fn compare(shaft: &Band, bore: &Band, diagnostic: bool) -> Option<AxialFit> {
    if shaft.bore || !bore.bore {
        return None;
    }
    let f = alignment(shaft, bore, diagnostic)?;
    let gap = f.diameter_gap_mm;
    if gap < -0.15 || gap > 0.6 || gap.abs() > 0.10 * shaft.diameter_mm {
        return None;
    }
    Some(f)
}

#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "snake_case")]
pub enum Kind {
    Washer,
    Sleeve,
    Pin,
    Headed,
}
impl Kind {
    pub fn label(self) -> &'static str {
        match self {
            Self::Washer => "垫圈形",
            Self::Sleeve => "套筒形",
            Self::Pin => "圆柱销形",
            Self::Headed => "带头紧固件形",
        }
    }
}

#[derive(Debug, Serialize, Deserialize)]
pub struct Hardware {
    pub kind: Kind,
    pub outer_mm: f64,
    pub bore_mm: Option<f64>,
    pub length_mm: f64,
    pub head_mm: Option<f64>,
    pub envelope_fill: f64,
    pub axis: V,
    pub center_mm: V,
}

/// Classify only whole-body envelopes, never a boss or hole alone. A
/// matching silhouette does not identify the part number or thread.
pub fn hardware(mesh: &[Triangle], volume: f64, walls: &[Band]) -> Option<Hardware> {
    let outer = walls
        .iter()
        .filter(|a| !a.bore)
        .max_by(|a, b| a.diameter_mm.total_cmp(&b.diameter_mm))?;
    let r = 0.5 * outer.diameter_mm;
    let mut lo = f64::INFINITY;
    let mut hi = f64::NEG_INFINITY;
    let mut inner = f64::INFINITY;
    for p in mesh.iter().flatten() {
        let v = sub(p.map(f64::from), outer.center_mm);
        let t = dot(v, outer.axis);
        lo = lo.min(t);
        hi = hi.max(t);
        let radius = radial(v, outer.axis);
        inner = inner.min(radius);
        if radius > r + 0.03 {
            return None;
        }
    }
    let h = hi - lo;
    if h <= 0. || !volume.is_finite() || volume <= 0. {
        return None;
    }
    let make = |kind, d, bore, head, fill| {
        Some(Hardware {
            kind,
            outer_mm: d,
            bore_mm: bore,
            length_mm: h,
            head_mm: head,
            envelope_fill: fill,
            axis: outer.axis,
            center_mm: at(outer.center_mm, outer.axis, (lo + hi) * 0.5),
        })
    };
    let d = 2. * r;
    if outer.length_mm >= 0.67 * h {
        let bore = walls
            .iter()
            .filter(|b| b.bore && alignment(outer, b, false).is_some() && b.length_mm >= 0.67 * h)
            .min_by(|a, b| a.diameter_mm.total_cmp(&b.diameter_mm));
        if let Some(b) = bore {
            let radius = b.diameter_mm * 0.5;
            if radius >= r || inner + 0.03 < radius || radius < 0.14 * r {
                return None;
            }
            let fill = volume / (PI * (r * r - radius * radius) * h);
            if !(0.88..=1.012).contains(&fill) {
                return None;
            }
            let kind = if h <= 0.22 * d {
                Kind::Washer
            } else {
                Kind::Sleeve
            };
            return make(kind, d, Some(b.diameter_mm), None, fill);
        }
        let fill = volume / (PI * r * r * h);
        if h >= 1.4 * d && walls.iter().all(|b| !b.bore) && (0.94..=1.005).contains(&fill) {
            return make(Kind::Pin, d, None, None, fill);
        }
        return None;
    }
    for shank in walls
        .iter()
        .filter(|b| !b.bore && b.length_mm > h * 0.45 && b.length_mm >= b.diameter_mm)
    {
        if !(1.3..=2.4).contains(&(d / shank.diameter_mm))
            || dot(shank.axis, outer.axis).abs() < 0.99999
        {
            continue;
        }
        let v = sub(shank.center_mm, outer.center_mm);
        if radial(v, outer.axis) > 0.03 {
            continue;
        }
        let sign = dot(v, outer.axis).signum();
        let head_end = if sign > 0. { -lo } else { hi };
        let neck = dot(v, outer.axis).abs() - 0.5 * shank.length_mm;
        let head = head_end + neck;
        if head < 0.2 * d
            || head > d
            || outer.length_mm < 0.55 * head
            || neck < outer.length_mm * 0.5 - 0.03
        {
            continue;
        }
        let q = shank.diameter_mm * 0.5;
        if mesh.iter().flatten().any(|p| {
            let v = sub(p.map(f64::from), outer.center_mm);
            sign * dot(v, outer.axis) > neck + 0.03 && radial(v, outer.axis) > q + 0.03
        }) {
            continue;
        }
        let fill = volume / (PI * (r * r * head + q * q * (h - head)));
        if (0.78..=1.01).contains(&fill) {
            return make(Kind::Headed, shank.diameter_mm, None, Some(d), fill);
        }
    }
    None
}
