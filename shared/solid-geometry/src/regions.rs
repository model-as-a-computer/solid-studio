//! Material constraints in the same millimetre frame as the original mesh.
//! Avoid forbids additions, Grow forbids removals, Preserve forbids both.
//! A fixture constraint covers the whole picked oriented triangle, even
//! when another tessellation splits it into smaller triangles.
use super::{contains, dfm, Point, Region, Triangle, Zone};
use makepad_csg_cad as cad;
use makepad_csg_math::{dvec3, Vec3d};
use makepad_csg_mesh::{bvh::Bvh, validate_mesh, TriMesh};
use serde::Serialize;

fn vector(p: Point) -> Vec3d {
    dvec3(p[0] as f64, p[1] as f64, p[2] as f64)
}

/// Reconstruct a viewport pick on its source triangle in assembly mm.
/// A ray transformed back out of the renderer can land a few f32 ulps
/// above the plane. Persist the actual surface point, including on edges.
/// The replay tolerance is a limit on the correction, not a search radius
/// for arbitrary off-mesh notes. Prefer the nearest of overlapping faces.
pub fn surface_anchor(mesh: &[Triangle], pick: Point) -> Option<(usize, Point)> {
    let x = vector(pick);
    let mut best = None;
    let mut distance = f64::INFINITY;
    for (i, face) in mesh.iter().enumerate() {
        if !contains(face, pick) {
            continue;
        }
        let [a, b, c] = face.map(vector);
        let n = (b - a).cross(c - a);
        let plane = x - n * (n.dot(x - a) / n.dot(n));
        let edges = [(a, b), (b, c), (c, a)];
        let inside = edges.iter().all(|&(p, q)| n.dot((q - p).cross(plane - p)) >= 0.);
        let mut consider = |point: Vec3d| {
            let d = (point - x).length();
            let at = [point.x as f32, point.y as f32, point.z as f32];
            if d <= 0.001 && d < distance && contains(face, at) {
                best = Some((i, at));
                distance = d;
            }
        };
        if inside {
            consider(plane);
        } else {
            for (p, q) in edges {
                let e = q - p;
                consider(p + e * (e.dot(x - p) / e.dot(e)).clamp(0., 1.));
            }
        }
        if distance == 0. {
            break;
        }
    }
    best
}

#[derive(Serialize, Debug)]
pub struct Observation {
    pub kind: Region,
    pub anchor_mm: Point,
    pub radius_mm: f32,
    pub covered_fraction: Option<f64>,
    pub closest_addition_mm: Option<f64>,
    pub closest_removal_mm: Option<f64>,
}

pub(crate) fn anchors(mesh: &[Triangle], zones: &[Zone], at: usize) -> Result<(), String> {
    for z in zones.iter().filter(|z| z.from_step == at) {
        if !(0.01..=10000.).contains(&z.radius_mm)
            || !contains(&z.face, z.xyz)
            || !mesh.iter().any(|f| super::same_face(f, &z.face))
        {
            return Err("标注起点、半径或曲面与原始操作不符".into());
        }
    }
    Ok(())
}

fn area_coverage(mesh: &[Triangle], patch: Triangle, tolerance: f64) -> Result<f64, String> {
    let [p, q, r] = patch.map(vector);
    let n = (q - p).cross(r - p);
    let twice = n.length();
    if twice <= 1e-12 || !twice.is_finite() {
        return Err("冻结面已退化".into());
    }
    let normal = n / twice;
    let mut sum = 0.;
    for t in mesh {
        let tri = t.map(vector);
        if tri.iter().any(|&v| normal.dot(v - p).abs() > tolerance) {
            continue;
        }
        let target = (tri[1] - tri[0]).cross(tri[2] - tri[0]);
        if normal.dot(target) < target.length() * 0.999999 {
            continue;
        }
        let mut polygon = tri.to_vec();
        for (u, v) in [(p, q), (q, r), (r, p)] {
            if polygon.is_empty() {
                break;
            }
            let side = normal.cross(v - u);
            let mut a = *polygon.last().unwrap();
            let mut da = side.dot(a - u);
            let mut clipped = Vec::with_capacity(6);
            for b in polygon {
                let db = side.dot(b - u);
                if (da < 0.) != (db < 0.) {
                    clipped.push(a + (b - a) * (da / (da - db)));
                }
                if db >= 0. {
                    clipped.push(b)
                }
                a = b;
                da = db;
            }
            polygon = clipped;
        }
        for i in 2..polygon.len() {
            sum += normal.dot((polygon[i - 1] - polygon[0]).cross(polygon[i] - polygon[0]));
        }
    }
    let ratio = sum / twice;
    if !ratio.is_finite() || (1. - ratio).abs() > 1e-4 {
        return Err(format!(
            "冻结接口覆盖率 {:.4}% · 必须保留整面位置与法向",
            ratio * 100.
        ));
    }
    Ok(ratio)
}

