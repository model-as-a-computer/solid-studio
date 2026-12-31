//! Explicit boundary and material choices for the wall comparison, active
//! stress analysis and optimizer. Forces are N, lengths are mm and stresses
//! are MPa. These are static equivalent load cases.
use crate::materials_db::{lookup_material_50, resolve_mold_grade};
use serde::{Deserialize, Serialize};
use solid_domain::{MaterialEntry50, ProcessKind};
use solid_geometry::{Point, Triangle};
use std::collections::{BTreeMap, HashMap};
mod traction;

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Default)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum Face {
    #[default]
    Auto,
    End {
        side: String,
    },
    Pick {
        face: usize,
        point_mm: Point,
    },
}
impl Face {
    pub fn label(&self) -> String {
        match self {
            Self::Auto => "auto".into(),
            Self::End { side } => side.clone(),
            Self::Pick { face, .. } => format!("triangle:{face}"),
        }
    }
    pub fn endpoint(s: &str) -> Self {
        if matches!(s, "auto_root" | "auto" | "opposite") {
            Self::Auto
        } else {
            Self::End { side: s.into() }
        }
    }
    pub fn direction(&self) -> Option<(usize, bool)> {
        match self {
            Self::End { side } => match side.as_str() {
                "min_x" => Some((0, true)),
                "min_y" => Some((1, true)),
                "min_z" => Some((2, true)),
                "max_x" => Some((0, false)),
                "max_y" => Some((1, false)),
                "max_z" => Some((2, false)),
                _ => None,
            },
            _ => None,
        }
    }
}
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct Case {
    pub scenario: String,
    pub force_axis: String,
    pub fixed: Face,
    pub loaded: Face,
    pub fdm_orientation_deg: u16,
    pub max_deflection_mm: f64,
}
impl Default for Case {
    fn default() -> Self {
        Self {
            scenario: "cantilever_load".into(),
            force_axis: "-z".into(),
            fixed: Face::Auto,
            loaded: Face::Auto,
            fdm_orientation_deg: 0,
            max_deflection_mm: 1.,
        }
    }
}
impl Case {
    pub fn validate(&self) -> Result<(), String> {
        if !matches!(
            self.scenario.as_str(),
            "cantilever_load"
                | "drop_enclosure"
                | "fastener_clamp"
                | "torque"
                | "internal_pressure"
                | "custom"
        ) || !matches!(
            self.force_axis.as_str(),
            "+x" | "-x" | "+y" | "-y" | "+z" | "-z"
        ) || !matches!(self.fdm_orientation_deg, 0 | 90)
            || !(0.05..=25.).contains(&self.max_deflection_mm)
        {
            return Err("无效的静载工况、方向、打印朝向或变形上限".into());
        }
        for f in [&self.fixed, &self.loaded] {
            if matches!(f, Face::End { .. }) && f.direction().is_none() {
                return Err("未知的约束端面".into());
            }
        }
        if self.fixed != Face::Auto && self.fixed == self.loaded {
            return Err("固定面与施力面不能相同".into());
        }
        Ok(())
    }
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct Materials {
    pub filament: String,
    pub resin: String,
    pub powder: String,
}
impl Default for Materials {
    fn default() -> Self {
        Self {
            filament: "PETG-CF".into(),
            resin: "pc_abs".into(),
            powder: "PA12-GF".into(),
        }
    }
}

#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct Spec {
    #[serde(default)]
    pub mold: solid_domain::mold_inputs::MoldInputs,
    pub boundary: Case,
    pub materials: Materials,
}
pub type Programs = BTreeMap<String, Spec>;

