//! Geometry recipes shared by Studio and the engine. Coordinates are in
//! assembly millimetres. Replaying a recipe requires its original face,
//! dimension and measured result on both sides of the process boundary.
use serde::{Deserialize, Serialize};
use std::collections::HashMap;

mod mesh_index;
pub mod regions;

pub type Point = [f32; 3];
pub type Triangle = [Point; 3];

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Region {
    #[default]
    Note,
    Preserve,
    Avoid,
    Grow,
    Interface,
}

impl Region {
    pub fn label(self) -> &'static str {
        match self {
            Self::Note => "批注",
            Self::Preserve => "保持",
            Self::Avoid => "避让",
            Self::Grow => "加材",
            Self::Interface => "冻结接口",
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct Zone {
    pub from_step: usize,
    pub kind: Region,
    pub xyz: Point,
    pub radius_mm: f32,
    pub face: Triangle,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct Offset {
    pub at: Point,
    pub face: Triangle,
    pub pin: u32,
    pub axis: usize,
    pub sign: i8,
    pub delta_mm: f32,
    pub before_mm: f32,
    pub after_mm: f32,
    pub plane_mm: f32,
    pub moved_faces: usize,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
pub struct Changes {
    pub zones: Vec<Zone>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub finished_zones: Vec<Zone>,
    pub offsets: Vec<Offset>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub adaptation: Option<dfm::Measurement>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub walls: Vec<dfm::wall::Measurement>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub allowance: Option<allowance::Plan>,
}

fn minus(p: Point, q: Point) -> Point {
    std::array::from_fn(|i| p[i] - q[i])
}
fn dot(p: Point, q: Point) -> f32 {
    p[0] * q[0] + p[1] * q[1] + p[2] * q[2]
}
fn cross(a: Point, b: Point) -> Point {
    [
        a[1] * b[2] - a[2] * b[1],
        a[2] * b[0] - a[0] * b[2],
        a[0] * b[1] - a[1] * b[0],
    ]
}
fn normal(t: &Triangle) -> Point {
    cross(minus(t[1], t[0]), minus(t[2], t[0]))
}
fn close(a: f32, b: f32) -> bool {
    (a - b).abs() <= 0.0005
}
fn coplanar(face: &Triangle, axis: usize, value: f32) -> bool {
    face.iter().all(|p| close(p[axis], value))
}

pub fn contains(t: &Triangle, x: Point) -> bool {
    let n = normal(t);
    let d = dot(n, n);
    if d <= 1e-14 || dot(n, minus(x, t[0])).abs() > d.sqrt() * 0.001 {
        return false;
    }
    (0..3).all(|i| {
        let edge = minus(t[(i + 1) % 3], t[i]);
        dot(n, cross(edge, minus(x, t[i]))) >= -d * 0.0001
    })
}

pub fn bounds(mesh: &[Triangle]) -> Result<(Point, Point), String> {
    if mesh.is_empty() {
        return Err("网格为空".into());
    }
    let mut lo = [f32::INFINITY; 3];
    let mut hi = [f32::NEG_INFINITY; 3];
    for p in mesh.iter().flatten() {
        for i in 0..3 {
            if !p[i].is_finite() {
                return Err("网格包含无效坐标".into());
            }
            lo[i] = lo[i].min(p[i]);
            hi[i] = hi[i].max(p[i]);
        }
    }
    Ok((lo, hi))
}

fn edges_closed(mesh: &[Triangle]) -> bool {
    type Key = [i64; 3];
    let key = |p: Point| p.map(|v| (v as f64 * 10000.).round() as i64);
    let mut edges: HashMap<(Key, Key), (u32, i32)> = HashMap::new();
    for t in mesh {
        let n = normal(t);
        if dot(n, n) < 1e-14 {
            return false;
        }
        for i in 0..3 {
            let (a, b) = (key(t[i]), key(t[(i + 1) % 3]));
            if a == b {
                return false;
            }
            let e = edges.entry((a.min(b), a.max(b))).or_default();
            e.0 += 1;
            e.1 += if a < b { 1 } else { -1 };
        }
    }
    edges.values().all(|e| *e == (2, 0))
}

// A supported plane is an entire end of a closed straight extrusion. Reject
// tapered, stepped, disconnected, or ambiguous surfaces instead of deforming
// unrelated geometry that happens to share a coordinate.
fn extrusion(mesh: &[Triangle], axis: usize, lo: f32, hi: f32) -> bool {
    if hi - lo < 0.01 || !edges_closed(mesh) {
        return false;
    }
    let mut sides = HashMap::<[i64; 2], u8>::new();
    for face in mesh {
        let n = normal(face);
        if !coplanar(face, axis, lo) && !coplanar(face, axis, hi) && n[axis].abs() > dot(n, n).sqrt() * 1e-5 {
            return false;
        }
        for p in face {
            let key = [1, 2].map(|i| (p[(axis + i) % 3] as f64 * 1e4).round() as i64);
            let mask = if close(p[axis], lo) {
                1
            } else if close(p[axis], hi) {
                2
            } else {
                return false;
            };
            *sides.entry(key).or_default() |= mask;
        }
    }
    sides.values().all(|&v| v == 3)
}

fn same_face(a: &Triangle, b: &Triangle) -> bool {
    a.iter()
        .all(|p| b.iter().any(|q| (0..3).all(|i| close(p[i], q[i]))))
}

pub fn offset(
    mesh: &[Triangle],
    face: Triangle,
    at: Point,
    pin: u32,
    delta: f32,
    zones: &[Zone],
) -> Result<(Vec<Triangle>, Offset), String> {
    if !delta.is_finite() || delta.abs() < 0.001 || delta.abs() > 50.0 {
        return Err("偏移量必须为 0.001 至 50 mm，可用负值向内偏移".into());
    }
    if !contains(&face, at) || !mesh.iter().any(|t| same_face(&face, t)) {
        return Err("所选点不在当前曲面，请重新落针".into());
    }
    let (lo, hi) = bounds(mesh)?;
    let axis = (0..3)
        .find(|&i| coplanar(&face, i, lo[i]) || coplanar(&face, i, hi[i]))
        .ok_or("当前仅可偏移与坐标轴垂直的挤出端面")?;
    let high = coplanar(&face, axis, hi[axis]);
    let sign = if high { 1 } else { -1 };
    let plane = if high { hi[axis] } else { lo[axis] };
    if !extrusion(mesh, axis, lo[axis], hi[axis]) {
        return Err("端面不是封闭直挤出截面，未修改几何".into());
    }
    let dest = plane + sign as f32 * delta;
    let before = hi[axis] - lo[axis];
    if before + delta < 0.05 {
        return Err("偏移将使截面消失或穿过对侧".into());
    }
    for zone in zones {
        if !zone.radius_mm.is_finite() || zone.radius_mm <= 0. || !contains(&zone.face, zone.xyz) {
            return Err("区域约束与所选面不匹配".into());
        }
        // Conservative swept slab. A frozen interface is the entire plane,
        // while other keep-outs extend a specified distance from the pin.
        let coord = zone.xyz[axis];
        let dist = (coord - coord.clamp(plane.min(dest), plane.max(dest))).abs();
        let changed = dist <= zone.radius_mm;
        let conflict = match zone.kind {
            Region::Preserve => changed,
            Region::Avoid => changed && delta > 0.,
            Region::Grow => changed && delta < 0.,
            Region::Interface => zone.face.iter().any(|p| close(p[axis], plane)),
            Region::Note => false,
        };
        if conflict {
            return Err(format!("偏移会违反「{}」约束，保留原几何", zone.kind.label()));
        }
    }
    let mut out = mesh.to_vec();
    let mut moved_faces = 0;
    for t in &mut out {
        if coplanar(t, axis, plane) {
            moved_faces += 1;
        }
        for p in t {
            if close(p[axis], plane) {
                p[axis] = dest;
            }
        }
    }
    let (min, max) = bounds(&out)?;
    let after = max[axis] - min[axis];
    if !close(after - before, delta) || !edges_closed(&out) || moved_faces == 0 {
        return Err("改动后复测未通过".into());
    }
    Ok((
        out,
        Offset {
            at,
            face,
            pin,
            axis,
            sign,
            delta_mm: delta,
            before_mm: before,
            after_mm: after,
            plane_mm: dest,
            moved_faces,
        },
    ))
}

pub fn replay(base: Vec<Triangle>, changes: &Changes) -> Result<Vec<Triangle>, String> {
    if changes.zones.iter().any(|z| z.from_step > changes.offsets.len()) {
        return Err("区域约束引用了不存在的端面操作".into());
    }
    let mut mesh = base;
    for (index, r) in changes.offsets.iter().enumerate() {
        regions::anchors(&mesh, &changes.zones, index)?;
        let active = changes
            .zones
            .iter()
            .filter(|z| z.from_step <= index)
            .cloned()
            .collect::<Vec<_>>();
        let (next, measured) = offset(&mesh, r.face, r.at, r.pin, r.delta_mm, &active)?;
        if r.axis != measured.axis
            || r.sign != measured.sign
            || r.moved_faces != measured.moved_faces
            || !close(r.plane_mm, measured.plane_mm)
            || !close(r.before_mm, measured.before_mm)
            || !close(r.after_mm, measured.after_mm)
        {
            return Err("端面尺寸与保存记录不符".into());
        }
        mesh = next;
    }
    regions::anchors(&mesh, &changes.zones, changes.offsets.len())?;
    for report in &changes.walls {
        let out = dfm::wall::replay(&mesh, report)?;
        regions::inspect(&mesh, &out, &changes.zones, 0.0005)?;
        mesh = out;
    }
    if let Some(stored) = &changes.adaptation {
        let (out, actual) = dfm::manufacture(&mesh, stored.recipe)?;
        if actual.original_sha256 != stored.original_sha256
            || actual.finished_sha256 != stored.finished_sha256
            || actual.process != stored.process
            || actual.setups != stored.setups
            || actual.inaccessible_faces != stored.inaccessible_faces
            || actual.sharp_internal_edges != stored.sharp_internal_edges
            || actual.checked_faces != stored.checked_faces
            || actual.radii != stored.radii
            || actual.cnc_features != stored.cnc_features
            || actual.wall_probe != stored.wall_probe
            || actual.wall_after_mm != stored.wall_after_mm
            || actual.wall_before_mm != stored.wall_before_mm
            || actual.through_open != stored.through_open
            || actual.slot_probe != stored.slot_probe
            || actual.draft_deg != stored.draft_deg
            || (actual.volume_before_mm3 - stored.volume_before_mm3).abs() > 0.001
            || (actual.volume_after_mm3 - stored.volume_after_mm3).abs() > 0.001
        {
            return Err("改模回放与保存记录不一致".into());
        }
        dfm::verify(&out, stored)?;
        if stored.recipe.changes_mesh() {
            regions::inspect(&mesh, &out, &changes.zones, 0.0005)?;
        }
        mesh = out;
    }
    if let Some(plan) = &changes.allowance {
        let out = allowance::replay(&mesh, plan, &changes.zones)?;
        regions::inspect(&mesh, &out, &changes.zones, 0.0005)?;
        mesh = out;
    }
    if changes
        .finished_zones
        .iter()
        .any(|z| z.from_step != changes.offsets.len())
    {
        return Err("加工面约束与工程步骤不一致".into());
    }
    regions::anchors(&mesh, &changes.finished_zones, changes.offsets.len())?;
    Ok(mesh)
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct FabBeadRoleCounts {
    pub outer_wall: usize,
    pub inner_wall: usize,
    pub infill: usize,
    pub support: usize,
    pub travel: usize,
    pub top_bottom: usize,
    pub skirt_brim: usize,
}

/// ADR-15 Real Makepad Fab Slicer (`SBD1` `.beads` + `.gcode.3mf`) Telemetry Report.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct FabSliceBeadsReport {
    pub slicer_engine: String,
    pub part_id: String,
    pub beads_path: String,
    pub beads_size_bytes: u64,
    pub beads_sha256: String,
    pub gcode_path: String,
    pub gcode_3mf_path: String,
    pub gcode_3mf_sha256: String,
    pub layer_count: u32,
    pub total_moves: u32,
    pub layer_move_counts: Vec<u32>,
    pub filament_g: f64,
    pub print_time_min: f64,
    pub material_cost_cny: f64,
    pub has_overhang_supports: bool,
    pub infill_pattern: String,
    pub layer_height_mm: f32,
    pub nozzle_mm: f32,
    pub bbox_min_mm: [f32; 3],
    pub bbox_max_mm: [f32; 3],
    pub role_counts: FabBeadRoleCounts,
}

pub mod allowance;
pub mod step;

pub mod dfm;
pub mod machining;
pub mod printing;
pub mod timestamp;

pub mod additive_prep;
pub mod brep_step;
pub mod cad_ops;
pub mod cnc_cam;
pub mod detail;
pub mod drawing_2d;
pub mod interop;
pub mod kinematics;
pub mod measure;
pub mod mold_dfm;
pub mod printer_link;
pub mod repair;
pub mod sheet_metal;
pub mod vacuum_casting;

pub mod mill_access;

/// Open CASCADE read-back and drawing operations.
pub mod draw;
pub mod registration;
