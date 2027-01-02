//! Extract the motion described by an imported URDF without inferring
//! joints from filenames or converting its world coordinates a second time.
use super::*;
use solid_domain::{MotionCatalog, MotionJoint};

pub fn motion_joints(path: &Path) -> Result<MotionCatalog> {
    let mut out = MotionCatalog::default();
    if !path
        .extension()
        .is_some_and(|e| e.eq_ignore_ascii_case("urdf") || e.eq_ignore_ascii_case("xml"))
    {
        return Ok(out);
    }
    let Robot {
        link_order,
        link_visuals,
        joints,
        ..
    } = parse_robot(path)?;
    let (parents, frames) = world_frames(&link_order, &link_visuals, &joints)?;
    let names = visual_members(&link_order, &link_visuals);
    for j in &joints {
        if j.kind == "fixed" {
            continue;
        }
        let name = if j.name.is_empty() {
            format!("{} → {}", j.parent, j.child)
        } else {
            j.name.clone()
        };
        let limits = match j.kind.as_str() {
            "continuous" => Some((0., std::f64::consts::TAU)),
            "revolute" => j.limits,
            "prismatic" => j.limits.map(|(a, b)| (a * 1000., b * 1000.)),
            _ => None,
        };
        let tf = frames[&j.child];
        let mut axis: [f64; 3] = std::array::from_fn(|k| (0..3).map(|i| tf.0[k][i] * j.axis[i]).sum());
        let len = axis.iter().map(|v| v * v).sum::<f64>().sqrt();
        let mut members = Vec::new();
        for link in &link_order {
            let mut p = Some(link);
            while let Some(current) = p {
                if current == &j.child {
                    members.extend(names[link].iter().cloned());
                    break;
                }
                p = parents.get(current);
            }
        }
        // A coupled or underdetermined joint must be reviewed, even if the
        // static scene can still be displayed correctly.
        let limits = limits.filter(|(a, b)| a.is_finite() && b.is_finite() && *a <= 0. && *b >= 0. && a < b);
        if j.name.is_empty()
            || j.mimic.is_some()
            || joints.iter().filter(|other| other.name == name).count() != 1
            || len < 1e-10
            || !len.is_finite()
            || members.is_empty()
            || limits.is_none()
        {
            out.unresolved.push(name);
            continue;
        }
        axis = axis.map(|x| x / len);
        let (lower, upper) = limits.unwrap();
        out.available.push(MotionJoint {
            name,
            kind: j.kind.clone(),
            parent: j.parent.clone(),
            child: j.child.clone(),
            pivot_mm: tf.transform_point([0.; 3]).map(|x| x * 1000.),
            axis,
            lower,
            upper,
            members,
        });
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn axis_follows_parent_rotation_and_all_descendant_visuals() {
        let file = std::env::temp_dir().join(format!("motion-fk-{}.urdf", std::process::id()));
        let geom = "<visual><geometry><box size='0.03 0.04 0.01'/></geometry></visual>";
        let xml = format!(
            "<robot name='test'>
        <link name='base'>{geom}</link><link name='zero'/>
        <link name='arm'>{geom}{geom}</link><link name='finger'>{geom}</link>
        <joint name='root' type='fixed'><parent link='base'/><child link='zero'/>
        <origin xyz='0 .02 0' rpy='0 0 1.5707963267948966'/></joint>
        <joint name='turn' type='revolute'><parent link='zero'/><child link='arm'/>
        <axis xyz='2 0 0'/><origin xyz='.04 0 0'/><limit lower='-1.2' upper='.4'/></joint>
        <joint name='slide' type='prismatic'><parent link='arm'/><child link='finger'/>
        <axis xyz='0 0 1'/><limit lower='-.008' upper='.003'/></joint></robot>"
        );
        std::fs::write(&file, &xml).unwrap();
        let c = motion_joints(&file).unwrap();
        assert!(c.unresolved.is_empty());
        assert_eq!(c.available.len(), 2);
        let j = &c.available[0];
        assert_eq!(j.members, ["arm_v1", "arm_v2", "finger"]);
        assert!((j.pivot_mm[1] - 60.).abs() < 1e-9);
        assert!((j.axis[1] - 1.).abs() < 1e-9 && j.axis[0].abs() < 1e-9);
        assert_eq!(j.lower, -1.2);
        assert_eq!(c.available[1].lower, -8.);
        assert_eq!(c.available[1].upper, 3.);
        std::fs::write(&file, xml.replace("lower='-1.2'", "lower='1.1'")).unwrap();
        assert_eq!(motion_joints(&file).unwrap().unresolved, ["turn"]);
        let _ = std::fs::remove_file(file);
    }
}
