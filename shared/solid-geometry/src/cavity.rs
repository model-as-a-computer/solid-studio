//! Compare a reference with its actual cut surfaces. For a pocket, measure
//! depth from the former opening. For a shell, measure remaining material
//! across the floor and in two independent side-wall directions.
use super::*;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Probe {
    pub inner_surface_mm: [f64; 3],
    pub opposite_mm: [f64; 3],
    pub distance_mm: f64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Measurement {
    pub cut: String,
    pub requested_mm: f64,
    pub scale: f64,
    pub measured_part_mm: f64,
    pub removed_mm3: f64,
    pub floor: Probe,
    pub sides: Vec<Probe>,
}

fn coords(p: Vec3d) -> [f64; 3] {
    [p.x, p.y, p.z]
}

pub fn measure(
    before: &[Triangle],
    result: &[Triangle],
    shell: bool,
    requested: f64,
    scale: f64,
) -> Result<Measurement, String> {
    let removed = volume_mm3(before)? - volume_mm3(result)?;
    if removed <= 0.001 || !requested.is_finite() || !scale.is_finite() || requested <= 0. || scale <= 0. {
        return Err("No measurable material removed by the requested cut".into());
    }
    let reference = indexed(before)?;
    let mesh = indexed(result)?;
    let old = Bvh::build(&reference);
    let new = Bvh::build(&mesh);
    let mut floor = None;
    let mut sides = Vec::new();
    let mut first_normal = None;
    let expected = requested * scale;
    for (index, face) in mesh.triangles.iter().enumerate() {
        let [a, b, c] = face.map(|i| mesh.vertices[i as usize]);
        let n = (b - a).cross(c - a).normalize();
        let p = (a + b + c) / 3.;
        // A cut surface must face a newly created void. This also excludes
        // the old outside walls, including any pre-existing through holes.
        let near = p + n * 0.001;
        if !old.inside(near) || new.inside(near) {
            continue;
        }
        let horizontal = n.z.abs() >= 0.99999;
        if !horizontal && (!shell || n.z.abs() > 0.20 || sides.len() >= 2) {
            continue;
        }
        let skip = Some(index as u32);
        if horizontal && new.ray(near, n, 1e8, skip).is_some() {
            continue;
        }
        let direction = if shell { n * (-1.) } else { n };
        let hit = if shell {
            new.ray(p, direction, expected + 0.01, skip)
        } else {
            old.ray(p, direction, expected + 0.01, None)
        };
        let Some((distance, _)) = hit else { continue };
        if (distance - expected).abs() > 0.005 {
            continue;
        }
        let probe = Probe {
            inner_surface_mm: coords(p),
            opposite_mm: coords(p + direction * distance),
            distance_mm: distance,
        };
        if horizontal {
            floor = Some(probe);
        } else if first_normal.is_none_or(|u: Vec3d| u.dot(n).abs() < 0.8) {
            first_normal = Some(n);
            sides.push(probe);
        }
        if floor.is_some() && (!shell || sides.len() == 2) {
            break;
        }
    }
    let floor = floor.ok_or("No open cavity floor at the requested dimension")?;
    if shell && sides.len() != 2 {
        return Err("Could not confirm shell thickness in two side-wall directions".into());
    }
    Ok(Measurement {
        cut: if shell { "shell" } else { "coring" }.into(),
        requested_mm: requested,
        scale,
        measured_part_mm: floor.distance_mm / scale,
        removed_mm3: removed,
        floor,
        sides,
    })
}
