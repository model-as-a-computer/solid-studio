//! Measured stepped bores and complete equally spaced patterns.
//! No catalogue or nominal fastener sizes enter the fit.
use super::*;
type V = [f64; 3];
fn diff(a: V, b: V) -> V {
    std::array::from_fn(|k| a[k] - b[k])
}
fn dot(a: V, b: V) -> f64 {
    (0..3).map(|i| a[i] * b[i]).sum()
}
fn norm(a: V) -> f64 {
    dot(a, a).sqrt()
}

#[derive(Serialize, Deserialize, Debug)]
pub struct Circle {
    pub member_faces: Vec<usize>,
    pub center_mm: V,
    pub pitch_diameter_mm: f64,
    pub bore_mm: f64,
    pub max_error_mm: f64,
}

#[derive(Serialize, Deserialize, Debug)]
pub struct Step {
    pub small_face: usize,
    pub large_face: usize,
    pub offset_mm: f64,
    pub gap_mm: f64,
}

pub fn steps(walls: &[Band]) -> Vec<Step> {
    let mut out = Vec::new();
    for a in walls.iter().filter(|a| a.bore) {
        for b in walls
            .iter()
            .filter(|b| b.bore && b.diameter_mm > a.diameter_mm + 0.05)
        {
            if dot(a.axis, b.axis).abs() < 0.99999 {
                continue;
            }
            let d = diff(a.center_mm, b.center_mm);
            let z = dot(d, a.axis);
            let gap_mm = z.abs() - (a.length_mm + b.length_mm) * 0.5;
            if gap_mm.abs() > 0.05 {
                continue;
            }
            let offset_mm = norm(diff(d, a.axis.map(|v| z * v)));
            if offset_mm <= 0.05 {
                out.push(Step {
                    small_face: a.first_face,
                    large_face: b.first_face,
                    offset_mm,
                    gap_mm,
                });
            }
        }
    }
    out
}
pub fn circles(walls: &[Band]) -> Vec<Circle> {
    let mut result = Vec::new();
    let mut done = BTreeSet::new();
    for first in walls.iter().filter(|a| a.bore) {
        if done.contains(&first.first_face) {
            continue;
        }
        let group = walls
            .iter()
            .filter(|b| {
                b.bore
                    && dot(first.axis, b.axis).abs() >= 0.99999
                    && (b.diameter_mm - first.diameter_mm).abs() <= 0.05
                    && (b.length_mm - first.length_mm).abs() <= 0.05
                    && dot(diff(b.center_mm, first.center_mm), first.axis).abs() <= 0.05
            })
            .collect::<Vec<_>>();
        if !(4..=128).contains(&group.len()) {
            continue;
        }
        let n = group.len() as f64;
        let center_mm: V =
            std::array::from_fn(|k| group.iter().map(|w| w.center_mm[k]).sum::<f64>() / n);
        let x = diff(first.center_mm, center_mm);
        let [a, b, c] = first.axis;
        let y = [
            b * x[2] - c * x[1],
            c * x[0] - a * x[2],
            a * x[1] - b * x[0],
        ];
        let radius = norm(x);
        let pitch = std::f64::consts::TAU / n;
        if 2. * radius * (pitch * 0.5).sin() <= first.diameter_mm {
            continue;
        }
        let mut slots = BTreeSet::new();
        let mut max_error_mm = 0f64;
        for w in &group {
            let d = diff(w.center_mm, center_mm);
            let i = ((dot(d, y).atan2(dot(d, x)) / pitch).round() as i32)
                .rem_euclid(group.len() as i32);
            let (s, c) = (pitch * i as f64).sin_cos();
            let ideal = std::array::from_fn(|k| c * x[k] + s * y[k]);
            max_error_mm = max_error_mm.max(norm(diff(d, ideal)));
            slots.insert(i);
        }
        if slots.len() == group.len() && max_error_mm <= 0.05 {
            let member_faces = group.iter().map(|a| a.first_face).collect::<Vec<_>>();
            done.extend(member_faces.iter().copied());
            result.push(Circle {
                member_faces,
                center_mm,
                pitch_diameter_mm: 2. * radius,
                bore_mm: group.iter().map(|a| a.diameter_mm).sum::<f64>() / n,
                max_error_mm,
            });
        }
    }
    result
}
