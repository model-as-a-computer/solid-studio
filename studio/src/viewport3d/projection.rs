//! Projection, ray casting and hit tests.

use super::*;

pub(super) fn mat4_translate(x: f32, y: f32, z: f32) -> Mat4f {
    Mat4f::translation(vec3(x, y, z))
}

pub(super) fn mat4_rot_x(rad: f32) -> Mat4f {
    let (s, c) = rad.sin_cos();
    Mat4f {
        v: [
            1.0, 0.0, 0.0, 0.0, 0.0, c, s, 0.0, 0.0, -s, c, 0.0, 0.0, 0.0, 0.0, 1.0,
        ],
    }
}

pub(super) fn mat4_rot_y(rad: f32) -> Mat4f {
    let (s, c) = rad.sin_cos();
    Mat4f {
        v: [
            c, 0.0, -s, 0.0, 0.0, 1.0, 0.0, 0.0, s, 0.0, c, 0.0, 0.0, 0.0, 0.0, 1.0,
        ],
    }
}

pub(super) fn mat4_mul(a: &Mat4f, b: &Mat4f) -> Mat4f {
    Mat4f::mul(a, b)
}

pub(super) fn vec3_len(v: [f32; 3]) -> f32 {
    (v[0] * v[0] + v[1] * v[1] + v[2] * v[2]).sqrt()
}

pub(super) fn cross3(a: [f32; 3], b: [f32; 3]) -> [f32; 3] {
    [
        a[1] * b[2] - a[2] * b[1],
        a[2] * b[0] - a[0] * b[2],
        a[0] * b[1] - a[1] * b[0],
    ]
}

pub(super) fn dot3(a: [f32; 3], b: [f32; 3]) -> f32 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

pub(super) fn mat4_mul_vec4(m: &Mat4f, v: [f32; 4]) -> [f32; 4] {
    let a = &m.v;
    [
        a[0] * v[0] + a[4] * v[1] + a[8] * v[2] + a[12] * v[3],
        a[1] * v[0] + a[5] * v[1] + a[9] * v[2] + a[13] * v[3],
        a[2] * v[0] + a[6] * v[1] + a[10] * v[2] + a[14] * v[3],
        a[3] * v[0] + a[7] * v[1] + a[11] * v[2] + a[15] * v[3],
    ]
}

pub(super) fn project_to_screen(
    world: [f32; 3],
    view: &Mat4f,
    proj: &Mat4f,
    rect: Rect,
) -> Option<(f32, f32, f32)> {
    let vp = mat4_mul_vec4(view, [world[0], world[1], world[2], 1.0]);
    let clip = mat4_mul_vec4(proj, vp);
    if clip[3].abs() < 1e-5 {
        return None;
    }
    let ndc_x = clip[0] / clip[3];
    let ndc_y = clip[1] / clip[3];
    let ndc_z = clip[2] / clip[3];
    if !(-1.3..=1.3).contains(&ndc_x) || !(-1.3..=1.3).contains(&ndc_y) {
        return None;
    }
    let sx = rect.pos.x as f32 + (0.5 + ndc_x * 0.5) * rect.size.x as f32;
    let sy = rect.pos.y as f32 + (0.5 - ndc_y * 0.5) * rect.size.y as f32;
    Some((sx, sy, ndc_z))
}

pub(super) fn screen_ray(
    abs: Vec2d,
    rect: Rect,
    view: &Mat4f,
    proj: &Mat4f,
) -> Option<([f32; 3], [f32; 3])> {
    let vp = Mat4f::mul(proj, view);
    let inv = vp.invert();
    let ndc_x = ((abs.x - rect.pos.x) / rect.size.x) as f32 * 2.0 - 1.0;
    let ndc_y = 1.0 - ((abs.y - rect.pos.y) / rect.size.y) as f32 * 2.0;
    let near = if proj.v[15] == 1. { 0. } else { -1. };
    let p_near = mat4_mul_vec4(&inv, [ndc_x, ndc_y, near, 1.0]);
    let p_far = mat4_mul_vec4(&inv, [ndc_x, ndc_y, 1.0, 1.0]);
    if p_near[3].abs() < 1e-6 || p_far[3].abs() < 1e-6 {
        return None;
    }
    let o = [
        p_near[0] / p_near[3],
        p_near[1] / p_near[3],
        p_near[2] / p_near[3],
    ];
    if proj.v[15] == 1. {
        // All orthographic rays are parallel. Taking the inverse rotation
        // column avoids subtracting two unprojected positions for each pixel.
        return Some((o, [-view.v[2], -view.v[6], -view.v[10]]));
    }
    let f = [
        p_far[0] / p_far[3],
        p_far[1] / p_far[3],
        p_far[2] / p_far[3],
    ];
    let d = [f[0] - o[0], f[1] - o[1], f[2] - o[2]];
    let len = vec3_len(d);
    if len < 1e-6 {
        return None;
    }
    Some((o, [d[0] / len, d[1] / len, d[2] / len]))
}

pub(super) fn ray_aabb(orig: [f32; 3], dir: [f32; 3], lo: [f32; 3], hi: [f32; 3]) -> Option<f32> {
    let mut tmin = 0.0f32;
    let mut tmax = f32::INFINITY;
    for a in 0..3 {
        if dir[a].abs() < 1e-7 {
            if orig[a] < lo[a] || orig[a] > hi[a] {
                return None;
            }
        } else {
            let inv_d = 1.0 / dir[a];
            let mut t0 = (lo[a] - orig[a]) * inv_d;
            let mut t1 = (hi[a] - orig[a]) * inv_d;
            if t0 > t1 {
                std::mem::swap(&mut t0, &mut t1);
            }
            tmin = tmin.max(t0);
            tmax = tmax.min(t1);
            if tmax < tmin {
                return None;
            }
        }
    }
    Some(tmin)
}

pub(super) fn ray_triangle(
    orig: [f32; 3],
    dir: [f32; 3],
    v0: [f32; 3],
    v1: [f32; 3],
    v2: [f32; 3],
) -> Option<f32> {
    let e1 = [v1[0] - v0[0], v1[1] - v0[1], v1[2] - v0[2]];
    let e2 = [v2[0] - v0[0], v2[1] - v0[1], v2[2] - v0[2]];
    let h = cross3(dir, e2);
    let a = dot3(e1, h);
    if a.abs() < 1e-7 {
        return None;
    }
    let f = 1.0 / a;
    let s = [orig[0] - v0[0], orig[1] - v0[1], orig[2] - v0[2]];
    let u = f * dot3(s, h);
    if !(0.0..=1.0).contains(&u) {
        return None;
    }
    let q = cross3(s, e1);
    let v = f * dot3(dir, q);
    if v < 0.0 || u + v > 1.0 {
        return None;
    }
    let t = f * dot3(e2, q);
    if t > 1e-4 {
        Some(t)
    } else {
        None
    }
}
