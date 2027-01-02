//! Non-destructive crosswalk from manufacturer rows to the current assembly.
//! Candidate regions never authorize replacement, purchase or repricing.
use super::Row;
use solid_domain::ProcessKind;
use solid_geometry::{registration, Triangle};
use std::collections::{BTreeMap, BTreeSet};

/// A URDF visual can contain several disconnected manufacturing bodies.
/// Registration is evidence for review, never an exact name or identity.
#[derive(Default)]
pub struct ComponentIndex(Vec<Component>);

struct Component {
    id: String,
    number: usize,
    size: [f32; 3],
    mesh: Vec<Triangle>,
    moments: Option<registration::rigid::Signature>,
}

fn as_mesh(tris: &[[[f64; 3]; 3]]) -> Vec<Triangle> {
    tris.iter()
        .map(|t| t.map(|p| p.map(|v| v as f32)))
        .collect()
}

fn size(mesh: &[Triangle]) -> Option<[f32; 3]> {
    let (lo, hi) = solid_geometry::bounds(mesh).ok()?;
    let mut dims: [f32; 3] = std::array::from_fn(|k| hi[k] - lo[k]);
    dims.sort_by(f32::total_cmp);
    Some(dims)
}

#[derive(serde::Serialize)]
pub struct Suggestion {
    pub visual: String,
    pub component: usize,
    pub registration: registration::Registration,
}

#[derive(serde::Serialize)]
pub struct PhysicalSuggestion {
    pub id: String,
    pub component: usize,
    pub candidate: bool,
    pub registration: registration::rigid::Fit,
}

impl ComponentIndex {
    pub fn add(&mut self, id: &str, triangles: &[[[f64; 3]; 3]]) {
        for (i, piece) in crate::assembly::split_connected_components(triangles)
            .into_iter()
            .enumerate()
        {
            self.add_body(id, i + 1, &piece);
        }
    }

    /// A prepartitioned body, including any inner void surfaces.
    pub fn add_body(&mut self, id: &str, number: usize, triangles: &[[[f64; 3]; 3]]) {
        if triangles.len() < 4 {
            return;
        }
        let mesh = as_mesh(triangles);
        if let Some(size) = size(&mesh) {
            self.0.push(Component {
                id: id.to_owned(),
                number,
                size,
                moments: registration::rigid::Signature::new(&mesh),
                mesh,
            });
        }
    }

    /// Physical-size review. Include comparable near misses so failures
    /// can be audited without weakening the registration thresholds.
    pub fn physical_review(
        &self,
        triangles: &[[[f64; 3]; 3]],
    ) -> Result<Vec<PhysicalSuggestion>, String> {
        use registration::rigid::{compare, Signature};
        let model = as_mesh(triangles);
        let reference = Signature::new(&model).ok_or("参照件缺少有效的三维表面")?;
        let mut rows = vec![];
        for item in &self.0 {
            if !item
                .moments
                .as_ref()
                .is_some_and(|s| reference.comparable(s))
            {
                continue;
            }
            if let Some(fit) = compare(&model, &item.mesh)? {
                rows.push(PhysicalSuggestion {
                    id: item.id.clone(),
                    component: item.number,
                    candidate: fit.passes(),
                    registration: fit,
                });
            }
        }
        rows.sort_by(|a, b| a.registration.worst_mm.total_cmp(&b.registration.worst_mm));
        Ok(rows)
    }

    /// Use the verified attachment cache, including when reopening a project
    /// without the supplier's original folder. No user input is rewritten.
    pub fn suggest_step(&self, asset: &super::Reference) -> Result<Vec<Suggestion>, String> {
        Ok(self.suggest(&Self::read_step(asset)?))
    }

    pub fn physical_step(
        &self,
        asset: &super::Reference,
    ) -> Result<Vec<PhysicalSuggestion>, String> {
        let mut rows = self.physical_review(&Self::read_step(asset)?)?;
        rows.retain(|r| r.candidate);
        Ok(rows)
    }

