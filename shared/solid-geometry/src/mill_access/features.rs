//! Match the ordered chains from the radius measurement to actual tool-contact
//! triangles. Equal radii, coaxial arcs or nearby walls must not share results.
use super::{Contact, Obstruction, Point, Triangle};
use crate::dfm;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FeatureKind {
    Sharp,
    Fillet,
    Hole,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Access {
    Incomplete,
    TooSmall,
    Blocked,
    SampledClear,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct FeatureAccess {
    pub kind: FeatureKind,
    /// Zero-based index in measurements.cnc_features.<kind>.
    pub index: usize,
    /// Centre at the cap base, or the low endpoint of a sharp edge.
    pub reference_mm: Point,
    pub radius_mm: f32,
    pub radius_samples: u32,
    pub required_segments: usize,
    pub covered_segments: usize,
    /// Triangles incident to the edge or forming the wall of the measured arc.
    pub faces: Vec<u32>,
    pub setup_sites: [usize; 2],
    pub cutter_blocked: usize,
    pub holder_blocked: usize,
    pub axis_blocked: usize,
    pub status: Access,
    /// First failed contact if available, otherwise an accessible sample.
    pub contact: Option<Contact>,
}
impl FeatureAccess {
    pub fn passed(&self) -> bool {
        self.status == Access::SampledClear
    }
    pub fn label(&self) -> String {
        let number = self.index + 1;
        match self.kind {
            FeatureKind::Sharp => format!("内尖角 #{number}"),
            FeatureKind::Fillet => format!("内圆角 #{number} R{:.2}", self.radius_mm),
            FeatureKind::Hole => format!("孔 #{number} Ø{:.2}", 2. * self.radius_mm),
        }
    }
    pub fn result(&self) -> &'static str {
        match self.status {
            Access::TooSmall => "刀具半径过大",
            Access::Incomplete => "特征覆盖不全",
            Access::Blocked if self.cutter_blocked > 0 => "刀具受阻",
            Access::Blocked if self.holder_blocked > 0 => "刀柄受阻",
            Access::Blocked => "超出轴限",
            Access::SampledClear => "采样净空通过",
        }
    }
    pub fn blocked(&self) -> usize {
        self.cutter_blocked + self.holder_blocked + self.axis_blocked
    }
    pub(super) fn record(&mut self, s: Contact) {
        if self.faces.last() != Some(&s.face) {
            self.faces.push(s.face);
        }
        self.setup_sites[(s.setup - 1) as usize] += 1;
        match s.obstruction {
            None => (),
            Some(Obstruction::Cutter) => self.cutter_blocked += 1,
            Some(Obstruction::Holder) => self.holder_blocked += 1,
            Some(Obstruction::Axis) => self.axis_blocked += 1,
        }
        if self.contact.is_none()
            || (s.obstruction.is_some() && self.contact.is_some_and(|v| v.obstruction.is_none()))
        {
            self.contact = Some(s);
        }
    }
}

type Edge = [[u32; 3]; 2];
fn edge(a: Point, b: Point) -> Edge {
    let mut pair = [a, b].map(|p| p.map(|v| if v == 0. { 0 } else { v.to_bits() }));
    if pair[1] < pair[0] {
        pair.swap(0, 1);
    }
    pair
}
fn xy(mut p: Point) -> Point {
    p[2] = 0.;
    p
}
struct Segment {
    id: usize,
    hits: usize,
}
pub(super) struct Features {
    sharp: HashMap<Edge, Segment>,
    arcs: HashMap<Edge, Segment>,
    pub rows: Vec<FeatureAccess>,
    pub section: bool,
}
impl Features {
    pub fn new(mesh: &[Triangle]) -> Result<Self, String> {
        let (corners, chains) = dfm::corner_chains(mesh)?;
        let mut map = Self {
            sharp: HashMap::new(),
            arcs: HashMap::new(),
            rows: vec![],
            section: corners.planar_section,
        };
        for (index, chain) in chains.sharp.iter().enumerate() {
            map.insert(FeatureKind::Sharp, index, chain, corners.sharp[index][0], 0., 0)?;
        }
        for (kind, curves, paths) in [
            (FeatureKind::Fillet, corners.fillets, chains.fillets),
            (FeatureKind::Hole, corners.holes, chains.holes),
        ] {
            for (index, (r, chain)) in curves.iter().zip(paths).enumerate() {
                map.insert(kind, index, &chain, r.center_mm, r.radius_mm, r.samples)?;
            }
        }
        Ok(map)
    }
    fn insert(
        &mut self,
        kind: FeatureKind,
        index: usize,
        chain: &[Point],
        reference_mm: Point,
        radius_mm: f32,
        radius_samples: u32,
    ) -> Result<(), String> {
        let id = self.rows.len();
        let sharp = kind == FeatureKind::Sharp;
        let edges = if sharp { &mut self.sharp } else { &mut self.arcs };
        for pts in chain.windows(2) {
            let key = if sharp {
                edge(pts[0], pts[1])
            } else {
                edge(xy(pts[0]), xy(pts[1]))
            };
            if edges.insert(key, Segment { id, hits: 0 }).is_some() {
                return Err("检测到重复归属的机加边，需要核对原截面".into());
            }
        }
        self.rows.push(FeatureAccess {
            kind,
            index,
            reference_mm,
            radius_mm,
            radius_samples,
            required_segments: chain.len().saturating_sub(1),
            covered_segments: 0,
            faces: vec![],
            setup_sites: [0, 0],
            cutter_blocked: 0,
            holder_blocked: 0,
            axis_blocked: 0,
            status: Access::Incomplete,
            contact: None,
        });
        Ok(())
    }
    /// A side triangle of a straight extrusion collapses to one XY segment.
    /// Caps never qualify, even if one of their edges happens to match.
    pub fn associate(&mut self, face: Triangle, vertical: bool, ids: &mut Vec<usize>) -> Option<Point> {
        ids.clear();
        if !self.sharp.is_empty() {
            for i in 0..3 {
                if let Some(s) = self.sharp.get_mut(&edge(face[i], face[(i + 1) % 3])) {
                    s.hits += 1;
                    if !ids.contains(&s.id) {
                        ids.push(s.id);
                    }
                }
            }
        }
        if !vertical || self.arcs.is_empty() {
            return None;
        }
        let p = face.map(xy);
        let i = (0..3).find(|&i| p[i] == p[(i + 1) % 3])?;
        let segment = self.arcs.get_mut(&edge(p[i], p[(i + 2) % 3]))?;
        segment.hits += 1;
        ids.push(segment.id);
        Some(self.rows[segment.id].reference_mm)
    }
    pub fn finish(mut self, tool_radius: f32) -> Vec<FeatureAccess> {
        for s in self.sharp.values().chain(self.arcs.values()) {
            // Two adjoining faces of an edge or both triangles of a wall.
            if s.hits == 2 {
                self.rows[s.id].covered_segments += 1;
            }
        }
        for f in &mut self.rows {
            f.status = if f.required_segments == 0
                || f.covered_segments != f.required_segments
                || f.contact.is_none()
            {
                Access::Incomplete
            } else if f.radius_mm + 0.005 < tool_radius {
                Access::TooSmall
            } else if f.blocked() > 0 {
                Access::Blocked
            } else {
                Access::SampledClear
            };
        }
        self.rows
    }
}
