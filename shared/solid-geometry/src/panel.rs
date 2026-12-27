//! Resize a dominant planar wall of a tray or a vented lid. Move only
//! vertices shared with the selected interior face. Adjacent posts, ports,
//! clips and blind holes keep their remote faces and all original XY loops.
use super::*;
use std::collections::{BTreeMap, BTreeSet};
type Key = [u32; 3];

fn key(p: Point) -> Key {
    p.map(|x| if x == 0. { 0 } else { x.to_bits() })
}
fn center(t: &Triangle) -> [f64; 2] {
    std::array::from_fn(|k| t.iter().map(|p| p[k] as f64).sum::<f64>() / 3.)
}

pub(super) struct Panel {
    pub form: Form,
    outer: f32,
    inside: f32,
    limit: f32,
    area: f64,
    vertices: BTreeSet<Key>,
    probes: Vec<[f64; 2]>,
}

/// Use the nearest inner level and a single connected face covering at
/// least 35% of the XY envelope. Ambiguous double skins remain unchanged.
pub(super) fn find(mesh: &[Triangle], lo: Point, hi: Point) -> Result<Panel, String> {
    let mut levels = mesh.iter().flatten().map(|p| p[2]).collect::<Vec<_>>();
    levels.sort_by(f32::total_cmp);
    levels.dedup_by(|a, b| *a == *b);
    if levels.len() < 3
        || mesh.iter().any(|t| {
            let n = normal(t);
            n[2] != 0. && !t.iter().all(|p| p[2] == t[0][2])
        })
    {
        return Err("需要 Z 向等截面或带直壁的平底壳体".into());
    }
    let threshold = 0.35 * ((hi[0] - lo[0]) as f64) * ((hi[1] - lo[1]) as f64);
    let mut candidates = vec![];
    for form in [Form::BasePanel, Form::CoverPanel] {
        let sign = if form == Form::BasePanel {
            1.
        } else {
            levels.reverse();
            -1.
        };
        let (outer, inside, limit) = (levels[0], levels[1], levels[2]);
        let base = (inside - outer) * sign;
        if !(0.25..=15.).contains(&base) {
            continue;
        }
        let mut ext_area = 0.;
        let mut faces = BTreeSet::new();
        let mut edges = BTreeMap::new();
        let mut adj = vec![Vec::new(); mesh.len()];
        for (i, t) in mesh.iter().enumerate() {
            let n = normal(t)[2] * sign;
            if n < 0. && t[0][2] == outer {
                ext_area += -0.5 * n as f64;
            }
            if n <= 0. || t[0][2] != inside {
                continue;
            }
            faces.insert(i);
            for k in 0..3 {
                let a = key(t[k]);
                let b = key(t[(k + 1) % 3]);
                if let Some(prev) = edges.insert((a.min(b), a.max(b)), i) {
                    adj[i].push(prev);
                    adj[prev].push(i);
                }
            }
        }
        if ext_area < threshold {
            continue;
        }
        while let Some(seed) = faces.pop_first() {
            let mut stack = vec![seed];
            let mut area = 0.;
            let mut patch = vec![];
            while let Some(i) = stack.pop() {
                area += 0.5 * normal(&mesh[i])[2].abs() as f64;
                patch.push(i);
                for &j in &adj[i] {
                    if faces.remove(&j) {
                        stack.push(j);
                    }
                }
            }
            if area < threshold {
                continue;
            }
            patch.sort_by(|&a, &b| normal(&mesh[b])[2].abs().total_cmp(&normal(&mesh[a])[2].abs()));
            let probes = patch.iter().map(|&i| center(&mesh[i])).collect();
            let vertices = patch.iter().flat_map(|&i| mesh[i].map(key)).collect();
            candidates.push(Panel {
                form,
                outer,
                inside,
                limit,
                area,
                vertices,
                probes,
            });
        }
    }
    if candidates.len() != 1 {
        return Err("未找到唯一可调的主板内表面，请检查台阶与双层壳".into());
    }
    Ok(candidates.pop().unwrap())
}