    fn read_step(asset: &super::Reference) -> Result<Vec<[[f64; 3]; 3]>, String> {
        if !asset.single_step() {
            return Err("仅支持单实体 STEP 比对".into());
        }
        let sha = asset.files.get(&asset.source).ok_or("缺少 STEP 摘要")?;
        let source = super::cache().join(sha);
        super::storage::checked(&source, sha)?;
        let bin = crate::assembly::find_occt_cli().ok_or("缺少 STEP 转换器")?;
        let model = solid_geometry::step::tessellate(
            &bin,
            &source,
            &super::cache().join("step_tess"),
            0.10,
        )?;
        if model.manifest.input_sha256 != *sha
            || model.manifest.parts.len() != 1
            || !model.manifest.parts[0].brep_valid
        {
            return Err("请核对 STEP 实体及版本".into());
        }
        let parts = crate::assembly::step_parts(&model.manifest).map_err(|e| e.to_string())?;
        Ok(parts
            .into_iter()
            .next()
            .ok_or("没有 STEP 三角面")?
            .triangles_mm)
    }

    pub fn suggest(&self, triangles: &[[[f64; 3]; 3]]) -> Vec<Suggestion> {
        let reference = as_mesh(triangles);
        let Some(extent) = size(&reference) else {
            return vec![];
        };
        let mut found = vec![];
        for item in &self.0 {
            // Cheap prefilter for the axis permutations supported by register.
            if (0..3).any(|i| (item.size[i] - extent[i]).abs() > 0.5 + 0.02 * extent[i]) {
                continue;
            }
            if let Ok(fit) = registration::register(&reference, &item.mesh) {
                if fit.p95_mm <= 0.5 && fit.worst_mm <= 1.0 && (fit.ratio - 1.).abs() <= 0.01 {
                    found.push(Suggestion {
                        visual: item.id.clone(),
                        component: item.number,
                        registration: fit,
                    });
                }
            }
        }
        found.sort_by(|a, b| a.registration.p95_mm.total_cmp(&b.registration.p95_mm));
        found
    }
}

impl super::Reference {
    pub fn single_step(&self) -> bool {
        self.rows.len() == 1 && matches!(super::extension(&self.source).as_str(), "stp" | "step")
    }
}

impl Row {
    pub fn units(&self, variant: Option<&str>) -> Option<u32> {
        match variant {
            Some(key) if !self.quantities.is_empty() => self.quantities.get(key).copied().flatten(),
            _ => self.quantity,
        }
    }

    /// Among Studio's current options the polymer routes cannot retain these
    /// specified metals. A CNC review still needs a grade-specific quote.
    pub fn requires_metal(&self) -> bool {
        let grade = self.material.to_ascii_uppercase().replace(' ', "");
        matches!(
            grade.as_str(),
            "AL6061"
                | "AL6061-T6"
                | "6061-T6"
                | "AL7075"
                | "AL5052"
                | "P20"
                | "SUS304"
                | "SUS316"
                | "#45"
                | "45钢"
        ) || self.material.contains("铝合金")
            || self.material.contains("不锈钢")
    }

    pub fn material_review(&self, process: ProcessKind) -> Option<ProcessKind> {
        (self.requires_metal()
            && matches!(
                process,
                ProcessKind::Fdm | ProcessKind::Mold | ProcessKind::SlsMjf | ProcessKind::Sla
            ))
        .then_some(ProcessKind::Cnc)
    }
}

#[derive(Default)]
pub struct PartIndex {
    names: BTreeMap<String, Vec<String>>,
    ids: BTreeSet<String>,
    regions: BTreeMap<String, BTreeSet<String>>,
}

impl PartIndex {
    pub fn add(&mut self, id: &str, label: &str) {
        self.ids.insert(id.into());
        let first = label.split_whitespace().next().unwrap_or_default();
        // Allow a complete alphanumeric order number in "code description".
        // No substring matching (e.g. M100 must not match M1000).
        let code = if first.chars().any(|c| c.is_ascii_digit())
            && first.chars().any(|c| c.is_ascii_alphabetic())
        {
            first
        } else {
            ""
        };
        for n in [id, label, code] {
            let n = n.trim().to_lowercase();
            if !n.is_empty() {
                let v = self.names.entry(n).or_default();
                if !v.iter().any(|s| s == id) {
                    v.push(id.into());
                }
            }
        }
        for key in id.to_lowercase().split(['_', '-']) {
            if !key.is_empty() {
                self.regions
                    .entry(key.into())
                    .or_default()
                    .insert(id.into());
            }
        }
    }

