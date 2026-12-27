//! Directed adjustments on measured straight through bores and end planes.
//! All edits are in model coordinates. The same plan is replayed for the
//! preview, persisted design, analysis and final export.
use super::{bounds, close, dfm, dot, extrusion, normal, Point, Region, Triangle, Zone};
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};

type RimPoint = [u32; 2];

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "snake_case")]
pub enum Kind {
    Bore,
    Insert,
    End { positive: bool },
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct Rule {
    pub key: String,
    pub kind: Kind,
    pub axis: usize,
    pub center_mm: Point,
    /// For a plane this is the signed coordinate, for a hole the diameter.
    pub before_mm: f32,
    pub after_mm: f32,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct Plan {
    pub process: String,
    pub input_sha256: String,
    pub output_sha256: String,
    pub rules: Vec<Rule>,
}

impl Rule {
    fn radius(&self, p: Point) -> f32 {
        let u = (self.axis + 1) % 3;
        let v = (u + 1) % 3;
        (p[u] - self.center_mm[u]).hypot(p[v] - self.center_mm[v])
    }

    fn rim_key(&self, p: Point) -> RimPoint {
        [1, 2].map(|offset| {
            let c = p[(self.axis + offset) % 3];
            if c == 0. {
                0
            } else {
                c.to_bits()
            }
        })
    }

    // Closest projected distance from the bore axis to any point in a
    // triangle, including side walls whose projection is a line segment.
    fn distance_to_face(&self, face: &Triangle) -> f64 {
        let pts = face.map(|p| {
            [1, 2].map(|offset| {
                let k = (self.axis + offset) % 3;
                p[k] as f64 - self.center_mm[k] as f64
            })
        });
        let mut d = f64::INFINITY;
        let mut signs = [false; 2];
        for i in 0..3 {
            let [x, y] = pts[i];
            let [u, v] = pts[(i + 1) % 3];
            let (dx, dy) = (u - x, v - y);
            let side = x * v - y * u;
            if side > 0. {
                signs[0] = true;
            } else if side < 0. {
                signs[1] = true;
            }
            let len = dx * dx + dy * dy;
            let t = if len == 0. {
                0.
            } else {
                (-(x * dx + y * dy) / len).clamp(0., 1.)
            };
            d = d.min((x + t * dx).hypot(y + t * dy));
        }
        if signs[0] != signs[1] {
            0.
        } else {
            d
        }
    }

    fn bore_rim(
        &self,
        mesh: &[Triangle],
        low: f32,
        high: f32,
        old: f32,
        new: f32,
    ) -> Result<HashSet<RimPoint>, String> {
        let mut lower = HashMap::new();
        let mut upper = HashMap::new();
        let k = self.axis;
        for t in mesh {
            if super::coplanar(t, k, low) || super::coplanar(t, k, high) {
                continue;
            }
            if !t.iter().all(|&p| (self.radius(p) - old).abs() <= 0.002) {
                if self.distance_to_face(t) <= new as f64 + 0.002 {
                    return Err("扩孔范围内存在其它孔壁或边界".into());
                }
                continue;
            }
            let mut radial = super::minus(t[0], self.center_mm);
            radial[k] = 0.;
            if dot(radial, normal(t)) >= 0. {
                return Err("孔壁法向不符或孔被封闭".into());
            }
            for i in 0..3 {
                let (a, b) = (t[i], t[(i + 1) % 3]);
                if !close(a[k], b[k]) {
                    continue;
                }
                // The upper loop has the opposite winding. Both rims must
                // describe precisely the same straight, continuous bore.
                let (u, v) = (self.rim_key(a), self.rim_key(b));
                let prior = if close(a[k], low) {
                    lower.insert(u, v)
                } else {
                    upper.insert(v, u)
                };
                if prior.is_some() || u == v {
                    return Err("孔壁环路不唯一".into());
                }
            }
        }
        if lower.len() < 12 || upper != lower {
            return Err("没有足够的连续孔壁证据".into());
        }
        let start = *lower.keys().next().ok_or("孔壁环路为空")?;
        let mut rim = HashSet::new();
        let mut p = start;
        while rim.insert(p) {
            p = *lower.get(&p).ok_or("孔壁环路不闭合")?;
        }
        if p != start || rim.len() != lower.len() {
            return Err("孔壁环路不唯一".into());
        }
        Ok(rim)
    }

    fn change(&self, mesh: &mut [Triangle], zones: &[Zone]) -> Result<(), String> {
        if self.axis >= 3
            || self.center_mm.iter().any(|x| !x.is_finite())
            || !self.before_mm.is_finite()
            || !self.after_mm.is_finite()
        {
            return Err("无效的基准坐标".into());
        }
        let k = self.axis;
        let (lo, hi) = bounds(mesh)?;
        if !extrusion(mesh, k, lo[k], hi[k]) {
            return Err("公差修正仅支持完整的直通孔或直挤出端面".into());
        }
        let mut count = 0;
        match self.kind {
            Kind::End { positive } => {
                let d = (self.before_mm - self.after_mm) * if positive { 1. } else { -1. };
                if !close(self.before_mm, if positive { hi[k] } else { lo[k] })
                    || !(0.0005..=1.5).contains(&d)
                    || hi[k] - lo[k] - d < 0.05
                {
                    return Err("单边让位不符合原始平面或会越过对侧".into());
                }
                for z in zones {
                    let touches = z.face.iter().any(|p| close(p[k], self.before_mm));
                    if z.kind == Region::Interface && touches
                        || matches!(z.kind, Region::Preserve | Region::Grow)
                            && (z.xyz[k] - self.before_mm).abs() <= d + z.radius_mm
                    {
                        return Err("让位会移动冻结面或保护区".into());
                    }
                }
                for p in mesh.iter_mut().flatten() {
                    if close(p[k], self.before_mm) {
                        p[k] = self.after_mm;
                        count += 1;
                    }
                }
            }
            Kind::Bore | Kind::Insert => {
                let old = self.before_mm / 2.;
                let new = self.after_mm / 2.;
                if !(0.85..=180.).contains(&old) || !(0.001..=1.1).contains(&(new - old)) {
                    return Err("孔径补偿已超出支持范围".into());
                }
                if zones.iter().any(|z| match z.kind {
                    Region::Interface => self.distance_to_face(&z.face) <= new as f64 + 0.002,
                    Region::Preserve | Region::Grow => self.radius(z.xyz) <= new + z.radius_mm,
                    _ => false,
                }) {
                    return Err("扩孔会触及冻结面或保护区".into());
                }
                let rim = self.bore_rim(mesh, lo[k], hi[k], old, new)?;
                for p in mesh.iter_mut().flatten() {
                    if rim.contains(&self.rim_key(*p)) {
                        let scale = new / self.radius(*p);
                        for (j, x) in p.iter_mut().enumerate() {
                            if j != k {
                                *x = self.center_mm[j] + (*x - self.center_mm[j]) * scale;
                            }
                        }
                        count += 1;
                    } else if self.radius(*p) <= new + 0.002 {
                        return Err("扩孔范围内存在其它特征".into());
                    }
                }
            }
        }
        if count == 0 {
            return Err("没有找到可移动的基准顶点".into());
        }
        Ok(())
    }
}

pub fn prepare(
    input: &[Triangle],
    process: &str,
    rules: &[Rule],
    zones: &[Zone],
) -> Result<(Vec<Triangle>, Plan), String> {
    if rules.is_empty() {
        return Err("当前零件没有待应用的补偿".into());
    }
    let mut seen = HashSet::new();
    let mut mesh = input.to_vec();
    for rule in rules {
        if !seen.insert(&rule.key) {
            return Err("重复的公差规则".into());
        }
        rule.change(&mut mesh, zones)?;
    }
    // On straight extrusions an orientation-preserving cap triangulation
    // with fixed outer boundary cannot silently cross another edge.
    if !super::edges_closed(&mesh)
        || mesh
            .iter()
            .zip(input)
            .any(|(t, src)| dot(normal(t), normal(src)) <= 0.)
        || dfm::volume_mm3(&mesh)? >= dfm::volume_mm3(input)?
    {
        return Err("修正引起翻面、干涉或未实际去料，未应用".into());
    }
    let plan = Plan {
        process: process.into(),
        input_sha256: dfm::digest(input),
        output_sha256: dfm::digest(&mesh),
        rules: rules.to_vec(),
    };
    Ok((mesh, plan))
}

pub fn replay(input: &[Triangle], p: &Plan, zones: &[Zone]) -> Result<Vec<Triangle>, String> {
    let (mesh, measured) = prepare(input, &p.process, &p.rules, zones)?;
    if measured != *p {
        return Err("基准补偿与当前实体不匹配，请重新确认".into());
    }
    Ok(mesh)
}

#[cfg(test)]
mod tests {
    use super::*;
    use makepad_csg_cad::{extrude, Region as Outline};

    fn plate(w: f64) -> Vec<Triangle> {
        let mut outline = Outline::rect(w, 20.);
        outline.holes.push(
            (0..48)
                .map(|i| {
                    let t = -(i as f64) * std::f64::consts::TAU / 48.;
                    [3. * t.cos(), 3. * t.sin()]
                })
                .collect(),
        );
        let m = extrude(&[outline], 5., 0., false).unwrap();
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
    #[test]
    fn only_continuous_bore_is_moved_and_wall_or_frozen_edge_blocks_it() {
        let rule = Rule {
            key: "hole".into(),
            kind: Kind::Bore,
            axis: 2,
            center_mm: [0.; 3],
            before_mm: 6.,
            after_mm: 6.4,
        };
        let plate_wide = plate(12.);
        let apply = |part: &[Triangle], zones: &[Zone]| {
            prepare(part, "fdm", std::slice::from_ref(&rule), zones)
        };
        let (made, plan) = apply(&plate_wide, &[]).unwrap();
        assert_eq!(replay(&plate_wide, &plan, &[]).unwrap(), made);
        for (&p, &q) in plate_wide.iter().flatten().zip(made.iter().flatten()) {
            if rule.radius(p) > 3.01 {
                assert_eq!(p, q);
            } else {
                assert!((rule.radius(q) - 3.2).abs() < 0.0001);
            }
        }
        // The nearest points lie in the middle of edges. All endpoints
        // lie outside the enlarged bore.
        assert!(apply(&plate(6.2), &[]).unwrap_err().contains("边界"));
        let zone = Zone {
            from_step: 0,
            kind: Region::Interface,
            xyz: [3.1, 0., 0.],
            radius_mm: 0.,
            face: [[3.1, -8., 0.], [3.1, 8., 0.], [5., 8., 0.]],
        };
        assert!(apply(&plate_wide, &[zone]).unwrap_err().contains("冻结"));
    }
}
