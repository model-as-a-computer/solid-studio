//! Shared build-volume eligibility and the physical orientation of a slice.
use super::{raster, TriMeshMm};

pub const SUPPORTED_TILTS: [f64; 3] = [35., 45., 0.];

/// One bit per Studio preset, in the same order used by the vat advisor.
pub fn supported_poses(
    points: impl Iterator<Item = [f64; 3]> + Clone,
    center: [f64; 3],
) -> [bool; 3] {
    SUPPORTED_TILTS.map(|tilt| fits_at_tilt(points.clone(), center, tilt))
}

pub(super) fn fits_envelope([x, y, z]: [f64; 3]) -> bool {
    x <= raster::BED_X && y <= raster::BED_Y && z <= raster::HEIGHT
}

// Both the cheap size check and the slicer must use the same X tilt and Z yaw.
fn tilt(tilt_deg: f64) -> impl Fn([f64; 3]) -> [f64; 3] {
    let rx = tilt_deg.to_radians();
    let rz = if tilt_deg.abs() > 1e-3 {
        (tilt_deg * 0.35).to_radians()
    } else {
        0.0
    };
    let (sx, cx) = rx.sin_cos();
    let (sz, cz) = rz.sin_cos();
    move |[x, y, z]| {
        let y1 = y * cx - z * sx;
        [x * cz - y1 * sz, x * sz + y1 * cz, y * sx + z * cx]
    }
}

/// Test only the available space. A fitting envelope says nothing about
/// supports, drainage or whether a slice can be approved.
pub fn fits_at_tilt(
    points: impl IntoIterator<Item = [f64; 3]>,
    center: [f64; 3],
    tilt_deg: f64,
) -> bool {
    if !(0.0..=85.0).contains(&tilt_deg) {
        return false;
    }
    let rotate = tilt(tilt_deg);
    let mut lo = [f64::INFINITY; 3];
    let mut hi = [f64::NEG_INFINITY; 3];
    for p in points {
        let v = rotate(std::array::from_fn(|i| p[i] - center[i]));
        if !v.iter().all(|x| x.is_finite()) {
            return false;
        }
        for i in 0..3 {
            lo[i] = lo[i].min(v[i]);
            hi[i] = hi[i].max(v[i]);
        }
    }
    let span = std::array::from_fn(|i| hi[i] - lo[i]);
    span.iter().all(|s| s.is_finite() && *s > 0.) && fits_envelope(span)
}

/// Center XY around the origin and seat the lowest vertex at z = 0.
pub(super) fn tilt_and_seat_triangles(
    mesh: &TriMeshMm,
    tilt_deg: f64,
) -> (Vec<[[f64; 3]; 3]>, [f64; 3], [f64; 3]) {
    let c = mesh.center_mm();
    let rotate = tilt(tilt_deg);

    let mut out = Vec::with_capacity(mesh.tris.len());
    let mut bmin = [f64::INFINITY; 3];
    let mut bmax = [f64::NEG_INFINITY; 3];

    for &[p0, p1, p2] in &mesh.tris {
        let mut tri = [[0.0_f64; 3]; 3];
        for (k, p) in [p0, p1, p2].iter().enumerate() {
            tri[k] = rotate(std::array::from_fn(|i| p[i] - c[i]));
            for ax in 0..3 {
                bmin[ax] = bmin[ax].min(tri[k][ax]);
                bmax[ax] = bmax[ax].max(tri[k][ax]);
            }
        }
        out.push(tri);
    }

    let shift_x = -0.5 * (bmin[0] + bmax[0]);
    let shift_y = -0.5 * (bmin[1] + bmax[1]);
    let shift_z = -bmin[2];
    for tri in &mut out {
        for v in tri {
            v[0] += shift_x;
            v[1] += shift_y;
            v[2] += shift_z;
        }
    }
    let final_min = [bmin[0] + shift_x, bmin[1] + shift_y, 0.0];
    let final_max = [bmax[0] + shift_x, bmax[1] + shift_y, bmax[2] + shift_z];
    (out, final_min, final_max)
}
