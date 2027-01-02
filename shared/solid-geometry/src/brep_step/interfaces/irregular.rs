//! Some reduced meshes stagger the vertices around both ends of a cylinder.
//! For closed solids estimate the rotation axis from the area-normal tensor.
//! A closed edge-connected section and independent fits at both ends are
//! still required. Only the common uninterrupted span is measured.
use super::super::fit_at_axis;
use super::*;

fn symmetry(mesh: &[Triangle], normals: &[V]) -> Option<V> {
    let mut a = [[0.; 3]; 3];
    for (tri, n) in mesh.iter().zip(normals) {
        let [u, v, w] = tri.map(|p| p.map(f64::from));
        let area = length(cross(sub(v, u), sub(w, u)));
        for i in 0..3 {
            for j in 0..3 {
                a[i][j] += area * n[i] * n[j]
            }
        }
    }
    // With two repeated eigenvalues, subtracting the average makes the
    // isolated eigenvalue twice as large in magnitude as either other.
    let average = (a[0][0] + a[1][1] + a[2][2]) / 3.;
    for i in 0..3 {
        a[i][i] -= average
    }
    let mut axis = unit3(
        *a.iter()
            .max_by(|u, v| length(**u).total_cmp(&length(**v)))?,
    )?;
    for _ in 0..24 {
        axis = unit3(a.map(|row| dot(row, axis)))?
    }
    let lambda = dot(axis, a.map(|row| dot(row, axis)));
    if lambda.abs() < average * 0.025 {
        return None;
    }
    for i in 0..3 {
        for j in 0..3 {
            let expected = lambda * (1.5 * axis[i] * axis[j] - if i == j { 0.5 } else { 0. });
            if (expected - a[i][j]).abs() > lambda.abs() * 0.18 {
                return None;
            }
        }
    }
    Some(axis)
}

fn extent(p: &[V], axis: V) -> (f64, f64) {
    p.iter()
        .map(|&v| dot(v, axis))
        .fold((f64::INFINITY, f64::NEG_INFINITY), |(l, h), z| {
            (l.min(z), h.max(z))
        })
}

// Fit both projected circles to refine tilt. The end rings are sampled at
// different angles, so averaging their vertex positions would bias the axis.
fn refine(points: &[V], axis: V) -> Option<V> {
    let (u, v) = ortho_frame(axis);
    let (lo, hi) = extent(points, axis);
    let mut centers = Vec::new();
    for high in [false, true] {
        let pts: Vec<_> = points
            .iter()
            .copied()
            .filter(|&p| (dot(p, axis) > (lo + hi) * 0.5) == high)
            .collect();
        if pts.len() < 10 {
            return None;
        }
        let mean: V =
            std::array::from_fn(|k| pts.iter().map(|p| p[k]).sum::<f64>() / pts.len() as f64);
        let (mut xx, mut xy, mut yy, mut xr, mut yr) = (0., 0., 0., 0., 0.);
        for p in pts {
            let d = sub(p, mean);
            let (x, y) = (dot(d, u), dot(d, v));
            xx += x * x;
            xy += x * y;
            yy += y * y;
            xr += x * (x * x + y * y) * 0.5;
            yr += y * (x * x + y * y) * 0.5;
        }
        let det = xx * yy - xy * xy;
        if det < 1e-10 {
            return None;
        }
        centers.push(at(
            at(mean, u, (xr * yy - yr * xy) / det),
            v,
            (yr * xx - xr * xy) / det,
        ));
    }
    unit3(sub(centers[1], centers[0]))
}

fn measure(
    mesh: &[Triangle],
    normals: &[V],
    neighbors: &[[usize; 3]],
    strip: &[usize],
    mut axis: V,
) -> Option<Band> {
    if strip.len() < 20 {
        return None;
    }
    let points: Vec<_> = strip
        .iter()
        .flat_map(|&i| mesh[i].map(|p| p.map(f64::from)))
        .collect();
    for _ in 0..3 {
        axis = refine(&points, axis)?;
    }
    let c = fit_at_axis(strip, mesh, normals, axis)?;
    let (x, y) = ortho_frame(axis);
    let (mut low, mut high) = (0.0f64, c.height);
    let mut error = 0f64;
    let mut angles = [Vec::new(), Vec::new()];
    for &i in strip {
        if dot(normals[i], axis).abs() > 0.12 {
            return None;
        }
        let v = mesh[i].map(|p| sub(p.map(f64::from), c.origin_bottom));
        for k in 0..3 {
            let p = v[k];
            if (dot(p, normals[i]) < 0.) != c.is_hole {
                return None;
            }
            error = error.max((radial(p, axis) - c.radius).abs());
            if strip.binary_search(&neighbors[i][k]).is_ok() {
                continue;
            }
            let (a, b) = (dot(p, axis), dot(v[(k + 1) % 3], axis));
            let end = usize::from(a > c.height * 0.5);
            if end == 0 {
                low = low.max(a.max(b));
            } else {
                high = high.min(a.min(b));
            }
            angles[end].push(dot(p, y).atan2(dot(p, x)));
        }
    }
    if high - low < (c.height * 0.6).max(0.3) || error > 0.04_f64.min(c.radius * 0.02) {
        return None;
    }
    for ring in &mut angles {
        if ring.len() < 10 {
            return None;
        }
        ring.sort_by(f64::total_cmp);
        ring.push(ring[0] + 2. * PI);
        if ring.windows(2).any(|w| w[1] - w[0] > 0.735) {
            return None;
        }
    }
    Some(Band {
        trimmed: true,
        bore: c.is_hole,
        center_mm: at(c.origin_bottom, axis, (low + high) * 0.5),
        axis,
        diameter_mm: 2. * c.radius,
        length_mm: high - low,
        max_radial_error_mm: error,
        first_face: strip[0],
        faces: strip.len(),
    })
}

pub(super) fn append(
    mesh: &[Triangle],
    normals: &[V],
    neighbors: &[[usize; 3]],
    walls: &mut Vec<Band>,
) {
    let Some(axis) = symmetry(mesh, normals) else {
        return;
    };
    let z: Vec<_> = mesh
        .iter()
        .map(|t| extent(&t.map(|p| p.map(f64::from)), axis))
        .collect();
    let mid = (z.iter().map(|p| p.0).fold(f64::INFINITY, f64::min)
        + z.iter().map(|p| p.1).fold(f64::NEG_INFINITY, f64::max))
        * 0.5;
    let mut skip: Vec<_> = z.iter().map(|&(l, h)| l > mid || h < mid).collect();
    for i in 0..mesh.len() {
        if skip[i] {
            continue;
        }
        skip[i] = true;
        let mut strip = vec![i];
        let mut cursor = 0;
        while cursor < strip.len() {
            let f = strip[cursor];
            cursor += 1;
            for k in neighbors[f] {
                if k < mesh.len() && !skip[k] && dot(normals[k], normals[f]) >= 0.75 {
                    skip[k] = true;
                    strip.push(k);
                }
            }
        }
        strip.sort_unstable();
        if walls
            .iter()
            .any(|w| strip.binary_search(&w.first_face).is_ok())
        {
            continue;
        }
        if let Some(wall) = measure(mesh, normals, neighbors, &strip, axis) {
            walls.push(wall)
        }
    }
}
