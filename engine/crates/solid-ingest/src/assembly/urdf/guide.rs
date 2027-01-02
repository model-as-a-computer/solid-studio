//! Dependency order shared by the Studio A4 viewer and the published guide.
//! A URDF joint is an instruction to check a frame and its kinematic pair.
//! It does not specify tooling, feasible insertion, torque or heat-set order.
use super::{parse_robot, world_frames};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

#[derive(Default, Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Plan {
    pub from_urdf: bool,
    pub operations: Vec<Vec<Entry>>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Entry {
    pub link: String,
    pub members: Vec<String>,
    pub depth: usize,
    pub parent_operation: Option<usize>,
    pub joint: Option<Joint>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Joint {
    pub name: String,
    pub kind: String,
    pub parent: String,
    pub parent_members: Vec<String>,
    pub pivot_mm: [f64; 3],
    pub relative_mm: [f64; 3],
    pub relative_rpy_deg: [f64; 3],
    pub axis_world: Option<[f64; 3]>,
    pub travel: Option<[f64; 2]>,
    pub units: String,
    pub coupled: bool,
}

impl Plan {
    /// Group independent joints with the same operation on one A4 sheet
    /// (up to three pairs of context and detail views). A lower depth is
    /// always inspected first. Frame-only links remain in the sequence.
    pub fn read(path: &Path, ids: impl IntoIterator<Item = String>) -> Result<Self, String> {
        let mut members = BTreeSet::new();
        for id in ids {
            if id.trim().is_empty() || !members.insert(id) {
                return Err("Invalid or duplicate guide member".into());
            }
        }
        if members.is_empty() {
            return Err("Empty guide".into());
        }
        if !path
            .extension()
            .is_some_and(|ext| ext.eq_ignore_ascii_case("urdf") || ext.eq_ignore_ascii_case("xml"))
        {
            // CAD files without declared kinematics get a stable part index.
            // Avoid implying that file order is a physical assembly sequence.
            let operations = members
                .into_iter()
                .map(|id| {
                    vec![Entry {
                        link: id.clone(),
                        members: vec![id],
                        depth: 0,
                        parent_operation: None,
                        joint: None,
                    }]
                })
                .collect();
            return Ok(Self {
                from_urdf: false,
                operations,
            });
        }
        let robot = parse_robot(path).map_err(|e| e.to_string())?;
        let (parents, frames) =
            world_frames(&robot.link_order, &robot.link_visuals, &robot.joints).map_err(|e| e.to_string())?;
        let names = super::visual_members(&robot.link_order, &robot.link_visuals);
        let visuals = |link: &str| names[link].clone();
        let mut groups = BTreeMap::<(usize, String, bool, usize), Vec<Entry>>::new();
        for name in &robot.link_order {
            let parts = visuals(name);
            for part in &parts {
                if !members.remove(part) {
                    return Err(format!("Guide missing visual {part}"));
                }
            }
            let mut depth = 0;
            let mut node = name;
            while let Some(parent) = parents.get(node) {
                depth += 1;
                if depth >= robot.link_order.len() {
                    return Err("Joint cycle in assembly guide".into());
                }
                node = parent;
            }
            let mut kind = String::new();
            let joint = robot.joints.iter().find(|j| j.child == *name).map(|j| {
                kind = j.kind.clone();
                let tf = frames[name];
                let axis: [f64; 3] = std::array::from_fn(|k| (0..3).map(|i| tf.0[k][i] * j.axis[i]).sum());
                let length = axis.iter().map(|x| x * x).sum::<f64>().sqrt();
                let axis_world = (length > 1e-10
                    && length.is_finite()
                    && matches!(kind.as_str(), "continuous" | "revolute" | "prismatic"))
                .then(|| axis.map(|x| x / length));
                let (units, travel) = match kind.as_str() {
                    "prismatic" => ("mm", j.limits.map(|(a, b)| [1000. * a, 1000. * b])),
                    "revolute" => ("deg", j.limits.map(|(a, b)| [a.to_degrees(), b.to_degrees()])),
                    "continuous" => ("continuous", None),
                    _ => ("", None),
                };
                Joint {
                    name: j.name.clone(),
                    kind: kind.clone(),
                    parent: j.parent.clone(),
                    parent_members: visuals(&j.parent),
                    pivot_mm: tf.transform_point([0.; 3]).map(|x| 1000. * x),
                    relative_mm: j.origin_xyz.map(|x| 1000. * x),
                    relative_rpy_deg: j.origin_rpy.map(f64::to_degrees),
                    axis_world,
                    travel: travel.filter(|[a, b]| a.is_finite() && b.is_finite() && a < b),
                    units: units.into(),
                    coupled: j.mimic.is_some(),
                }
            });
            let children = robot.joints.iter().filter(|j| j.parent == *name).count();
            groups
                .entry((depth, kind, parts.is_empty(), children))
                .or_default()
                .push(Entry {
                    link: name.clone(),
                    members: parts,
                    depth,
                    joint,
                    parent_operation: None,
                });
        }
        if !members.is_empty() {
            return Err("Guide member has no matching URDF visual".into());
        }
        let mut numbers = BTreeMap::new();
        let mut operations = Vec::new();
        for mut entries in groups.into_values() {
            let mut remaining = entries.len().div_ceil(3);
            while remaining > 0 {
                let n = entries.len().div_ceil(remaining);
                let mut page = entries.drain(..n).collect::<Vec<_>>();
                for entry in &mut page {
                    if let Some(j) = &entry.joint {
                        entry.parent_operation =
                            Some(*numbers.get(&j.parent).ok_or("Missing parent operation")?);
                    }
                    numbers.insert(entry.link.clone(), operations.len() + 1);
                }
                remaining -= 1;
                operations.push(page);
            }
        }
        Ok(Self {
            from_urdf: true,
            operations,
        })
    }
    pub fn locate(&self, id: &str) -> Option<(usize, &Entry)> {
        self.operations.iter().enumerate().find_map(|(i, entries)| {
            entries
                .iter()
                .find(|e| e.members.iter().any(|m| m == id))
                .map(|e| (i + 1, e))
        })
    }
    pub fn ordered_members(&self) -> impl Iterator<Item = &String> {
        self.operations.iter().flatten().flat_map(|e| e.members.iter())
    }
    pub fn digest(&self) -> Result<String, String> {
        let data = serde_json::to_vec(self).map_err(|e| e.to_string())?;
        Ok(format!("{:x}", Sha256::digest(&data)))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn order_preserves_fixed_frames_siblings_and_multi_visual_members() {
        let file = std::env::temp_dir().join(format!("guide-nesting-{}.urdf", std::process::id()));
        let body = "<visual><geometry><box size='0.02 0.03 0.01'/></geometry></visual>";
        let source = format!(
            r#"<robot name="tool">
        <link name="bit">{body}{body}</link>
        <link name="fixture"/>
        <link name="collet">{body}</link>
        <link name="base">{body}</link>
        <joint name="rotation" type="revolute"><parent link="fixture"/><child link="bit"/>
            <origin xyz="0.02 0 0"/><axis xyz="1 0 0"/><limit lower="-0.5" upper="1.5"/>
        </joint>
        <joint name="feed" type="prismatic"><parent link="fixture"/><child link="collet"/>
            <axis xyz="1 0 0"/><limit lower="0" upper="0.138"/>
        </joint>
        <joint name="fixture-pin" type="fixed"><parent link="base"/><child link="fixture"/>
            <origin xyz="0 0 0.1" rpy="0 0 1.5707963267948966"/>
        </joint></robot>"#
        );
        std::fs::write(&file, source).unwrap();
        let parts = ["collet", "bit_v1", "base", "bit_v2"].map(String::from);
        let plan = Plan::read(&file, parts.clone()).unwrap();
        assert!(Plan::read(&file, parts[..3].to_vec()).is_err());
        std::fs::remove_file(&file).unwrap();
        assert!(plan.from_urdf);
        assert_eq!(plan.operations.len(), 4);
        assert_eq!(plan.locate("base").unwrap().0, 1);
        assert!(plan.operations[1][0].members.is_empty());
        let (i, child) = plan.locate("bit_v2").unwrap();
        assert_eq!(i, plan.locate("bit_v1").unwrap().0);
        assert_eq!(child.parent_operation, Some(2));
        let joint = child.joint.as_ref().unwrap();
        assert_eq!(joint.name, "rotation");
        assert_eq!(joint.parent, "fixture");
        assert!(joint.parent_members.is_empty());
        assert_eq!(joint.units, "deg");
        assert!((joint.pivot_mm[1] - 20.).abs() < 1e-6);
        assert!((joint.pivot_mm[2] - 100.).abs() < 1e-6);
        assert!((joint.axis_world.unwrap()[1] - 1.).abs() < 1e-6);
        let feed = plan.locate("collet").unwrap().1.joint.as_ref().unwrap();
        assert_eq!(feed.travel, Some([0., 138.]));
        assert_eq!(feed.units, "mm");
        let readback: Plan = serde_json::from_slice(&serde_json::to_vec(&plan).unwrap()).unwrap();
        assert_eq!(readback, plan);
    }

    #[test]
    fn files_without_joints_do_not_generate_an_assembly_relationship() {
        let names = ["cam", "cover", "board"].map(String::from);
        let route = Plan::read(Path::new("other.step"), names.clone()).unwrap();
        assert_eq!(
            route.ordered_members().cloned().collect::<Vec<_>>(),
            ["board", "cam", "cover"]
        );
        assert!(!route.from_urdf);
        assert!(route.operations.iter().flatten().all(|e| e.joint.is_none()));
        assert!(Plan::read(Path::new("x.stl"), vec!["same".into(), "same".into()]).is_err());
    }
}

impl Entry {
    pub fn project(
        &self,
        mut read: impl FnMut(&str) -> Result<Vec<solid_geometry::Triangle>, String>,
    ) -> Result<Option<solid_geometry::detail::Pair>, String> {
        let mut base = Vec::new();
        let mut member = Vec::new();
        let mut pivot = None;
        let mut axis = None;
        if let Some(j) = &self.joint {
            pivot = Some(j.pivot_mm.map(|v| v as f32));
            axis = j.axis_world.map(|v| v.map(|n| n as f32));
            for id in &j.parent_members {
                base.extend(read(id)?);
            }
        }
        for id in &self.members {
            member.extend(read(id)?);
        }
        solid_geometry::detail::joint(&base, &member, pivot, axis)
    }
}

// Place one record inside each operation and the first sheet of each
// member. Consumers reconstruct this ordered list from the current design.
impl Plan {
    pub fn extra_pages(&self) -> usize {
        if self.from_urdf {
            self.operations.len()
        } else {
            0
        }
    }
    pub fn operation_tag(&self, i: usize) -> Result<String, String> {
        let rows = self.operations.get(i).ok_or("Unknown operation")?;
        let data = serde_json::to_vec(rows).map_err(|e| e.to_string())?;
        Ok(format!(
            "%SS-A4 operation {} {} {:x}",
            i + 1,
            self.operations.len(),
            Sha256::digest(data)
        ))
    }
    pub fn part_tag(id: &str, method: &str, mesh: &str) -> String {
        format!("%SS-A4 part {:x} {method} {mesh}", Sha256::digest(id.as_bytes()))
    }
    pub fn matches(&self, pdf: &[u8], mut part: impl FnMut(&str) -> Option<String>) -> bool {
        let mut tags = pdf
            .split(|b| *b == b'\n')
            .filter(|row| row.starts_with(b"%SS-A4 "));
        for i in 0..self.extra_pages() {
            let Ok(expected) = self.operation_tag(i) else {
                return false;
            };
            if tags.next() != Some(expected.as_bytes()) {
                return false;
            }
        }
        for id in self.ordered_members() {
            let Some(expected) = part(id) else { return false };
            if tags.next() != Some(expected.as_bytes()) {
                return false;
            }
        }
        tags.next().is_none()
    }
}
