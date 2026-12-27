//! Directed adjustments on measured straight through bores and end planes.
//! All edits are in model coordinates. The same plan is replayed for the
//! preview, persisted design, analysis and final export.
use super::{bounds, close, dfm, dot, extrusion, normal, Point, Region, Triangle, Zone};
use serde::{Deserialize, Serialize};
use std::collections::HashSet;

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
                    Region::Interface => z.face.iter().any(|p| self.radius(*p) <= new + 0.002),
                    Region::Preserve | Region::Grow => self.radius(z.xyz) <= new + z.radius_mm,
                    _ => false,
                }) {
                    return Err("扩孔会触及冻结面或保护区".into());
                }
                let ring = |p: Point| (self.radius(p) - old).abs() <= 0.002;
                // Every edge of the through wall must face inwards, with no
                // unrelated vertices in the swept annulus. No boss edits.
                let mut wall = 0;
                for t in mesh.iter() {
                    if t.iter().all(|p| ring(*p)) {
                        let n = normal(t);
                        let mut radial = super::minus(t[0], self.center_mm);
                        radial[k] = 0.;
                        if dot(radial, n) >= 0. {
                            return Err("孔壁法向不符或孔被封闭".into());
                        }
                        wall += 1;
                    }
                }
                if wall < 24 {
                    return Err("没有足够的连续孔壁证据".into());
                }
                for p in mesh.iter_mut().flatten() {
                    if ring(*p) {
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
