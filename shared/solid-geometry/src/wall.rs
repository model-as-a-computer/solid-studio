//! Parametric thickness changes for extrusions and isolated planar panels.
//! Preserve real cross sections, features, reference planes and connectivity.
#[path = "panel.rs"]
mod panel;
use super::*;

#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "snake_case")]
pub enum Form {
    Plate,
    OpenPocket,
    BasePanel,
    CoverPanel,
}

impl Form {
    pub fn label(self) -> &'static str {
        match self {
            Self::Plate => "板厚",
            Self::OpenPocket => "开腔底壁",
            Self::BasePanel => "壳体底壁",
            Self::CoverPanel => "盖板顶壁",
        }
    }
    pub fn panel(self) -> bool {
        matches!(self, Self::BasePanel | Self::CoverPanel)
    }
}

fn zero(v: &usize) -> bool {
    *v == 0
}

#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct Recipe {
    pub thickness_mm: f32,
    pub ribs: u8,
    pub rib_height_mm: f32,
    pub rib_width_mm: f32,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct Measurement {
    pub recipe: Recipe,
    pub form: Form,
    pub original_sha256: String,
    pub finished_sha256: String,
    pub original_volume_mm3: f64,
    pub finished_volume_mm3: f64,
    pub before_mm: f32,
    pub after_mm: f32,
    pub wall_probe: Point,
    #[serde(default, skip_serializing_if = "zero")]
    pub panel_probes: usize,
    pub rib_centers: Vec<Point>,
    pub rib_length_mm: f32,
}

pub fn form(mesh: &[Triangle]) -> Result<Form, String> {
    let (lo, hi) = bounds(mesh)?;
    if section(mesh, lo, hi).is_err() {
        return panel::find(mesh, lo, hi).map(|p| p.form);
    }
    Ok(if hi[2] - lo[2] <= 6.001 {
        Form::Plate
    } else {
        Form::OpenPocket
    })
}

