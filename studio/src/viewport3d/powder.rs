//! Powder-bed sections and laser geometry.

use super::*;

// Rasterise the live section into horizontal strips. Parity preserves holes.
// Sampling here is only for the viewport. The archive retains the whole mesh.
pub(super) fn sls_section_cap(
    tris: &[[[f32; 3]; 3]],
    y: f32,
    v: &mut Vec<f32>,
    idx: &mut Vec<u32>,
) {
    const RES: usize = 480;
    let dz = 2.2 / RES as f32;
    let mut rows = vec![Vec::new(); RES];
    let row = |z: f32| (((z + 1.1) / dz - 0.5).ceil().max(0.) as usize).min(RES);
    for t in tris {
        let mut edge = [[0.; 2]; 2];
        let mut n = 0;
        for j in 0..3 {
            let (mut a, mut b) = (t[j], t[(j + 1) % 3]);
            if a[1] > b[1] {
                std::mem::swap(&mut a, &mut b);
            }
            if y < a[1] || y >= b[1] {
                continue;
            }
            let f = (y - a[1]) / (b[1] - a[1]);
            edge[n] = [a[0] + f * (b[0] - a[0]), a[2] + f * (b[2] - a[2])];
            n += 1;
        }
        if n != 2 {
            continue;
        }
        let [mut a, mut b] = edge;
        if a[1] > b[1] {
            std::mem::swap(&mut a, &mut b);
        }
        for j in row(a[1])..row(b[1]) {
            let f = (-1.1 + (j as f32 + 0.5) * dz - a[1]) / (b[1] - a[1]);
            rows[j].push(a[0] + (b[0] - a[0]) * f);
        }
    }
    for (j, r) in rows.iter_mut().enumerate() {
        if r.len() % 2 != 0 {
            continue;
        }
        r.sort_unstable_by(f32::total_cmp);
        let z = -1.1 + j as f32 * dz;
        for p in r.chunks_exact(2) {
            push_xz_strip_dual(v, idx, [p[0], p[1]], [z, z + dz], y + 0.06, 1., 5.);
        }
    }
}

/// Pick a measured boundary segment. Empty layers have no beam.
pub(super) fn sls_section_hit(triangles: &[[[f32; 3]; 3]], y: f32) -> Option<[f32; 3]> {
    let mut longest = 0.;
    let mut point = None;
    for t in triangles {
        let mut first: Option<[f32; 2]> = None;
        for j in 0..3 {
            let (mut a, mut b) = (t[j], t[(j + 1) % 3]);
            if a[1] > b[1] {
                std::mem::swap(&mut a, &mut b);
            }
            if y < a[1] || y >= b[1] {
                continue;
            }
            let f = (y - a[1]) / (b[1] - a[1]);
            let x = a[0] + f * (b[0] - a[0]);
            let z = a[2] + f * (b[2] - a[2]);
            if let Some([x0, z0]) = first {
                let d = (x - x0).powi(2) + (z - z0).powi(2);
                if d > longest {
                    longest = d;
                    point = Some([(x + x0) / 2., y + 0.069, (z + z0) / 2.]);
                }
                break;
            }
            first = Some([x, z]);
        }
    }
    point
}

pub(super) fn build_sls_bed_mesh(y_sinter: f32, [a, b, c, d]: [f32; 4]) -> (Vec<f32>, Vec<u32>) {
    let mut v = Vec::new();
    let mut i = Vec::new();
    // Only the frame is schematic. Its inner edge and the powder surface
    // use the same transformation as the parts and plan view.
    let lip = 0.045;
    push_box_tagged(
        &mut v,
        &mut i,
        [a - lip, -0.12, c - lip],
        [b + lip, 0.05, d + lip],
        1.,
    );
    push_box_tagged(&mut v, &mut i, [a, 0.05, c], [b, 0.055, d], 2.);
    let top = (y_sinter - 0.015).max(0.06);
    push_box_tagged(
        &mut v,
        &mut i,
        [a - lip, top, c - lip],
        [b + lip, top + 0.04, c],
        3.,
    );
    push_box_tagged(&mut v, &mut i, [-0.26, 2.38, -0.26], [0.26, 2.66, 0.26], 1.);
    (v, i)
}

pub(super) fn build_sls_laser_mesh(spot: [f32; 3]) -> (Vec<f32>, Vec<u32>) {
    let mut v = Vec::new();
    let mut i = Vec::new();
    // Glowing turquoise CO2 sintering beam from overhead galvo (0, 2.38, 0) to powder scan spot
    let origin = [0.0f32, 2.38, 0.0];
    let dx = spot[0] - origin[0];
    let dy = spot[1] - origin[1];
    let dz = spot[2] - origin[2];
    let len = (dx * dx + dy * dy + dz * dz).sqrt().max(0.01);
    let dir = [dx / len, dy / len, dz / len];
    let up = if dir[0].abs() < 0.85 {
        [1.0, 0.0, 0.0]
    } else {
        [0.0, 0.0, 1.0]
    };
    let u = [
        dir[1] * up[2] - dir[2] * up[1],
        dir[2] * up[0] - dir[0] * up[2],
        dir[0] * up[1] - dir[1] * up[0],
    ];
    let ul = (u[0] * u[0] + u[1] * u[1] + u[2] * u[2]).sqrt().max(1e-4);
    let u = [u[0] / ul, u[1] / ul, u[2] / ul];
    let w = [
        dir[1] * u[2] - dir[2] * u[1],
        dir[2] * u[0] - dir[0] * u[2],
        dir[0] * u[1] - dir[1] * u[0],
    ];
    let sides = 8usize;
    let base = (v.len() / 8) as u32;
    for k in 0..sides {
        let ang = k as f32 * std::f32::consts::TAU / sides as f32;
        let (s, c) = ang.sin_cos();
        let n = [
            u[0] * c + w[0] * s,
            u[1] * c + w[1] * s,
            u[2] * c + w[2] * s,
        ];
        let r0 = 0.022;
        let r1 = 0.012;
        v.extend_from_slice(&[
            origin[0] + n[0] * r0,
            origin[1] + n[1] * r0,
            origin[2] + n[2] * r0,
            5.0,
            n[0],
            n[1],
            n[2],
            0.0,
        ]);
        v.extend_from_slice(&[
            spot[0] + n[0] * r1,
            spot[1] + n[1] * r1,
            spot[2] + n[2] * r1,
            5.0,
            n[0],
            n[1],
            n[2],
            0.0,
        ]);
    }
    for k in 0..sides as u32 {
        let kn = (k + 1) % sides as u32;
        let a = base + k * 2;
        let b = base + k * 2 + 1;
        let c = base + kn * 2;
        let d = base + kn * 2 + 1;
        i.extend_from_slice(&[a, c, d, a, d, b]);
    }
    // Bright turquoise sintering melt-pool ring on powder plane
    push_cylinder_y(
        &mut v,
        &mut i,
        spot[0],
        spot[2],
        spot[1],
        spot[1] + 0.02,
        0.09,
        0.06,
        14,
        5.0,
    );
    (v, i)
}