fn solid(m: &TriMesh) -> Result<f64, String> {
    if m.triangles.is_empty() {
        return Ok(0.);
    }
    let test = validate_mesh(m);
    let vol = cad::signed_volume(m);
    if !test.is_closed || !test.is_manifold || !test.is_consistently_oriented || !vol.is_finite() || vol <= 0.
    {
        return Err("区域差集未形成可验证的封闭实体，未应用改形".into());
    }
    Ok(vol)
}

struct Delta {
    added: Option<Bvh>,
    removed: Option<Bvh>,
}
impl Delta {
    fn new(input: &[Triangle], output: &[Triangle]) -> Result<Self, String> {
        let a = dfm::indexed(input)?;
        let b = dfm::indexed(output)?;
        let before = solid(&a)?;
        let after = solid(&b)?;
        let additions = cad::difference(&b, &a);
        let removals = cad::difference(&a, &b);
        let gain = solid(&additions)?;
        let loss = solid(&removals)?;
        let eps = 1e-6 + before.max(after) * 1e-7;
        if (before + gain - after - loss).abs() > eps || gain > after + eps || loss > before + eps {
            return Err("区域差集与体积变化不一致，未应用改形".into());
        }
        Ok(Self {
            added: (gain > 0.).then(|| Bvh::build(&additions)),
            removed: (loss > 0.).then(|| Bvh::build(&removals)),
        })
    }
}