pub fn factors(p: ProcessKind, orientation: u16) -> (f64, f64) {
    match p {
        ProcessKind::Fdm if orientation == 90 => (
            solid_domain::layer_strength::STRENGTH,
            solid_domain::layer_strength::STIFFNESS,
        ),
        ProcessKind::Fdm => (1.0, 0.92),
        ProcessKind::SlsMjf => (0.92, 0.92),
        ProcessKind::Sla => (0.45, 0.45),
        ProcessKind::Mold => (0.90, 0.95),
        _ => (1., 1.),
    }
}
impl Materials {
    pub fn base(&self, p: ProcessKind) -> Result<MaterialEntry50, String> {
        let code = match p {
            ProcessKind::Fdm => solid_geometry::printing::filament(&self.filament)?.material_id,
            ProcessKind::Sla => "sla_tough_2000",
            ProcessKind::Cnc => "al_6061_t6_ref",
            ProcessKind::Mold => return resolve_mold_grade(Some(&self.resin)),
            ProcessKind::SlsMjf => match self.powder.as_str() {
                "PA12" => "pa12",
                "PA12-GF" => "pa12_gf",
                _ => return Err("未知的粉末材料".into()),
            },
            ProcessKind::StandardHardware => return Err("外购件需供应商额定载荷".into()),
        };
        let mut m = lookup_material_50(code).ok_or_else(|| format!("Missing material {code}"))?;
        m.recommended_process = p.as_str().into();
        if p == ProcessKind::SlsMjf {
            m.display_name_zh = format!("{} 尼龙烧结", self.powder);
        }
        Ok(m)
    }
    /// Structural FDM uses the full in-plane grade and a directional brick
    /// matrix. Scalar factors remain useful for uniaxial beam estimates.
    pub fn structural(&self, p: ProcessKind) -> Result<MaterialEntry50, String> {
        if p == ProcessKind::Fdm {
            self.base(p)
        } else {
            self.effective(p, 0)
        }
    }
    pub fn effective(&self, p: ProcessKind, orientation: u16) -> Result<MaterialEntry50, String> {
        let mut m = self.base(p)?;
        let (strength, stiffness) = factors(p, orientation);
        m.modulus_mpa *= stiffness;
        m.yield_mpa *= strength;
        Ok(m)
    }
}

fn sub(a: Point, b: Point) -> Point {
    std::array::from_fn(|i| a[i] - b[i])
}
fn dot(a: Point, b: Point) -> f32 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}
fn normal(t: &Triangle) -> Point {
    let a = sub(t[1], t[0]);
    let b = sub(t[2], t[0]);
    let n = [
        a[1] * b[2] - a[2] * b[1],
        a[2] * b[0] - a[0] * b[2],
        a[0] * b[1] - a[1] * b[0],
    ];
    let d = dot(n, n).sqrt().max(1e-16);
    n.map(|v| v / d)
}

/// Find the connected coplanar face at the selected triangle. Two separate
/// pads on one plane remain distinct. Include no adjacent sloping faces.
pub fn patch(
    mesh: &[Triangle],
    face: usize,
    point_mm: Point,
) -> Result<(Point, Vec<usize>), String> {
    let seed = mesh.get(face).ok_or("选定的面已经不存在")?;
    if point_mm.iter().any(|x| !x.is_finite()) || !solid_geometry::contains(seed, point_mm) {
        return Err("选中位置与三角面不匹配，请重新选面".into());
    }
    let n = normal(seed);
    let edge = |a: Point, b: Point| {
        let key = |p: Point| p.map(|x| if x == 0. { 0 } else { x.to_bits() });
        let (u, v) = (key(a), key(b));
        (u.min(v), u.max(v))
    };
    let mut adjacent = HashMap::new();
    for (i, t) in mesh.iter().enumerate() {
        if dot(n, normal(t)) < 0.9999 || t.iter().any(|p| dot(n, sub(*p, point_mm)).abs() > 0.002) {
            continue;
        }
        for j in 0..3 {
            adjacent
                .entry(edge(t[j], t[(j + 1) % 3]))
                .or_insert_with(Vec::new)
                .push(i);
        }
    }
    let mut todo = vec![face];
    let mut seen = vec![false; mesh.len()];
    let mut result = vec![];
    while let Some(f) = todo.pop() {
        if seen[f] {
            continue;
        }
        result.push(f);
        seen[f] = true;
        let t = &mesh[f];
        for j in 0..3 {
            if let Some(nb) = adjacent.get(&edge(t[j], t[(j + 1) % 3])) {
                todo.extend_from_slice(nb);
            }
        }
    }
    Ok((n, result))
}

