pub(super) fn make_sphere_triangles(r: f64) -> Vec<[[f64; 3]; 3]> {
    use std::f64::consts::PI;
    let point = |i: usize, j: usize| {
        if i == 0 {
            return [0., 0., -r];
        }
        if i == 16 {
            return [0., 0., r];
        }
        let lat = PI * (i as f64 / 16. - 0.5);
        let lon = PI * (j % 32) as f64 / 16.;
        [
            r * lat.cos() * lon.cos(),
            r * lat.cos() * lon.sin(),
            r * lat.sin(),
        ]
    };
    let mut tris = Vec::new();
    for i in 0..16 {
        for j in 0..32 {
            let a = point(i, j);
            let b = point(i, j + 1);
            let c = point(i + 1, j + 1);
            let d = point(i + 1, j);
            if i > 0 {
                tris.push([a, b, c]);
            }
            if i < 15 {
                tris.push([a, c, d]);
            }
        }
    }
    tris
}

/// Write a watertight box mesh centered at origin with dimensions `size`.
pub fn make_box_triangles(size: [f64; 3]) -> Vec<[[f64; 3]; 3]> {
    let hx = size[0] * 0.5;
    let hy = size[1] * 0.5;
    let hz = size[2] * 0.5;
    let v = [
        [-hx, -hy, -hz],
        [hx, -hy, -hz],
        [hx, hy, -hz],
        [-hx, hy, -hz],
        [-hx, -hy, hz],
        [hx, -hy, hz],
        [hx, hy, hz],
        [-hx, hy, hz],
    ];
    let idx = [
        [0, 2, 1],
        [0, 3, 2],
        [4, 5, 6],
        [4, 6, 7],
        [0, 1, 5],
        [0, 5, 4],
        [2, 3, 7],
        [2, 7, 6],
        [1, 2, 6],
        [1, 6, 5],
        [3, 0, 4],
        [3, 4, 7],
    ];
    idx.iter().map(|&[a, b, c]| [v[a], v[b], v[c]]).collect()
}

/// Write a watertight closed cylinder centered at origin along Z.
pub fn make_cylinder_triangles(radius: f64, height: f64, segs: usize) -> Vec<[[f64; 3]; 3]> {
    let n = segs.max(8);
    let hz = height * 0.5;
    let mut tris = Vec::with_capacity(n * 4);
    let top_c = [0.0, 0.0, hz];
    let bot_c = [0.0, 0.0, -hz];
    for i in 0..n {
        let a0 = (i as f64 / n as f64) * std::f64::consts::TAU;
        let a1 = (((i + 1) % n) as f64 / n as f64) * std::f64::consts::TAU;
        let b0 = [radius * a0.cos(), radius * a0.sin(), -hz];
        let b1 = [radius * a1.cos(), radius * a1.sin(), -hz];
        let t0 = [radius * a0.cos(), radius * a0.sin(), hz];
        let t1 = [radius * a1.cos(), radius * a1.sin(), hz];
        tris.push([bot_c, b1, b0]);
        tris.push([top_c, t0, t1]);
        tris.push([b0, b1, t1]);
        tris.push([b0, t1, t0]);
    }
    tris
}