    pub fn exact(&self, row: &Row) -> &[String] {
        if !row.urdf_link.is_empty() {
            // Explicit URDF links are case-sensitive. A stale override must
            // not quietly revert to a different same-named component.
            return self
                .ids
                .get(&row.urdf_link)
                .map(std::slice::from_ref)
                .unwrap_or_default();
        }
        self.names
            .get(&row.name.trim().to_lowercase())
            .map(Vec::as_slice)
            .unwrap_or_default()
    }

    pub fn candidates(&self, row: &Row) -> Vec<String> {
        if !row.urdf_link.is_empty() || !self.exact(row).is_empty() {
            return vec![];
        }
        let text = if row.description.is_empty() {
            &row.name
        } else {
            &row.description
        };
        let regions: &[(&str, &[&str])] = &[
            ("肩", &["shoulder"]),
            ("大臂", &["shoulder", "upperarm"]),
            ("肘", &["elbow"]),
            ("小臂", &["elbow", "forearm", "wrist"]),
            ("腕", &["wrist"]),
            ("髋", &["hip"]),
            ("膝", &["knee"]),
            ("踝", &["ankle"]),
            ("腰", &["waist"]),
            ("头部", &["head"]),
        ];
        let mut ids = BTreeSet::new();
        for (word, keys) in regions {
            if text.contains(*word) {
                for &k in *keys {
                    if let Some(matches) = self.regions.get(k) {
                        ids.extend(matches.iter().cloned());
                    }
                }
            }
        }
        ids.into_iter().collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn translated_component_is_reviewed_without_matching_the_whole_visual() {
        let [a, b, c, d] = [[0., 0., 0.], [8., 0., 0.], [0., 12., 0.], [0., 0., 16.]];
        let part = [[a, c, b], [a, b, d], [a, d, c], [b, c, d]];
        let shifted = part.map(|t| t.map(|[x, y, z]| [x + 100., y, z]));
        let larger = part.map(|t| t.map(|p| p.map(|x| x * 1.5)));
        let mut index = ComponentIndex::default();
        index.add("wrist", &[larger, shifted].concat());
        let suggestions = index.suggest(&part);
        assert_eq!(suggestions.len(), 1);
        assert_eq!(suggestions[0].visual, "wrist");
        assert!(suggestions[0].registration.worst_mm < 0.001);
        assert!(index
            .suggest(&part.map(|t| t.map(|p| p.map(|x| x * 1.02))))
            .is_empty());
    }

    #[test]
    fn manufacturing_codes_links_and_review_only_candidates() {
        let mut index = PartIndex::default();
        index.add("part_1", "YCL.M1000 肩部");
        index.add("right_shoulder_roll_link", "Shoulder");
        let mut row: Row = serde_json::from_str(r#"{"name":"YCL.M100","origin":"A","quantity":1,"material":"P20","comment":"","attention":false}"#).unwrap();
        row.description = "肩部抱箍".into();
        assert!(index.exact(&row).is_empty());
        assert_eq!(index.candidates(&row), ["right_shoulder_roll_link"]);
        assert_eq!(
            row.material_review(ProcessKind::Fdm),
            Some(ProcessKind::Cnc)
        );
        row.name = "YCL.M1000".into();
        assert_eq!(index.exact(&row), ["part_1"]);
        index.add("part_2", "YCL.M1000 肩部");
        assert_eq!(index.exact(&row).len(), 2);
        row.urdf_link = "missing".into();
        assert!(index.exact(&row).is_empty() && index.candidates(&row).is_empty());
        row.urdf_link = "right_shoulder_roll_link".into();
        assert_eq!(index.exact(&row), ["right_shoulder_roll_link"]);
        row.quantities.insert("5DOF".into(), Some(0));
        row.quantities.insert("7DOF".into(), Some(2));
        assert_eq!(row.units(Some("5DOF")), Some(0));
        assert_eq!(row.units(Some("7DOF")), Some(2));
        assert_eq!(row.units(Some("other")), None);
    }
}