/// Map the actual face patch to nearby exterior HEX nodes in grid space.
/// Never pin a single arbitrary node to rescue an underconstrained solve.
pub(crate) fn picked_nodes(
    mesh: &[Triangle],
    nodes: &[[f64; 3]],
    step: [f64; 3],
    face: usize,
    at: Point,
) -> Result<Vec<usize>, String> {
    let (n, ids) = patch(mesh, face, at)?;
    let tolerance = (0..3).map(|k| n[k].abs() as f64 * step[k]).sum::<f64>() as f32 * 0.86;
    let mut hits = vec![];
    for (i, p) in nodes.iter().enumerate() {
        let q = p.map(|v| v as f32);
        let d = dot(n, sub(q, at));
        if d.abs() > tolerance + 1e-5 {
            continue;
        }
        let projected = sub(q, n.map(|x| x * d));
        if ids
            .iter()
            .any(|j| solid_geometry::contains(&mesh[*j], projected))
        {
            hits.push(i);
        }
    }
    if hits.is_empty() {
        return Err("网格无法分辨该约束面，请选较大的面".into());
    }
    Ok(hits)
}

pub(crate) struct Loads {
    pub distribution: solid_domain::LoadDistribution,
    pub fixed: Vec<usize>,
    pub loaded: Vec<usize>,
    pub vectors: Vec<[f64; 3]>,
    pub fixed_label: String,
    pub loaded_label: String,
    pub moment_nmm: f64,
}

