//! Shared axial tool-access screen. Use equal-area subtriangles so that
//! an exposed centroid cannot hide an occluded portion of a large face.
use super::*;

#[derive(Clone, Copy, Debug, Default)]
pub struct BlockedPatch {
    pub area_mm2: f64,
    pub center_mm: [f64; 3],
}

impl MeshBvh<'_> {
    /// Estimated surface area requiring side action, per mesh triangle.
    /// This is a screening calculation, not a certified absence of undercuts.
    pub fn pull_obstruction(&self, pull: [f64; 3]) -> Vec<BlockedPatch> {
        let mesh = self.mesh;
        let span = mesh.max_span_mm();
        let eps = (span * 1e-7).clamp(1e-7, 1e-3);
        let negative = scale3(pull, -1.);
        let limit = span * 2. + 1.;
        let scale = 24. / span.max(eps);
        mesh.tris
            .iter()
            .enumerate()
            .map(|(ti, &[a, b, c])| {
                let area = mesh.areas[ti];
                if area < 1e-10 {
                    return BlockedPatch::default();
                }
                let n = mesh.normals[ti];
                let cosine = dot3(n, pull);
                let div = (area.sqrt() * scale).ceil().clamp(2., 12.) as usize;
                let origin = add3(a, scale3(n, eps));
                let du = scale3(sub3(b, a), 1. / div as f64);
                let dv = scale3(sub3(c, a), 1. / div as f64);
                let mut sum = [0.; 3];
                let mut hits = 0;
                let mut sample = |u: f64, v: f64| {
                    let p = add3(origin, add3(scale3(du, u), scale3(dv, v)));
                    let blocked = |d| self.ray_any_hit(p, d, eps * 0.25, limit, ti);
                    let hit = if cosine > 1e-7 {
                        blocked(pull)
                    } else if cosine < -1e-7 {
                        blocked(negative)
                    } else {
                        blocked(pull) && blocked(negative)
                    };
                    if hit {
                        hits += 1;
                        sum = add3(sum, p);
                    }
                };
                for i in 0..div {
                    for j in 0..div - i {
                        sample(i as f64 + 1. / 3., j as f64 + 1. / 3.);
                        if i + j + 1 < div {
                            sample(i as f64 + 2. / 3., j as f64 + 2. / 3.);
                        }
                    }
                }
                if hits == 0 {
                    return BlockedPatch::default();
                }
                BlockedPatch {
                    area_mm2: area * hits as f64 / (div * div) as f64,
                    center_mm: sub3(scale3(sum, 1. / hits as f64), scale3(n, eps)),
                }
            })
            .collect()
    }
}

#[test]
fn partial_obstruction_off_the_triangle_centroid_is_area_weighted() {
    let mut tris = Vec::new();
    append_box_tris(&mut tris, [0.; 3], [120., 90., 2.]);
    let base = tris.len();
    append_box_tris(&mut tris, [0., 0., 10.], [30., 30., 12.]);
    let mesh = TriMeshMm::from_tris(tris).unwrap();
    let tree = MeshBvh::build(&mesh);
    let hits = tree.pull_obstruction([0., 0., 1.]);
    assert_eq!(hits.iter().filter(|h| h.area_mm2 > 0.).count(), 4);
    assert!((hits.iter().map(|h| h.area_mm2).sum::<f64>() - 1800.).abs() < 1e-6);
    let area = hits[..base].iter().map(|h| h.area_mm2).sum::<f64>();
    assert!((area - 900.).abs() < 1e-6, "{area}");
    assert!(hits[..base]
        .iter()
        .filter(|h| h.area_mm2 > 0.)
        .all(|h| h.center_mm[0] < 30. && h.center_mm[1] < 30.));
    assert!(tree
        .pull_obstruction([1., 0., 0.])
        .iter()
        .all(|h| h.area_mm2 == 0.));
}