impl Panel {
    pub fn build(self, mesh: &[Triangle], recipe: Recipe) -> Result<(Vec<Triangle>, Measurement), String> {
        if recipe.ribs != 0 {
            return Err("带凸台或卡扣的壳体不自动加筋".into());
        }
        let t = recipe.thickness_mm;
        if t >= (self.limit - self.outer).abs() - 0.02 {
            return Err("内壁会越过相邻特征".into());
        }
        let old = (self.inside - self.outer).abs();
        if (old - t).abs() < 0.0001 {
            return Err("当前厚度未改变".into());
        }
        let sign = if self.form == Form::BasePanel { 1. } else { -1. };
        let target = self.outer + sign * t;
        let original = volume_mm3(mesh)?;
        let mut out = mesh.to_vec();
        for (a, b) in mesh.iter().zip(&mut out) {
            for p in &mut *b {
                if self.vertices.contains(&key(*p)) {
                    p[2] = target;
                }
            }
            let (u, v) = (normal(a), normal(b));
            if dot(u, v) <= 0. || dot(u, v) < 0.99999 * (dot(u, u) * dot(v, v)).sqrt() {
                return Err("调整会翻转、折叠或倾斜相邻特征".into());
            }
        }
        let (lo, hi) = bounds(mesh)?;
        if bounds(&out)? != (lo, hi) {
            return Err("壳体外包络发生变化".into());
        }
        let volume = volume_mm3(&out)?;
        let expected = original + self.area * (t - old) as f64;
        if (volume - expected).abs() > expected.abs() * 0.00001 + 0.0001 {
            return Err("壁厚调整前后体积与内表面面积不符".into());
        }
        let before = Bvh::build(&indexed(mesh)?);
        let after = Bvh::build(&indexed(&out)?);
        let mut checked = 0;
        let mut point = None;
        for p in self.probes {
            for (solid, mm) in [(&before, old), (&after, t)] {
                let z = z_intervals(solid, p, lo, hi);
                let pair = if sign > 0. {
                    z.get(..2)
                } else {
                    z.get(z.len().saturating_sub(2)..)
                };
                let Some(&[a, b]) = pair else {
                    return Err("壳体内壁探针未穿过实体".into());
                };
                if z.len() % 2 != 0
                    || ((if sign > 0. { a } else { b }) - self.outer as f64).abs() > 0.0001
                    || (b - a - mm as f64).abs() > 0.0001
                {
                    return Err("主壁厚度复测不一致".into());
                }
            }
            point.get_or_insert(probe(p, self.outer as f64));
            checked += 1;
        }
        let report = Measurement {
            recipe,
            form: self.form,
            original_sha256: digest(mesh),
            finished_sha256: digest(&out),
            original_volume_mm3: original,
            finished_volume_mm3: volume,
            before_mm: old,
            after_mm: t,
            wall_probe: point.ok_or("缺少实体探针")?,
            rib_centers: Vec::new(),
            rib_length_mm: 0.,
            panel_probes: checked,
        };
        Ok((out, report))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn changing_one_inner_face_keeps_external_faces_holes_and_clips() {
        let blank = extrude(&Region::rect(90., 60.), 0., 20., 0.).unwrap();
        let cavity = extrude(&Region::rect(86., 56.), 2., 21., 0.).unwrap();
        let tray = cad::difference(&blank, &cavity);
        let post = Region::rect(6., 6.).transformed(|p| [p[0] + 27., p[1] + 12.]);
        let standoff = extrude(&post, 1., 8., 0.).unwrap();
        let post_hole = Region::rect(2., 2.).transformed(|p| [p[0] + 27., p[1] + 12.]);
        let hole = extrude(&post_hole, 2., 10., 0.).unwrap();
        let tray = cad::difference(&cad::union(&tray, &standoff), &hole);
        let mut mesh = triangles(&tray);
        for side in [Form::BasePanel, Form::CoverPanel] {
            if side == Form::CoverPanel {
                for t in &mut mesh {
                    for p in &mut *t {
                        p[2] = 20. - p[2];
                    }
                    t.swap(1, 2);
                }
            }
            assert_eq!(form(&mesh).unwrap(), side);
            let recipe = Recipe {
                thickness_mm: 2.7,
                ribs: 0,
                rib_width_mm: 0.,
                rib_height_mm: 0.,
            };
            let (out, measurement) = build(&mesh, recipe).unwrap();
            assert_eq!(measurement.form, side);
            assert_eq!(measurement.before_mm, 2.);
            assert_eq!(measurement.after_mm, 2.7);
            assert!(measurement.panel_probes >= 2);
            assert_eq!(out.len(), mesh.len());
            assert!(
                (measurement.finished_volume_mm3 - measurement.original_volume_mm3 - (86. * 56. - 36.) * 0.7)
                    .abs()
                    < 0.01
            );
            for (a, b) in mesh.iter().flatten().zip(out.iter().flatten()) {
                assert_eq!(a[..2], b[..2]);
                if (a[0] - 27.).abs() < 2. && (a[1] - 12.).abs() < 2. || [0., 8., 12., 20.].contains(&a[2]) {
                    assert_eq!(a, b, "post, blind-hole end and external faces must be unchanged");
                }
            }
            assert_eq!(replay(&mesh, &measurement).unwrap(), out);
            let mut stale = measurement;
            stale.panel_probes -= 1;
            assert!(replay(&mesh, &stale).is_err());
            assert!(build(
                &mesh,
                Recipe {
                    thickness_mm: 8.1,
                    ..recipe
                }
            )
            .is_err());
            assert!(build(
                &mesh,
                Recipe {
                    thickness_mm: 2.,
                    ..recipe
                }
            )
            .is_err());
        }
    }
}