impl Case {
    // Use the largest span perpendicular to the load, with a stable axis
    // tie break. A picked fixed patch determines the opposite end by its
    // own normal. Use this same resolution when checking an issued result.
    fn resolved(&self, mesh: &[Triangle]) -> Result<(Face, Face), String> {
        let (lo, hi) = solid_geometry::bounds(mesh)?;
        let axis = match self.force_axis.as_str() {
            "+x" | "-x" => 0,
            "+y" | "-y" => 1,
            _ => 2,
        };
        let mut transverse = (0..3).filter(|&i| i != axis);
        let a = transverse.next().unwrap();
        let b = transverse.next().unwrap();
        let length = |i: usize| f64::from(hi[i]) - f64::from(lo[i]);
        // Cantilever and custom loads are transverse by default. Applied
        // pressure is outward, clamp and drop resultants point into the part.
        let min_end = ["min_x", "min_y", "min_z"];
        let max_end = ["max_x", "max_y", "max_z"];
        let auto_side = match self.scenario.as_str() {
            "fastener_clamp" | "drop_enclosure" if self.force_axis.starts_with('+') => {
                max_end[axis]
            }
            "internal_pressure" if self.force_axis.starts_with('-') => max_end[axis],
            "torque" | "fastener_clamp" | "drop_enclosure" | "internal_pressure" => min_end[axis],
            _ => min_end[if length(a) >= length(b) { a } else { b }],
        };
        self.validate()?;
        let face = |f: &Face, default: &str| match f {
            Face::Auto => Face::endpoint(default),
            _ => f.clone(),
        };
        let fixed = face(&self.fixed, auto_side);
        let opposite = if let Some((k, min)) = fixed.direction() {
            if min {
                ["max_x", "max_y", "max_z"][k]
            } else {
                ["min_x", "min_y", "min_z"][k]
            }
        } else if let Face::Pick { face, .. } = fixed {
            let n = normal(mesh.get(face).ok_or("固定面失效")?);
            let k = (0..3)
                .max_by(|a, b| n[*a].abs().total_cmp(&n[*b].abs()))
                .unwrap();
            if n[k] > 0. {
                ["min_x", "min_y", "min_z"][k]
            } else {
                ["max_x", "max_y", "max_z"][k]
            }
        } else {
            return Err("未知固定端".into());
        };
        let loaded = face(&self.loaded, opposite);

        Ok((fixed, loaded))
    }
    pub fn matches_field(&self, mesh: &[Triangle], field: &solid_domain::FeaLoadReport) -> bool {
        let Ok((fixed, loaded)) = self.resolved(mesh) else {
            return false;
        };
        let expected = if field.min_fos < 1. {
            "FRACTURE_RISK"
        } else if field.min_fos < field.target_fos || field.max_disp_mm > self.max_deflection_mm {
            "WARNING"
        } else {
            "PASS"
        };
        field.geometry_sha256 == solid_geometry::dfm::digest(mesh)
            && field.load_axis == self.force_axis
            && field.distribution.as_ref().is_some_and(|d| {
                d.scenario == self.scenario
                    && d.model == traction::model(self)
                    && d.peak_node_n > 0.
                    && d.peak_node_n <= field.load_n * (1. + 1e-7)
                    && d.resultant_n.iter().enumerate().all(|(k, f)| {
                        let sign = if self.force_axis.starts_with('-') {
                            -1.
                        } else {
                            1.
                        };
                        let expected = if self.scenario != "torque"
                            && self.force_axis.ends_with(["x", "y", "z"][k])
                        {
                            field.load_n * sign
                        } else {
                            0.
                        };
                        (*f - expected).abs() < field.load_n * 1e-7
                    })
                    && if matches!(
                        self.scenario.as_str(),
                        "drop_enclosure" | "fastener_clamp" | "internal_pressure"
                    ) {
                        d.grid_area_mm2
                            .zip(d.traction_mpa)
                            .is_some_and(|(a, t)| a > 0. && (a * t - field.load_n).abs() < 1e-6)
                    } else {
                        d.grid_area_mm2.is_none() && d.traction_mpa.is_none()
                    }
            })
            && field.deflection_limit_mm == Some(self.max_deflection_mm)
            && field.fixed_end == fixed.label()
            && field.load_face == loaded.label()
            && field.fixed_node_count >= 3
            && field.loaded_node_count >= 1
            && field
                .fixed_node_count
                .saturating_add(field.loaded_node_count)
                <= field.node_count
            && field.node_count.checked_mul(3) == Some(field.dof_count)
            && field.hex_element_count > 0
            && field.pcg_iterations > 0
            && (0. ..=1e-5).contains(&field.pcg_residual)
            && field.mass_g > 0.
            && field.verdict == expected
    }
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn loads(
    mesh: &[Triangle],
    elements: &[[usize; 8]],
    nodes: &[[f64; 3]],
    cell: [f64; 3],
    bounds: [[f64; 3]; 2],
    case: &Case,
    axis: [f64; 3],
    force: f64,
) -> Result<Loads, String> {
    let (fixed, loaded) = case.resolved(mesh)?;
    let resolve = |f: &Face, min_nodes: usize| -> Result<Vec<usize>, String> {
        if let Face::Pick { face, point_mm } = f {
            return picked_nodes(mesh, nodes, cell, *face, *point_mm);
        }
        let (k, min) = f.direction().ok_or("约束面无效")?;
        let pos = bounds[usize::from(!min)][k];
        let mut hits: Vec<usize> = nodes
            .iter()
            .enumerate()
            .filter_map(|(i, p)| ((p[k] - pos).abs() < 0.01 * cell[k]).then_some(i))
            .collect();
        if hits.len() < min_nodes && !nodes.is_empty() {
            // Fall back to actual structural node extremum when minor islands were
            // pruned or curved/tapered ends don't populate >=3 nodes on exact bbox plane.
            let extreme = if min {
                nodes.iter().map(|p| p[k]).fold(f64::INFINITY, f64::min)
            } else {
                nodes.iter().map(|p| p[k]).fold(f64::NEG_INFINITY, f64::max)
            };
            hits = nodes
                .iter()
                .enumerate()
                .filter_map(|(i, p)| ((p[k] - extreme).abs() < 0.01 * cell[k]).then_some(i))
                .collect();
            if hits.len() < min_nodes {
                hits = nodes
                    .iter()
                    .enumerate()
                    .filter_map(|(i, p)| ((p[k] - extreme).abs() < 0.55 * cell[k]).then_some(i))
                    .collect();
            }
        }
        Ok(hits)
    };
    let root = resolve(&fixed, 3)?;
    let mut applied = resolve(&loaded, 1)?;
    if root.len() < 3 || applied.is_empty() || root.iter().any(|i| applied.contains(i)) {
        return Err("固定面和受力面重叠，或网格无法分辨边界".into());
    }
    if matches!(
        case.scenario.as_str(),
        "drop_enclosure" | "fastener_clamp" | "internal_pressure" | "torque"
    ) {
        let axial = if let Face::Pick { face, point_mm } = loaded {
            let (n, _) = patch(mesh, face, point_mm)?;
            (0..3).map(|k| axis[k] * n[k] as f64).sum::<f64>()
        } else {
            let (k, low) = loaded.direction().ok_or("受力面无效")?;
            axis[k] * if low { -1. } else { 1. }
        };
        if axial.abs() < 0.9999
            || (case.scenario == "internal_pressure" && axial < 0.)
            || (matches!(case.scenario.as_str(), "drop_enclosure" | "fastener_clamp") && axial > 0.)
        {
            return Err("请按受力面法向设置载荷，锁紧和跌落朝内，均压朝外".into());
        }
    }
    let grid = traction::Grid {
        nodes,
        elements,
        pitch: cell,
    };
    let (vectors, moment, distribution) = grid.apply(case, &mut applied, axis, force)?;
    Ok(Loads {
        distribution,
        fixed: root,
        loaded: applied,
        vectors,
        fixed_label: fixed.label(),
        loaded_label: loaded.label(),
        moment_nmm: moment,
    })
}

/// Carry an authored geometric patch onto a resized part. A picked face may
/// move with a plate, but must still contain the mapped point, with the
/// original orientation. Removed top faces are never reassigned to a rib.
pub fn rebind(
    original: &[Triangle],
    shaped: &[Triangle],
    measured: &solid_geometry::dfm::wall::Measurement,
    case: &Case,
) -> Result<Case, String> {
    let (min, _) = solid_geometry::bounds(original)?;
    let resolve = |f: &Face| -> Result<Face, String> {
        let Face::Pick { face, point_mm } = f else {
            return Ok(f.clone());
        };
        let (n, _) = patch(original, *face, *point_mm)?;
        let mut q = *point_mm;
        if measured.form == solid_geometry::dfm::wall::Form::Plate {
            q[2] = min[2] + (q[2] - min[2]) * measured.after_mm / measured.before_mm;
        } else if measured.form.panel() {
            // Planar edits keep all triangle indices. Transfer the picked
            // material point using the original barycentric coordinates.
            let a = original[*face];
            let b = shaped.get(*face).ok_or("缺少壳体参考面")?;
            let (u, v, w) = (sub(a[1], a[0]), sub(a[2], a[0]), sub(q, a[0]));
            let (uu, uv, vv, wu, wv) = (dot(u, u), dot(u, v), dot(v, v), dot(w, u), dot(w, v));
            let det = uu * vv - uv * uv;
            if det <= 1e-12 {
                return Err("壳体参考面退化".into());
            }
            let (s, t) = ((wu * vv - wv * uv) / det, (wv * uu - wu * uv) / det);
            q[2] = b[0][2] + s * (b[1][2] - b[0][2]) + t * (b[2][2] - b[0][2]);
        }
        let face = shaped
            .iter()
            .position(|t| dot(normal(t), n) > 0.99999 && solid_geometry::contains(t, q))
            .ok_or("新几何未保留选定的边界面")?;
        Ok(Face::Pick { face, point_mm: q })
    };
    let mut next = case.clone();
    next.fixed = resolve(&case.fixed)?;
    next.loaded = resolve(&case.loaded)?;
    next.validate()?;
    Ok(next)
}
