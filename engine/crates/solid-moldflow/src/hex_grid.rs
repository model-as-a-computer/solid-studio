//! Estimate material occupancy, including voids, on an anisotropic HEX8
//! grid. Integrate material intervals exactly along X at subcell samples
//! in Y and Z. Signed winding handles inner shells and shared edges.
use crate::bvh_undercut::TriMeshMm;

pub(super) fn dimensions(span: [f64; 3]) -> [usize; 3] {
    let max_s = span[0].max(span[1]).max(span[2]).max(1.0);

    // Choose grid resolution proportional to aspect ratio, targeting ~250..420 total cells
    let target_longest = 10.0_f64;
    let nx = ((span[0] / max_s * target_longest).round() as usize).clamp(3, 12);
    let ny = ((span[1] / max_s * target_longest).round() as usize).clamp(3, 12);
    let nz = ((span[2] / max_s * target_longest).round() as usize).clamp(2, 8);
    [nx, ny, nz]
}

/// Adaptive finer grid dimensions for thin-walled or multi-feature parts where the
/// fast Tier-1 grid cannot resolve a continuous load path.
pub(super) fn dimensions_for_target(
    span: [f64; 3],
    target_longest: f64,
    max_axis: usize,
) -> [usize; 3] {
    let max_s = span[0].max(span[1]).max(span[2]).max(1.0);
    let mut dims = [
        ((span[0] / max_s * target_longest).round() as usize).clamp(3, max_axis),
        ((span[1] / max_s * target_longest).round() as usize).clamp(3, max_axis),
        ((span[2] / max_s * target_longest).round() as usize).clamp(3, max_axis),
    ];
    // Cap total cell budget at ~3,200 cells so SSOR-PCG stays interactive (< 1s)
    while dims[0] * dims[1] * dims[2] > 3200 {
        if let Some(k) = (0..3).max_by_key(|&i| dims[i]) {
            if dims[k] <= 4 {
                break;
            }
            dims[k] -= 1;
        } else {
            break;
        }
    }
    dims
}

/// Give bending at least four elements through the short dimension,
/// independent of the CAD axis order. Limit cost for nearly cubic solids.
/// The thermal solver refines *these same* cells in all three directions.
pub(super) fn warpage_dimensions(span: [f64; 3]) -> [usize; 3] {
    let max = span.into_iter().fold(0.,f64::max);
    for target in (12..=16).rev() {
        let dims=span.map(|s| ((s/max*target as f64).round() as usize).clamp(4,target));
        if dims.iter().product::<usize>()<=1728 { return dims; }
    }
    [12;3]
}

pub(super) fn fractions(mesh: &TriMeshMm, size: [usize; 3]) -> Result<Vec<f64>, String> {
    let [nx, ny, nz] = size;
    let dims = mesh.span_mm();
    if dims.iter().any(|d| !d.is_finite() || *d < 1e-6) {
        return Err("FEA requires a nondegenerate solid".into());
    }
    let count = if mesh.tris.len() < 120_000 { 7 } else { 4 };
    let (sy, sz) = (count * ny, count * nz);
    let mut rays = vec![Vec::<(f64, i32)>::new(); sy * sz];
    let n = [nx, sy, sz];
    let scale: [f64; 3] = std::array::from_fn(|k| n[k] as f64 / dims[k]);
    let mut intersections = 0;
    for t in &mesh.tris {
        let [a, b, c]: [[f64; 3]; 3] =
            t.map(|p| std::array::from_fn(|k| (p[k] - mesh.bbox_min[k]) * scale[k]));
        let (y1, z1, y2, z2) = (b[1] - a[1], b[2] - a[2], c[1] - a[1], c[2] - a[2]);
        let det = y1 * z2 - y2 * z1;
        if det.abs() < 1e-13 {
            continue;
        }
        let sign = if det > 0. { 1 } else { -1 };
        let range = |k: usize| {
            let lo = a[k].min(b[k]).min(c[k]);
            let hi = a[k].max(b[k]).max(c[k]);
            (lo.floor() as usize)..(hi.ceil() as usize).min(n[k])
        };
        for z in range(2) {
            for y in range(1) {
                // Unequal infinitesimal shifts avoid coincident face diagonals.
                let dy = y as f64 + 0.500000133 - a[1];
                let dz = z as f64 + 0.500000379 - a[2];
                let u = (dy * z2 - dz * y2) / det;
                let v = (dz * y1 - dy * z1) / det;
                if u < 0. || v < 0. || u + v > 1. {
                    continue;
                }
                let x = a[0] + (b[0] - a[0]) * u + (c[0] - a[0]) * v;
                rays[z * sy + y].push((x.clamp(0., nx as f64), sign));
                intersections += 1;
                if intersections > 5_000_000 {
                    return Err("FEA cross-section complexity exceeds the grid limit".into());
                }
            }
        }
    }
    let mut fill = vec![0.; nx * ny * nz];
    let weight = 1. / (count * count) as f64;
    for (row, mut ray) in rays.into_iter().enumerate() {
        ray.sort_by(|a, b| a.0.total_cmp(&b.0));
        let offset = ((row / sy / count) * ny + (row % sy / count)) * nx;
        let mut depth = 0;
        let mut lo = 0_f64;
        for (x, sign) in ray {
            if depth != 0 && x > lo {
                for i in (lo.floor() as usize)..(x.ceil() as usize).min(nx) {
                    fill[offset + i] += weight * (x.min(i as f64 + 1.) - lo.max(i as f64)).max(0.);
                }
            }
            depth += sign;
            lo = x;
        }
        if depth != 0 {
            return Err("FEA requires closed, consistently oriented sections".into());
        }
    }
    for f in &mut fill {
        if *f < 1e-8 {
            *f = 0.;
        } else {
            *f = f.min(1.);
        }
    }
    let actual = mesh.signed_volume_mm3();
    let sampled = fill.iter().sum::<f64>() / scale.iter().product::<f64>() * (count * count) as f64;
    if actual <= 0. || !sampled.is_finite() || (actual - sampled).abs() > actual * 0.25 {
        return Err(format!(
            "FEA cell volume {:.2} vs mesh {:.2} mm³. Refine or repair this solid.",
            sampled, actual
        ));
    }
    Ok(fill)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::bvh_undercut::append_box_tris;
    #[test]
    fn closed_void_is_not_a_solid_voxel() {
        let mut t = vec![];
        append_box_tris(&mut t, [0.; 3], [30.; 3]);
        append_box_tris(&mut t, [5.; 3], [25.; 3]);
        for q in &mut t[12..] {
            q.swap(1, 2);
        }
        let mesh = TriMeshMm::from_tris(t).unwrap();
        let f = fractions(&mesh, [6, 6, 6]).unwrap();
        assert_eq!(f[2 * 36 + 2 * 6 + 2], 0.);
        assert!((f.iter().sum::<f64>() - 152.).abs() < 1e-4);
    }
}