/// Use a signed distance so a zone entirely swallowed by new material
/// is detected just as reliably as a small boundary crossing.
pub fn inspect(
    input: &[Triangle],
    output: &[Triangle],
    zones: &[Zone],
    plane_tolerance_mm: f64,
) -> Result<Vec<Observation>, String> {
    if zones.is_empty() {
        return Ok(vec![]);
    }
    super::bounds(output)?;
    if !(0.0..=0.002).contains(&plane_tolerance_mm) {
        return Err("冻结面测量公差无效".into());
    }
    let diff = if zones
        .iter()
        .any(|z| matches!(z.kind, Region::Preserve | Region::Grow | Region::Avoid))
        && input != output
    {
        Some(Delta::new(input, output)?)
    } else {
        None
    };
    let mut out = vec![];
    for z in zones {
        if z.kind == Region::Note {
            continue;
        }
        if !(0.01..=10000.).contains(&z.radius_mm) || !contains(&z.face, z.xyz) {
            return Err("区域约束缺少有效锚点".into());
        }
        let at = vector(z.xyz);
        let plus = diff
            .as_ref()
            .and_then(|d| d.added.as_ref())
            .map(|m| m.signed_distance(at));
        let minus = diff
            .as_ref()
            .and_then(|d| d.removed.as_ref())
            .map(|m| m.signed_distance(at));
        let hits = |d: Option<f64>| d.is_some_and(|v| !v.is_finite() || v <= z.radius_mm as f64);
        if matches!(z.kind, Region::Preserve | Region::Avoid) && hits(plus)
            || matches!(z.kind, Region::Preserve | Region::Grow) && hits(minus)
        {
            return Err(format!(
                "改形会违反「{}」区域 · 半径 {:.3} mm，保留原几何",
                z.kind.label(),
                z.radius_mm
            ));
        }
        let coverage = if z.kind == Region::Interface {
            Some(area_coverage(output, z.face, plane_tolerance_mm)?)
        } else {
            None
        };
        out.push(Observation {
            kind: z.kind,
            anchor_mm: z.xyz,
            radius_mm: z.radius_mm,
            covered_fraction: coverage,
            closest_addition_mm: plus,
            closest_removal_mm: minus,
        });
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn surface_anchor_reconstructs_the_nearest_face_without_moving_misses() {
        let top = [[0., 0., 12.], [58., 0., 12.], [58., 32., 12.]];
        let second = top.map(|[x, y, _]| [x, y, 12.0005]);
        let click = [26.172485, 10.0831175, 12.000003];
        assert_eq!(surface_anchor(&[second, top], click), Some((1, [click[0], click[1], 12.])));
        let slope = [[0., 0., 0.], [3., 0., 3.], [0., 3., 0.]];
        let (_, at) = surface_anchor(&[slope], [1., 1., 1.0002]).unwrap();
        assert_eq!(at, [1.0001, 1., 1.0001]);
        assert_eq!(surface_anchor(&[top], [26., -0.0002, 12.]), Some((0, [26., 0., 12.])));
        for miss in [[26., -0.002, 12.], [26., 10., 12.002], [f32::NAN, 0., 12.]] {
            assert!(surface_anchor(&[top], miss).is_none());
        }
        assert!(surface_anchor(&[[[0.; 3]; 3]], [0.; 3]).is_none());
    }

    fn slab(height: f64) -> Vec<Triangle> {
        let m = cad::extrude(&[cad::Region::rect(30., 25.)], height, 0., false).unwrap();
        m.triangles
            .iter()
            .map(|t| {
                t.map(|i| {
                    let v = m.vertices[i as usize];
                    [v.x as f32, v.y as f32, v.z as f32]
                })
            })
            .collect()
    }
    fn surface(mesh: &[Triangle], height: f32, kind: Region) -> Zone {
        let face = *mesh
            .iter()
            .find(|t| t.iter().all(|p| (p[2] - height).abs() < 0.0001))
            .unwrap();
        let xyz = std::array::from_fn(|k| face.iter().map(|p| p[k]).sum::<f32>() / 3.);
        Zone {
            kind,
            from_step: 0,
            xyz,
            face,
            radius_mm: 0.3,
        }
    }
    #[test]
    fn zone_direction_and_locality_survive_retriangulation() {
        let a = slab(4.);
        let high = slab(6.);
        let low = slab(3.);
        for (kind, add, cut) in [
            (Region::Preserve, false, false),
            (Region::Avoid, false, true),
            (Region::Grow, true, false),
            (Region::Interface, false, false),
        ] {
            let top = surface(&a, 4., kind);
            let bottom = surface(&a, 0., kind);
            for (target, allowed) in [(&high, add), (&low, cut)] {
                let result = inspect(&a, target, std::slice::from_ref(&top), 0.0005);
                assert_eq!(result.is_ok(), allowed, "{kind:?} {result:?}");
                let b = inspect(&a, target, std::slice::from_ref(&bottom), 0.0005).unwrap();
                if kind == Region::Interface {
                    assert_eq!(b[0].covered_fraction, Some(1.));
                }
            }
        }
    }
    #[test]
    fn one_unchanged_point_cannot_certify_a_frozen_patch() {
        let a = slab(3.);
        let z = surface(&a, 3., Region::Interface);
        let [p, q, r] = z.face;
        let mut b: Vec<_> = a.iter().copied().filter(|v| *v != z.face).collect();
        b.push([p, q, z.xyz]);
        assert!(inspect(&a, &b, std::slice::from_ref(&z), 0.002).is_err());
        b.extend([[q, r, z.xyz], [r, p, z.xyz]]);
        inspect(&a, &b, std::slice::from_ref(&z), 0.002).unwrap();
        b.last_mut().unwrap().swap(0, 1);
        assert!(inspect(&a, &b, std::slice::from_ref(&z), 0.002).is_err());
    }
}