pub fn build(mesh: &[Triangle], recipe: Recipe) -> Result<(Vec<Triangle>, Measurement), String> {
    let t = recipe.thickness_mm as f64;
    let w = recipe.rib_width_mm as f64;
    let h = recipe.rib_height_mm as f64;
    let n = recipe.ribs;
    if !(0.5..=15.).contains(&t)
        || n > 2
        || (n == 0 && (w != 0. || h != 0.))
        || (n > 0 && (!(0.4..=0.6 * t + 1e-5).contains(&w) || !(0.5..=3. * t + 1e-5).contains(&h)))
    {
        return Err("壁厚或筋高、筋厚比例无效".into());
    }
    let (lo, hi) = bounds(mesh)?;
    let z0 = lo[2] as f64;
    let z1 = hi[2] as f64;
    let Ok(raw) = section(mesh, lo, hi) else {
        return panel::find(mesh, lo, hi)?.build(mesh, recipe);
    };
    let original = volume_mm3(mesh)?;
    let plate = z1 - z0 <= 6.001;
    if plate && n == 0 && (z1 - z0 - t).abs() < 0.0001 {
        return Err("当前厚度未改变".into());
    }
    let floor = z0 + t;
    let (mut result, footprint, form, mut expected) = if plate {
        let area = raw.area();
        (extrude(&raw, z0, floor, 0.)?, raw, Form::Plate, area * t)
    } else {
        if floor + h > z1 - 0.02 {
            return Err("筋高或底厚超过内腔".into());
        }
        let pocket = raw
            .offset(-t)
            .filter(|r| {
                r.area() > 0.01
                    && r.area() < raw.area()
                    && !r.loops().any(|l| cad::sketch::self_intersects(l))
            })
            .ok_or("壁厚使内腔自交或消失")?;
        let v = original - pocket.area() * (z1 - floor);
        let tool = extrude(&pocket, floor, z1 + 1., 0.)?;
        (
            cad::difference(&indexed(mesh)?, &tool),
            pocket,
            Form::OpenPocket,
            v,
        )
    };
    // Only straight longitudinal webs entirely inside the traced footprint.
    // Check the union volume too, so a rib cannot bridge a slot or a bore.
    let (a, b) = footprint.bounds();
    let long = usize::from(b[1] - a[1] > b[0] - a[0]);
    let across = 1 - long;
    let length = 0.82 * (b[long] - a[long]);
    let gap = (b[across] - a[across]) / (n + 1) as f64;
    let mut centers = vec![];
    for j in 1..=n {
        if gap <= w + 0.2 || length <= w {
            return Err("加强筋间距不足".into());
        }
        let mut p = [(a[0] + b[0]) * 0.5, (a[1] + b[1]) * 0.5];
        p[across] = a[across] + j as f64 * gap;
        let dims = if long == 0 { [length, w] } else { [w, length] };
        let region = Region::rect(dims[0], dims[1]).transformed(|q| [q[0] + p[0], q[1] + p[1]]);
        if !region.outer.iter().all(|q| footprint.contains(*q)) {
            return Err("加强筋超出底壁".into());
        }
        let web = extrude(&region, floor - 0.25 * t, floor + h, 0.)?;
        result = cad::union(&result, &web);
        expected += length * w * h;
        centers.push(probe(p, floor));
    }
    let out = triangles(&result);
    let volume = volume_mm3(&out)?;
    if (volume - expected).abs() > expected * 2e-5 + 1e-4 {
        return Err("成形体积不符，筋或内腔可能与原开口冲突".into());
    }
    let base = Bvh::build(&indexed(mesh)?);
    let formed = Bvh::build(&result);
    let (min, max) = bounds(&out)?;
    let mut floor_measurement = None;
    for u in [0.302, 0.708, 0.428, 0.21, 0.87] {
        for v in [0.223, 0.527, 0.813, 0.361, 0.645] {
            let p = [a[0] + (b[0] - a[0]) * u, a[1] + (b[1] - a[1]) * v];
            if !footprint.contains(p) {
                continue;
            }
            let x = z_intervals(&base, p, lo, hi);
            let y = z_intervals(&formed, p, min, max);
            if x.len() == 2 && y.len() == 2 && (y[1] - y[0] - t).abs() < 0.001 {
                floor_measurement = Some((probe(p, x[0]), (x[1] - x[0]) as f32, (y[1] - y[0]) as f32));
                break;
            }
        }
        if floor_measurement.is_some() {
            break;
        }
    }
    let (wall_probe, before_mm, after_mm) = floor_measurement.ok_or("缺少可复测的底壁")?;
    for center in &centers {
        let ys = z_intervals(&formed, xy(*center), min, max);
        if ys.len() != 2 || (ys[1] - floor - h).abs() > 0.001 {
            return Err("未测到连续的加强筋".into());
        }
    }
    let report = Measurement {
        recipe,
        form,
        original_sha256: digest(mesh),
        finished_sha256: digest(&out),
        original_volume_mm3: original,
        finished_volume_mm3: volume,
        before_mm,
        after_mm,
        wall_probe,
        panel_probes: 0,
        rib_centers: centers,
        rib_length_mm: if n == 0 { 0. } else { length as f32 },
    };
    Ok((out, report))
}

pub fn replay(mesh: &[Triangle], report: &Measurement) -> Result<Vec<Triangle>, String> {
    let (out, mut fresh) = build(mesh, report.recipe)?;
    if (fresh.original_volume_mm3 - report.original_volume_mm3).abs() > 0.001
        || (fresh.finished_volume_mm3 - report.finished_volume_mm3).abs() > 0.001
    {
        return Err("壁厚改动体积不匹配".into());
    }
    fresh.original_volume_mm3 = report.original_volume_mm3;
    fresh.finished_volume_mm3 = report.finished_volume_mm3;
    if &fresh != report {
        return Err("壁厚改动的几何、筋或复测值不匹配".into());
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn measured_plates_pockets_and_ribs_replay() {
        for height in [3., 12.] {
            let old = triangles(&extrude(&Region::rect(60., 26.), 1., height + 1., 0.).unwrap());
            for n in [0, 1, 2] {
                let r = Recipe {
                    thickness_mm: 2.,
                    ribs: n,
                    rib_height_mm: if n == 0 { 0. } else { 4. },
                    rib_width_mm: if n == 0 { 0. } else { 1.1 },
                };
                let (out, mut report) = build(&old, r).unwrap();
                if n == 0 && height < 6. {
                    assert!(build(
                        &old,
                        Recipe {
                            thickness_mm: height as f32,
                            ..r
                        }
                    )
                    .is_err());
                }
                assert_eq!(report.before_mm, height as f32);
                assert!((report.after_mm - 2.).abs() < 0.001);
                assert_eq!(report.rib_centers.len(), n as usize);
                assert_eq!(replay(&old, &report).unwrap(), out);
                report.after_mm += 1.;
                assert!(replay(&old, &report).is_err());
            }
        }
    }
}
