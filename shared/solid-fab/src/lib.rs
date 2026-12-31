//! ADR-15 Real Makepad Fab Slicer + 3D Extruded-Bead (`SBD1`) Pipeline.
//!
//! Links the REAL pure-Rust `makepad-fab-slicer`, `makepad-fab-toolpath`,
//! `makepad-fab-gcode`, `makepad-fab-settings`, and `makepad-fab-package` crates to
//! slice ANY arbitrary `.stl` or `SM3D` `.meshbin` geometry into genuine 3D extruded
//! filament beads (outer/inner walls, Gyroid/Grid/Triangles infill, overhang supports,
//! top/bottom solid skins, rapid travels) and emit:
//!   1. Exact compact binary `<part_id>.beads` (`SBD1` v1: 48-byte header + N × 40-byte `BeadSeg`)
//!   2. Real `<part_id>.gcode`
//!   3. Real Bambu-compatible `<part_id>.gcode.3mf` (with MD5, slice_info, PNG thumbnails)

use makepad_fab_gcode::packed::MovesRef;
use makepad_fab_gcode::record::{MoveKind, MoveRecord};
use makepad_fab_gcode::writer::{self as gcode_writer, fallback};
use makepad_fab_package::{self as fab_pkg, PackageInput, PlateObject};
use makepad_fab_settings::config::Config;
use makepad_fab_settings::machine::Job;
pub use makepad_fab_slicer::mesh::Mesh;
use makepad_fab_slicer::source::MeshSource;
use makepad_fab_toolpath::{self as fab_tp, ObjectInput, Role};
use sha2::{Digest, Sha256};
use solid_geometry::{FabBeadRoleCounts, FabSliceBeadsReport};
use std::path::Path;

pub const SBD1_MAGIC: &[u8; 4] = b"SBD1";
pub const SBD1_VERSION: u32 = 1;
pub const SBD1_HEADER_BYTES: usize = 48;
pub const SBD1_RECORD_BYTES: usize = 40;

#[derive(Debug, Clone)]
pub struct FabSliceRequest<'a> {
    pub part_id: &'a str,
    /// Path to either an `.stl` (binary/ASCII) or `SM3D` `.meshbin` file.
    pub input_mesh_path: &'a Path,
    pub out_dir: &'a Path,
    pub layer_height_mm: f32,
    pub nozzle_mm: f32,
    pub infill_pct: f32,
    pub infill_pattern: &'a str,
    pub wall_loops: usize,
    pub support_enabled: bool,
}

#[derive(Debug, Clone, Copy)]
pub struct Sbd1BeadSeg {
    pub p0: [f32; 3],
    pub p1: [f32; 3],
    pub width_mm: f32,
    pub height_mm: f32,
    pub layer_idx: u16,
    pub move_in_layer: u16,
    pub role: u8,
    pub kind: u8,
    pub speed_mm_s: u16,
}

/// Machine exports and UI previews use the same generated move timeline.
/// Previews store only the bead stream under their content-addressed cache key.
pub fn slice(
    req: &FabSliceRequest<'_>,
    mesh: Mesh,
    material: &str,
    export: bool,
) -> Result<FabSliceBeadsReport, String> {
    slice_oriented(req, mesh, material, export, 0)
}

pub use solid_geometry::printing::vertical_axis;

mod placement;
pub use placement::BedPlacement;

/// The planner and the process selector use the same full-scale cubic bed.
pub use solid_geometry::printing::FDM_EDGE_MM as BUILD_EDGE_MM;

/// Actual planner boundaries. No synthetic percentages or time estimates.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SliceStage {
    Planning,
    Writing,
    Encoding,
}

pub fn slice_oriented(
    req: &FabSliceRequest<'_>,
    mesh: Mesh,
    material: &str,
    export: bool,
    deg: u16,
) -> Result<FabSliceBeadsReport, String> {
    slice_controlled(req, mesh, material, export, deg, false, &|| false, &|_| {})
}

/// Interactive requests may be superseded while the planner is running.
/// Keep cancellation out of the manufacturing export API.
pub fn preview_oriented(
    req: &FabSliceRequest<'_>,
    mesh: Mesh,
    material: &str,
    deg: u16,
    cancelled: &(dyn Fn() -> bool + Sync),
) -> Result<FabSliceBeadsReport, String> {
    preview_with_progress(req, mesh, material, deg, cancelled, &|_| {})
}

pub fn preview_with_progress(
    req: &FabSliceRequest<'_>,
    mesh: Mesh,
    material: &str,
    deg: u16,
    cancelled: &(dyn Fn() -> bool + Sync),
    stage: &dyn Fn(SliceStage),
) -> Result<FabSliceBeadsReport, String> {
    slice_controlled(req, mesh, material, false, deg, false, cancelled, stage)
}

/// Interactive preview with selectable organic tree supports (`tree(auto)` / `tree_organic`)
/// vs standard grid supports (`normal(auto)`).
#[allow(clippy::too_many_arguments)]
pub fn preview_with_support_style(
    req: &FabSliceRequest<'_>,
    mesh: Mesh,
    material: &str,
    deg: u16,
    tree_support: bool,
    cancelled: &(dyn Fn() -> bool + Sync),
    stage: &dyn Fn(SliceStage),
) -> Result<FabSliceBeadsReport, String> {
    slice_controlled(req, mesh, material, false, deg, tree_support, cancelled, stage)
}

/// Single nested part positioned onto a shared `256×256` FDM build plate.
#[derive(Clone, Debug)]
pub struct MultiPlatePart {
    pub part_id: String,
    pub mesh: Mesh,
    /// Bottom-left X coordinate on the 256×256 bed (mm)
    pub x_mm: f64,
    /// Bottom-left Y coordinate on the 256×256 bed (mm)
    pub y_mm: f64,
    /// Optional 0° or 90° Z rotation around bed vertical axis
    pub rot_z_deg: u16,
}

/// Slice multiple nested parts onto ONE shared `256×256` FDM build plate with optional organic
/// tree supports and export a real Bambu-compatible multi-object `.gcode.3mf` + `.beads`!
#[allow(clippy::too_many_arguments)]
pub fn slice_multi_part_plate(
    plate_name: &str,
    parts: &[MultiPlatePart],
    out_dir: &Path,
    layer_height_mm: f32,
    nozzle_mm: f32,
    infill_pct: f32,
    infill_pattern: &str,
    wall_loops: usize,
    support_enabled: bool,
    tree_support: bool,
    material: &str,
) -> Result<FabSliceBeadsReport, String> {
    if parts.is_empty() {
        return Err("多件排盘切片至少需要 1 个零件".into());
    }
    std::fs::create_dir_all(out_dir)
        .map_err(|e| format!("create_dir_all {}: {e}", out_dir.display()))?;
    configure_planner();

    let layer_h = layer_height_mm.clamp(0.08, 0.40);
    let nozzle = nozzle_mm.clamp(0.20, 0.80);
    let infill_pct = infill_pct.clamp(0.0, 100.0);
    let wall_loops = wall_loops.clamp(1, 6);
    let pattern = normalize_infill_pattern(infill_pattern);
    let preset = filament(material)?;
    let job = build_fab_job(
        layer_h,
        nozzle,
        infill_pct,
        pattern,
        wall_loops,
        support_enabled,
        tree_support,
        material,
        &preset,
    );
    fab_tp::check(&job).map_err(|e| format!("makepad-fab-toolpath check failed: {e}"))?;

    let mut objects: Vec<ObjectInput> = Vec::with_capacity(parts.len());
    let mut plate_objs: Vec<PlateObject> = Vec::with_capacity(parts.len());
    let mut global_lo = [f64::INFINITY; 3];
    let mut global_hi = [f64::NEG_INFINITY; 3];

    for (idx, item) in parts.iter().enumerate() {
        let mut mesh = item.mesh.clone();
        mesh.weld();
        mesh.fix_orientation();
        if mesh.tris.is_empty() {
            return Err(format!("排盘零件 {} 网格为空", item.part_id));
        }
        // Apply 90° Z rotation if requested by MaxRects nesting
        if item.rot_z_deg % 360 == 90 {
            for p in &mut mesh.verts {
                let (x, y) = (p[0], p[1]);
                p[0] = -y;
                p[1] = x;
            }
        }
        let (lo, _hi) = mesh.bbox();
        let shift = [item.x_mm - lo[0], item.y_mm - lo[1], -lo[2]];
        for p in &mut mesh.verts {
            p[0] += shift[0];
            p[1] += shift[1];
            p[2] += shift[2];
        }
        let (blo, bhi) = mesh.bbox();
        if blo[0] < -0.5
            || blo[1] < -0.5
            || bhi[0] > BUILD_EDGE_MM + 0.5
            || bhi[1] > BUILD_EDGE_MM + 0.5
            || bhi[2] > BUILD_EDGE_MM + 0.5
        {
            return Err(format!(
                "排盘零件 {} 坐标 ({:.1}..{:.1}, {:.1}..{:.1}, {:.1}..{:.1}) 超出 {BUILD_EDGE_MM} mm 平台",
                item.part_id, blo[0], bhi[0], blo[1], bhi[1], blo[2], bhi[2]
            ));
        }
        for k in 0..3 {
            global_lo[k] = global_lo[k].min(blo[k]);
            global_hi[k] = global_hi[k].max(bhi[k]);
        }
        plate_objs.push(PlateObject {
            identify_id: 100 + idx as u32,
            name: item.part_id.clone(),
            bbox: [blo[0], blo[1], bhi[0], bhi[1]],
            area: ((bhi[0] - blo[0]) * (bhi[1] - blo[1])).max(1.0),
        });
        objects.push(ObjectInput {
            name: item.part_id.clone(),
            source: Box::new(MeshSource::new(mesh)),
            filament: 0,
            overrides: Vec::new(),
        });
    }

    let never = || false;
    let ctl = fab_tp::par::Ctl {
        cancel: Some(&never),
        ..Default::default()
    };
    let mut toolpaths = fab_tp::generate_ctl(ctl, &objects, &job)
        .map_err(|e| format!("多件排盘切片规划失败：{e:?}"))?;
    if toolpaths.np_blocks.is_empty() && toolpaths.objects.iter().all(|o| o.embeds.is_empty()) {
        toolpaths
            .layers
            .retain(|layer| layer.objects.iter().any(|part| part.has_paths()));
        for (i, layer) in toolpaths.layers.iter_mut().enumerate() {
            layer.index = i;
        }
    }
    if toolpaths.layers.is_empty() {
        return Err("多件排盘生成了 0 层刀路".into());
    }

    let gcode_out = gcode_writer::write(&toolpaths, &job, "Solid Studio 3.0 (Makepad Fab)", &never);
    let mut beads: Vec<Sbd1BeadSeg> = Vec::with_capacity(gcode_out.timeline.move_count());
    let mut role_counts = FabBeadRoleCounts::default();
    let mut layer_move_counts: Vec<u32> = Vec::new();
    let mut bead_min = [f32::MAX; 3];
    let mut bead_max = [f32::MIN; 3];

    let min_print_layer = gcode_out
        .timeline
        .moves()
        .filter(|m| classify_move(m).map(|(k, _)| k == 0).unwrap_or(false))
        .map(|m| m.layer)
        .min()
        .unwrap_or(0);

    for m in gcode_out.timeline.moves() {
        let Some((kind_u8, role_u8)) = classify_move(m) else {
            continue;
        };
        if m.layer < min_print_layer {
            continue;
        }
        let dx = m.p1[0] - m.p0[0];
        let dy = m.p1[1] - m.p0[1];
        let dz = m.p1[2] - m.p0[2];
        if dx * dx + dy * dy + dz * dz < 1e-8 {
            continue;
        }
        let li = (m.layer - min_print_layer) as usize;
        if li >= layer_move_counts.len() {
            layer_move_counts.resize(li + 1, 0);
        }
        let move_in_layer = layer_move_counts[li].min(u16::MAX as u32) as u16;
        layer_move_counts[li] = layer_move_counts[li].saturating_add(1);
        let width_mm = if kind_u8 == 0 {
            if m.width > 0.01 { m.width } else { nozzle * 1.05 }
        } else {
            0.0
        };
        let height_mm = if m.height > 0.01 { m.height } else { layer_h };
        let speed_mm_s = m.f_cmd.max(m.v_cruise).round().clamp(1.0, 65535.0) as u16;
        if kind_u8 == 0 {
            for p in [m.p0, m.p1] {
                for k in 0..3 {
                    bead_min[k] = bead_min[k].min(p[k]);
                    bead_max[k] = bead_max[k].max(p[k]);
                }
            }
        }
        match role_u8 {
            0 => role_counts.outer_wall += 1,
            1 => role_counts.inner_wall += 1,
            2 => role_counts.infill += 1,
            3 => role_counts.support += 1,
            4 => role_counts.travel += 1,
            5 => role_counts.top_bottom += 1,
            _ => role_counts.skirt_brim += 1,
        }
        beads.push(Sbd1BeadSeg {
            p0: m.p0,
            p1: m.p1,
            width_mm,
            height_mm,
            layer_idx: li.min(u16::MAX as usize) as u16,
            move_in_layer,
            role: role_u8,
            kind: kind_u8,
            speed_mm_s,
        });
    }
    if bead_min[0] == f32::MAX {
        bead_min = global_lo.map(|v| v as f32);
        bead_max = global_hi.map(|v| v as f32);
    }

    let layer_count = toolpaths.layers.len() as u32;
    let total_moves = beads.len() as u32;
    let safe_id = sanitize_stem(plate_name);
    let beads_path = out_dir.join(format!("{safe_id}.beads"));
    let gcode_path = out_dir.join(format!("{safe_id}.gcode"));
    let gcode_3mf_path = out_dir.join(format!("{safe_id}.gcode.3mf"));

    let sbd1_bytes = encode_sbd1(layer_count, layer_h, nozzle, bead_min, bead_max, &beads);
    let beads_sha256 = sha256_hex(&sbd1_bytes);
    atomic_write(&beads_path, &sbd1_bytes)?;
    let beads_size_bytes = sbd1_bytes.len() as u64;

    let fixed_gcode_text = normalize_gcode_filament_cm3_header(&gcode_out.text);
    atomic_write(&gcode_path, fixed_gcode_text.as_bytes())?;

    let layer_filaments = gcode_writer::layer_sets(&toolpaths);
    let moves_refs: Vec<MovesRef<'_>> = gcode_out
        .timeline
        .parts
        .iter()
        .map(|chunk| MovesRef::Records(chunk.as_slice()))
        .collect();
    let timestamp = solid_geometry::timestamp::now_utc();
    let pkg_input = PackageInput {
        job: &job,
        gcode: &fixed_gcode_text,
        stats: &gcode_out.stats,
        moves: moves_refs,
        objects: &plate_objs,
        layer_filaments: &layer_filaments,
        client_version: "0.6.0",
        application: "Solid Studio 3.0 (Makepad Fab)",
        printer_model_id: "BL-P001",
        date: &timestamp[..10],
    };
    let g3mf_bytes =
        fab_pkg::build(&pkg_input).map_err(|e| format!("makepad-fab-package build failed: {e}"))?;
    let gcode_3mf_sha256 = sha256_hex(&g3mf_bytes);
    atomic_write(&gcode_3mf_path, &g3mf_bytes)?;

    let filament_g_raw: f64 = gcode_out.stats.filament_g.iter().sum();
    let filament_g = if filament_g_raw > 0.01 {
        (filament_g_raw * 100.0).round() / 100.0
    } else {
        let fil_mm: f64 = gcode_out.stats.filament_mm.iter().sum();
        let vol_cm3 = fil_mm * std::f64::consts::PI * (1.75_f64 * 0.5).powi(2) / 1000.0;
        ((vol_cm3 * preset.density_g_cm3) * 100.0).round() / 100.0
    };
    let print_time_min = ((gcode_out.stats.total_time / 60.0).max(0.5) * 10.0).round() / 10.0;
    let material_cost_cny = ((filament_g * preset.price_per_kg / 1000.) * 100.0).round() / 100.0;

    Ok(FabSliceBeadsReport {
        slicer_engine: if tree_support {
            "makepad-fab-slicer+tree_organic+multi_plate".to_string()
        } else {
            "makepad-fab-slicer+normal+multi_plate".to_string()
        },
        part_id: plate_name.to_string(),
        beads_path: beads_path.display().to_string(),
        beads_size_bytes,
        beads_sha256,
        gcode_path: gcode_path.display().to_string(),
        gcode_3mf_path: gcode_3mf_path.display().to_string(),
        gcode_3mf_sha256,
        layer_count,
        total_moves,
        layer_move_counts,
        filament_g,
        print_time_min,
        material_cost_cny,
        has_overhang_supports: role_counts.support > 0,
        infill_pattern: pattern.to_string(),
        layer_height_mm: layer_h,
        nozzle_mm: nozzle,
        bbox_min_mm: bead_min,
        bbox_max_mm: bead_max,
        role_counts,
    })
}

fn planner_threads(budget: usize, requested: Option<usize>) -> usize {
    let width = requested.filter(|n| *n > 0).unwrap_or(4);
    width.min(6).min(budget.max(1))
}

fn configure_planner() {
    // Fab defaults to serial execution. Its setting is process-wide, so
    // configure it once, before either a preview or an export enters Fab.
    static CONFIGURE: std::sync::Once = std::sync::Once::new();
    CONFIGURE.call_once(|| {
        let available = std::thread::available_parallelism().map_or(1, |n| n.get());
        let budget = fab_tp::par::budget_threads(available);
        let requested = std::env::var("RAYON_NUM_THREADS").ok().and_then(|v| v.trim().parse().ok());
        fab_tp::par::set_threads(planner_threads(budget, requested));
    });
}

#[allow(clippy::too_many_arguments)]
fn slice_controlled(
    req: &FabSliceRequest<'_>,
    mut mesh: Mesh,
    material: &str,
    export: bool,
    deg: u16,
    tree_support: bool,
    cancelled: &(dyn Fn() -> bool + Sync),
    stage: &dyn Fn(SliceStage),
) -> Result<FabSliceBeadsReport, String> {
    let check = || if cancelled() { Err("切片已取消") } else { Ok(()) };
    check()?;
    if !req.layer_height_mm.is_finite() || !req.nozzle_mm.is_finite() || !req.infill_pct.is_finite() {
        return Err("Non-finite filament slice parameters".into());
    }
    if mesh.verts.iter().flatten().any(|v| !v.is_finite())
        || mesh.tris.iter().flatten().any(|&i| i as usize >= mesh.verts.len()) {
        return Err("Invalid filament mesh coordinates or indices".into());
    }
    std::fs::create_dir_all(req.out_dir)
        .map_err(|e| format!("create_dir_all {}: {e}", req.out_dir.display()))?;

    configure_planner();

    mesh.weld();
    mesh.fix_orientation();
    check()?;
    if mesh.tris.is_empty() {
        return Err(format!(
            "Input mesh {} contains 0 triangles",
            req.input_mesh_path.display()
        ));
    }

    let (lo, hi) = mesh.bbox();
    let placement = BedPlacement::new(lo, hi, deg)?;
    let [dx_span, dy_span, dz_span] = placement.span_mm.map(|d| d.max(0.1));
    if dx_span > BUILD_EDGE_MM || dy_span > BUILD_EDGE_MM || dz_span > BUILD_EDGE_MM {
        return Err(format!(
            "{} exceeds the {BUILD_EDGE_MM} mm build volume at full size ({dx_span:.2} × {dy_span:.2} × {dz_span:.2} mm)",
            req.part_id
        ));
    }

    for p in &mut mesh.verts {
        *p = placement.point(*p);
    }
    let (blo, bhi) = mesh.bbox();

    let layer_h = req.layer_height_mm.clamp(0.08, 0.40);
    let nozzle = req.nozzle_mm.clamp(0.20, 0.80);
    let infill_pct = req.infill_pct.clamp(0.0, 100.0);
    let wall_loops = req.wall_loops.clamp(1, 6);
    let pattern = normalize_infill_pattern(req.infill_pattern);

    let preset = filament(material)?;
    let job = build_fab_job(
        layer_h,
        nozzle,
        infill_pct,
        pattern,
        wall_loops,
        req.support_enabled,
        tree_support,
        material,
        &preset,
    );
    fab_tp::check(&job).map_err(|e| format!("makepad-fab-toolpath check failed: {e}"))?;

    let obj = ObjectInput {
        name: req.part_id.to_string(),
        source: Box::new(MeshSource::new(mesh)),
        filament: 0,
        overrides: Vec::new(),
    };

    check()?;
    stage(SliceStage::Planning);
    let ctl = fab_tp::par::Ctl { cancel: Some(cancelled), ..Default::default() };
    let mut toolpaths = fab_tp::generate_ctl(ctl, &[obj], &job).map_err(|_| "切片已取消")?;
    check()?;
    // The planner retains zero-width sections for analysis. They can occur
    // between a support plane and the first printable model cross-section.
    // Feed only material-bearing levels to both writers, preserving each
    // absolute Z and thickness. Never remap embedded items or nonplanar moves.
    if toolpaths.np_blocks.is_empty() && toolpaths.objects.iter().all(|o| o.embeds.is_empty()) {
        toolpaths
            .layers
            .retain(|layer| layer.objects.iter().any(|part| part.has_paths()));
        for (i, layer) in toolpaths.layers.iter_mut().enumerate() {
            layer.index = i;
        }
    }
    if toolpaths.layers.is_empty() {
        return Err(format!(
            "makepad-fab-toolpath produced 0 layers for {}",
            req.part_id
        ));
    }

    stage(SliceStage::Writing);
    let gcode_out = gcode_writer::write(&toolpaths, &job, "Solid Studio 3.0 (Makepad Fab)", cancelled);
    // The writer may return a partial timeline when stopped.
    check()?;

    stage(SliceStage::Encoding);
    // Extract SBD1 BeadSeg records directly from real `makepad-fab-gcode` MoveRecords.
    let mut beads: Vec<Sbd1BeadSeg> = Vec::with_capacity(gcode_out.timeline.move_count());
    let mut role_counts = FabBeadRoleCounts::default();
    let mut layer_move_counts: Vec<u32> = Vec::new();
    let mut printed = vec![false; toolpaths.layers.len()];
    let mut bead_min = [f32::MAX; 3];
    let mut bead_max = [f32::MIN; 3];

    // P1-12: Include Layer 0 (`m.layer == 0` when extrusion/print move is present) so every G-code layer
    // has matching SBD1 extruded beads (`bead_layers_with_extrusion == advertised_layers == gcode_layers`).
    let min_print_layer = gcode_out
        .timeline
        .moves()
        .filter(|m| classify_move(m).map(|(k, _)| k == 0).unwrap_or(false))
        .map(|m| m.layer)
        .min()
        .unwrap_or(0);

    for (index, m) in gcode_out.timeline.moves().enumerate() {
        if index % 4096 == 0 {
            check()?;
        }
        let Some((kind_u8, role_u8)) = classify_move(m) else {
            continue;
        };
        if m.layer < min_print_layer {
            continue;
        }
        let dx = m.p1[0] - m.p0[0];
        let dy = m.p1[1] - m.p0[1];
        let dz = m.p1[2] - m.p0[2];
        let seg_len2 = dx * dx + dy * dy + dz * dz;
        if seg_len2 < 1e-8 {
            continue;
        }

        let li = (m.layer - min_print_layer) as usize;
        if li >= layer_move_counts.len() {
            layer_move_counts.resize(li + 1, 0);
        }
        if kind_u8 == 0 {
            *printed.get_mut(li).ok_or("Unexpected extrusion layer")? = true;
        }
        // SBD1 v1 readers use 0xffff as the saturated ordinal. All records
        // remain in timeline order. Reconstruct the full ordinal per layer
        // on read so a dense first layer never loses its tail.
        let move_in_layer = layer_move_counts[li].min(u16::MAX as u32) as u16;
        layer_move_counts[li] = layer_move_counts[li].saturating_add(1);

        let width_mm = if kind_u8 == 0 {
            if m.width > 0.01 {
                m.width
            } else {
                nozzle * 1.05
            }
        } else {
            0.0
        };
        let height_mm = if m.height > 0.01 { m.height } else { layer_h };
        let speed_mm_s = m.f_cmd.max(m.v_cruise).round().clamp(1.0, 65535.0) as u16;

        if kind_u8 == 0 {
            for p in [m.p0, m.p1] {
                for k in 0..3 {
                    bead_min[k] = bead_min[k].min(p[k]);
                    bead_max[k] = bead_max[k].max(p[k]);
                }
            }
        }

        match role_u8 {
            0 => role_counts.outer_wall += 1,
            1 => role_counts.inner_wall += 1,
            2 => role_counts.infill += 1,
            3 => role_counts.support += 1,
            4 => role_counts.travel += 1,
            5 => role_counts.top_bottom += 1,
            _ => role_counts.skirt_brim += 1,
        }

        beads.push(Sbd1BeadSeg {
            p0: m.p0,
            p1: m.p1,
            width_mm,
            height_mm,
            layer_idx: li.min(u16::MAX as usize) as u16,
            move_in_layer,
            role: role_u8,
            kind: kind_u8,
            speed_mm_s,
        });
    }

    if bead_min[0] == f32::MAX {
        bead_min = [blo[0] as f32, blo[1] as f32, blo[2] as f32];
        bead_max = [bhi[0] as f32, bhi[1] as f32, bhi[2] as f32];
    }

    let layer_count = toolpaths.layers.len() as u32;
    if layer_move_counts.len() != layer_count as usize
        || role_counts.outer_wall == 0
        || !printed.iter().all(|x| *x)
    {
        return Err(format!(
            "Printable layer and toolpath counts disagree ({} of {layer_count} levels extrude material)",
            printed.iter().filter(|x| **x).count()
        ));
    }
    let total_moves = beads.len() as u32;

    let safe_id = sanitize_stem(req.part_id);
    let beads_path = req.out_dir.join(format!("{}.beads", safe_id));
    let gcode_path = req.out_dir.join(format!("{}.gcode", safe_id));
    let gcode_3mf_path = req.out_dir.join(format!("{}.gcode.3mf", safe_id));

    check()?;
    let sbd1_bytes = encode_sbd1(layer_count, layer_h, nozzle, bead_min, bead_max, &beads);
    let beads_sha256 = sha256_hex(&sbd1_bytes);
    check()?;
    atomic_write(&beads_path, &sbd1_bytes)?;
    let beads_size_bytes = sbd1_bytes.len() as u64;
    drop(beads);
    drop(sbd1_bytes);
    let gcode_3mf_sha256 = if export {
        // P1-12: Normalize G-code header filament volume units (makepad-fab-gcode emits mm^3 labeled as cm^3; convert /1000.0!).
        let fixed_gcode_text = normalize_gcode_filament_cm3_header(&gcode_out.text);
        drop(gcode_out.text);
        atomic_write(&gcode_path, fixed_gcode_text.as_bytes())?;

        // Package genuine Bambu-compatible `.gcode.3mf` via real `makepad-fab-package::build`!
        let layer_filaments = gcode_writer::layer_sets(&toolpaths);
        let plate_obj = PlateObject {
            identify_id: 100,
            name: req.part_id.to_string(),
            bbox: [blo[0], blo[1], bhi[0], bhi[1]],
            area: ((bhi[0] - blo[0]) * (bhi[1] - blo[1])).max(1.0),
        };
        let moves_refs: Vec<MovesRef<'_>> = gcode_out
            .timeline
            .parts
            .iter()
            .map(|chunk| MovesRef::Records(chunk.as_slice()))
            .collect();
        let timestamp = solid_geometry::timestamp::now_utc();
        let pkg_input = PackageInput {
            job: &job,
            gcode: &fixed_gcode_text,
            stats: &gcode_out.stats,
            moves: moves_refs,
            objects: std::slice::from_ref(&plate_obj),
            layer_filaments: &layer_filaments,
            client_version: "0.6.0",
            application: "Solid Studio 3.0 (Makepad Fab)",
            printer_model_id: "BL-P001",
            date: &timestamp[..10],
        };
        let g3mf_bytes =
            fab_pkg::build(&pkg_input).map_err(|e| format!("makepad-fab-package build failed: {e}"))?;
        let gcode_3mf_sha256 = sha256_hex(&g3mf_bytes);
        atomic_write(&gcode_3mf_path, &g3mf_bytes)?;
        gcode_3mf_sha256
    } else {
        String::new()
    };

    // Recompute exact filament volume & mass consistent with fixed G-code header.

    let filament_g_raw: f64 = gcode_out.stats.filament_g.iter().sum();
    let filament_g = if filament_g_raw > 0.01 {
        (filament_g_raw * 100.0).round() / 100.0
    } else {
        let fil_mm: f64 = gcode_out.stats.filament_mm.iter().sum();
        let vol_cm3 = fil_mm * std::f64::consts::PI * (1.75_f64 * 0.5).powi(2) / 1000.0;
        ((vol_cm3 * preset.density_g_cm3) * 100.0).round() / 100.0
    };
    let print_time_min = ((gcode_out.stats.total_time / 60.0).max(0.5) * 10.0).round() / 10.0;
    let material_cost_cny = ((filament_g * preset.price_per_kg / 1000.) * 100.0).round() / 100.0;

    Ok(FabSliceBeadsReport {
        slicer_engine: "makepad-fab-slicer+toolpath+gcode".to_string(),
        part_id: req.part_id.to_string(),
        beads_path: beads_path.display().to_string(),
        beads_size_bytes,
        beads_sha256,
        gcode_path: if export {
            gcode_path.display().to_string()
        } else {
            String::new()
        },
        gcode_3mf_path: if export {
            gcode_3mf_path.display().to_string()
        } else {
            String::new()
        },
        gcode_3mf_sha256,
        layer_count,
        total_moves,
        layer_move_counts,
        filament_g,
        print_time_min,
        material_cost_cny,
        has_overhang_supports: role_counts.support > 0,
        infill_pattern: pattern.to_string(),
        layer_height_mm: layer_h,
        nozzle_mm: nozzle,
        bbox_min_mm: bead_min,
        bbox_max_mm: bead_max,
        role_counts,
    })
}

/// Encode exact `SBD1` v1 binary buffer (`48 + beads.len() * 40` bytes, little-endian).
pub fn encode_sbd1(
    layer_count: u32,
    layer_height_mm: f32,
    nozzle_mm: f32,
    bbox_min: [f32; 3],
    bbox_max: [f32; 3],
    beads: &[Sbd1BeadSeg],
) -> Vec<u8> {
    let mut buf = Vec::with_capacity(SBD1_HEADER_BYTES + beads.len() * SBD1_RECORD_BYTES);
    buf.extend_from_slice(SBD1_MAGIC);
    buf.extend_from_slice(&SBD1_VERSION.to_le_bytes());
    buf.extend_from_slice(&layer_count.to_le_bytes());
    buf.extend_from_slice(&(beads.len() as u32).to_le_bytes());
    buf.extend_from_slice(&layer_height_mm.to_le_bytes());
    buf.extend_from_slice(&nozzle_mm.to_le_bytes());
    for v in bbox_min {
        buf.extend_from_slice(&v.to_le_bytes());
    }
    for v in bbox_max {
        buf.extend_from_slice(&v.to_le_bytes());
    }
    debug_assert_eq!(buf.len(), SBD1_HEADER_BYTES);

    for b in beads {
        for v in b.p0 {
            buf.extend_from_slice(&v.to_le_bytes());
        }
        for v in b.p1 {
            buf.extend_from_slice(&v.to_le_bytes());
        }
        buf.extend_from_slice(&b.width_mm.to_le_bytes());
        buf.extend_from_slice(&b.height_mm.to_le_bytes());
        buf.extend_from_slice(&b.layer_idx.to_le_bytes());
        buf.extend_from_slice(&b.move_in_layer.to_le_bytes());
        buf.push(b.role);
        buf.push(b.kind);
        buf.extend_from_slice(&b.speed_mm_s.to_le_bytes());
    }
    debug_assert_eq!(buf.len(), SBD1_HEADER_BYTES + beads.len() * SBD1_RECORD_BYTES);
    buf
}

fn classify_move(m: &MoveRecord) -> Option<(u8, u8)> {
    match m.kind {
        MoveKind::Extrude => {
            let role = match m.role {
                Role::OuterWall | Role::OverhangWall => 0,
                Role::InnerWall | Role::GapFill | Role::FloatingVerticalShell => 1,
                Role::SparseInfill => 2,
                Role::Support | Role::SupportInterface | Role::SupportTransition => 3,
                Role::TopSurface
                | Role::BottomSurface
                | Role::InternalSolidInfill
                | Role::Bridge
                | Role::InternalBridge
                | Role::Ironing => 5,
                Role::Skirt | Role::Brim | Role::PrimeTower | Role::Flush | Role::None | Role::Custom => 6,
            };
            Some((0, role))
        }
        MoveKind::Travel | MoveKind::Wipe => Some((1, 4)),
        MoveKind::ZHop | MoveKind::Retract | MoveKind::Unretract => Some((2, 4)),
        _ => None,
    }
}

fn normalize_infill_pattern(raw: &str) -> &'static str {
    match raw.trim().to_ascii_lowercase().as_str() {
        "grid" => "grid",
        "triangles" | "triangle" => "triangles",
        "cubic" => "cubic",
        "honeycomb" => "honeycomb",
        "zig-zag" | "zigzag" | "rectilinear" => "zig-zag",
        _ => "gyroid",
    }
}

pub use solid_geometry::printing::{filament, Filament};

#[allow(clippy::too_many_arguments)]
fn build_fab_job(
    layer_h: f32,
    nozzle: f32,
    infill_pct: f32,
    pattern: &str,
    wall_loops: usize,
    support_enabled: bool,
    tree_support: bool,
    material: &str,
    preset: &Filament,
) -> Job {
    let mut cfg = Config::new();
    // Seed all documented defaults from makepad-fab-settings' option table.
    for def in makepad_fab_settings::options::options().defs.values() {
        if !def.default.is_empty() && def.default != "nil" {
            let val = makepad_fab_settings::config::parse_text(&def.key, &def.default);
            cfg.set(&def.key, val);
        }
    }

    let lw = format!("{:.2}", nozzle * 1.05);
    let lh_s = format!("{:.2}", layer_h);
    let noz_s = format!("{:.2}", nozzle);
    let pct_s = format!("{:.0}%", infill_pct);
    let wl_s = wall_loops.to_string();

    for (k, v) in [
        ("machine_start_gcode", fallback::START),
        ("machine_end_gcode", fallback::END),
        ("layer_change_gcode", fallback::LAYER),
        ("gcode_flavor", "marlin2"),
        ("printable_area", "0x0,256x0,256x256,0x256"),
        ("printable_height", "256"),
        ("curr_bed_type", "Textured PEI Plate"),
        ("layer_height", lh_s.as_str()),
        ("initial_layer_print_height", lh_s.as_str()),
        ("line_width", lw.as_str()),
        ("outer_wall_line_width", lw.as_str()),
        ("inner_wall_line_width", lw.as_str()),
        ("sparse_infill_line_width", lw.as_str()),
        ("internal_solid_infill_line_width", lw.as_str()),
        ("top_surface_line_width", lw.as_str()),
        ("initial_layer_line_width", lw.as_str()),
        ("wall_loops", wl_s.as_str()),
        ("top_shell_layers", "3"),
        ("bottom_shell_layers", "3"),
        ("top_shell_thickness", "0.6"),
        ("bottom_shell_thickness", "0.6"),
        ("sparse_infill_density", pct_s.as_str()),
        ("sparse_infill_pattern", pattern),
        ("top_surface_pattern", "monotonicline"),
        ("bottom_surface_pattern", "monotonic"),
        ("internal_solid_infill_pattern", "monotonic"),
        ("wall_generator", "classic"),
        ("enable_support", if support_enabled { "1" } else { "0" }),
        ("support_type", if tree_support { "tree(auto)" } else { "normal(auto)" }),
        ("support_style", if tree_support { "tree_organic" } else { "default" }),
        ("support_threshold_angle", "30"),
        ("support_top_z_distance", "0.2"),
        ("support_bottom_z_distance", "0.2"),
        ("support_object_xy_distance", "0.35"),
        ("support_interface_top_layers", "2"),
        ("support_base_pattern", "rectilinear"),
        ("support_interface_pattern", "rectilinear"),
        ("support_base_pattern_spacing", "2.5"),
        ("support_interface_spacing", "0.5"),
        ("brim_type", "no_brim"),
        ("skirt_loops", "0"),
        ("outer_wall_speed", "120"),
        ("inner_wall_speed", "180"),
        ("sparse_infill_speed", "200"),
        ("internal_solid_infill_speed", "180"),
        ("top_surface_speed", "120"),
        ("bridge_speed", "50"),
        ("gap_infill_speed", "120"),
        ("support_speed", "120"),
        ("support_interface_speed", "80"),
        ("initial_layer_speed", "45"),
        ("initial_layer_infill_speed", "65"),
        ("travel_speed", "350"),
        ("travel_speed_z", "12"),
        // Stay within both motion modes supplied by the installed Fab
        // profile. M204 used to request 4000–8000 against 1500/1250.
        ("default_acceleration", "1250"),
        ("outer_wall_acceleration", "1250"),
        ("inner_wall_acceleration", "1250"),
        ("initial_layer_acceleration", "1000"),
        ("travel_acceleration", "1250"),
        ("bridge_acceleration", "50%"),
        ("retraction_length", "0.8"),
        ("retraction_speed", "30"),
        ("deretraction_speed", "30"),
        ("retraction_minimum_travel", "1.0"),
        ("z_hop", "0.4"),
        ("filament_diameter", "1.75"),
        ("filament_density", preset.density),
        ("filament_type", material),
        ("filament_colour", "#EB8A34"),
        ("filament_ids", material),
        ("filament_flow_ratio", "0.98"),
        ("initial_layer_flow_ratio", "1.0"),
        ("filament_max_volumetric_speed", "16"),
        // This virtual tray accepts only the selected preset's setpoint.
        // A generic PLA range would contradict the CF presets.
        ("nozzle_temperature_range_low", preset.hotend),
        ("nozzle_temperature_range_high", preset.hotend),
        ("nozzle_temperature", preset.hotend),
        ("nozzle_temperature_initial_layer", preset.hotend),
        ("textured_plate_temp", preset.bed),
        ("textured_plate_temp_initial_layer", preset.bed),
        ("bed_temperature_initial_layer_single", preset.bed),
        ("nozzle_volume_type", "Standard"),
        ("extruder_type", "Direct"),
        ("timelapse_type", "0"),
        ("filament_map_mode", "Auto For Flushes"),
        ("machine_load_filament_time", "20"),
    ] {
        cfg.set_str(k, v);
    }
    cfg.set_str("printer_model", "Bambu Lab X1 Carbon");
    cfg.set_str("printer_variant", &noz_s);
    cfg.set_str(
        "printer_settings_id",
        &format!("Bambu Lab X1 Carbon {noz_s} nozzle"),
    );
    cfg.set_vec("filament_cost", vec![preset.price_per_kg.to_string()]);
    cfg.set_vec("filament_settings_id", vec![material.to_owned()]);
    cfg.set_vec("nozzle_diameter", vec![noz_s]);
    cfg.set_vec("filament_map", vec!["1".to_string()]);
    Job::new(cfg)
}

mod plate_archive;
pub use plate_archive::MAX_PLATE_BYTES;
pub use fab_printer_link as printer_link;

/// Use the independent virtual machine and tray configuration, never the
/// machine limits declared by the file under review.
pub fn check_virtual_package(
    bytes: Vec<u8>,
    name: &str,
    material: &str,
    nozzle: f32,
    layer_height: f32,
) -> Result<(printer_link::VirtualSetup, printer_link::PrintJob), String> {
    use printer_link::safety::{validate_job, MachineProfile};
    use printer_link::{model::TrayId, PrintJob, VirtualSetup, VirtualTray};
    plate_archive::preflight(&bytes)?;
    let preset = filament(material)?;
    if !(0.2..=0.8).contains(&nozzle) {
        return Err(format!("Unsupported nozzle {nozzle}"));
    }
    let cfg = build_fab_job(0.2, nozzle, 20., "grid", 2, false, false, material, &preset).cfg;
    let get = |key: &str| cfg.get(key).map(|v| v.as_vec()).unwrap_or_default();
    let profile = MachineProfile::from_settings(&get, vec![]).map_err(|e| e.message())?;
    let job = validate_job(bytes, &profile, name).map_err(|e| e.message())?;
    let facts = job.facts();
    if facts.moves == 0
        || facts.filaments.len() != 1
        || facts.filaments[0].kind != material
        || !layer_height.is_finite()
        || layer_height <= 0.
        || (facts.first_layer_z - f64::from(layer_height)).abs() > 0.001
        || facts.nozzle_diameters.len() != 1
        || (facts.nozzle_diameters[0] - f64::from(nozzle)).abs() > 0.001
        || job.config_value("printer_model") != Some("Bambu Lab X1 Carbon")
        || job.config_value("filament_type") != Some(material)
        || job.config_value("filament_settings_id") != Some(material)
        || job.config_value("filament_map") != Some("1")
        || [
            "nozzle_temperature",
            "nozzle_temperature_initial_layer",
            "nozzle_temperature_range_high",
            "nozzle_temperature_range_low",
        ]
        .into_iter()
        .any(|key| job.config_value(key) != Some(preset.hotend))
        || job.config_value("textured_plate_temp") != Some(preset.bed)
    {
        return Err(format!("{name} · 虚拟机型、喷嘴、耗材或首层高度不匹配"));
    }
    let tray = TrayId { ams: 0, slot: 0 };
    let setup = VirtualSetup {
        name: "Solid Studio · 虚拟 X1C".into(),
        model: "Bambu Lab X1 Carbon".into(),
        numbered_heads: false,
        nozzle_diameters: vec![f64::from(nozzle)],
        trays: vec![VirtualTray {
            head: 0,
            id: tray,
            material: Some(material.into()),
            colour: Some(0xEB8A34),
        }],
    };
    let print = PrintJob {
        job,
        trays: vec![Some(tray)],
        used: vec![0],
        options: Default::default(),
    };
    if let Some(reason) = printer_link::job::preflight(&printer_link::virtual_link::report(&setup), &print) {
        return Err(reason);
    }
    Ok((setup, print))
}

fn sha256_hex(bytes: &[u8]) -> String {
    let mut h = Sha256::new();
    h.update(bytes);
    format!("{:x}", h.finalize())
}

fn sanitize_stem(s: &str) -> String {
    let mut out: String = s
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || c == '_' || c == '-' {
                c
            } else {
                '_'
            }
        })
        .collect();
    if out.is_empty() {
        out = "part".to_string();
    }
    out
}

fn atomic_write(target: &Path, bytes: &[u8]) -> Result<(), String> {
    let fname = target
        .file_name()
        .map(|s| s.to_string_lossy().to_string())
        .unwrap_or_else(|| "out.bin".to_string());
    static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);
    let tmp = target.with_file_name(format!(
        ".{fname}.{}.{}.tmp",
        std::process::id(),
        NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
    ));
    std::fs::write(&tmp, bytes).map_err(|e| format!("write {}: {e}", tmp.display()))?;
    std::fs::rename(&tmp, target).map_err(|e| {
        let _ = std::fs::remove_file(&tmp);
        format!("rename {}: {e}", target.display())
    })
}

/// P1-12: Normalize `makepad-fab-gcode` header line `; total filament volume [cm^3] : ...`
/// (upstream emits mm^3 labeled as cm^3; recompute exact cm^3 from filament length & diameter).
fn normalize_gcode_filament_cm3_header(text: &str) -> String {
    let mut length_mm: Option<f64> = None;
    let mut diam_mm: f64 = 1.75;
    for line in text.lines() {
        let t = line.trim();
        if let Some(rest) = t.strip_prefix("; total filament length [mm]") {
            if let Some((_, val)) = rest.split_once(':') {
                length_mm = val.trim().parse::<f64>().ok();
            }
        } else if let Some(rest) = t.strip_prefix("; filament_diameter") {
            if let Some((_, val)) = rest.split_once(':') {
                if let Ok(d) = val.trim().parse::<f64>() {
                    if d > 0.5 && d < 5.0 {
                        diam_mm = d;
                    }
                }
            }
        }
    }
    let Some(len) = length_mm else {
        return text.to_string();
    };
    let exact_cm3 = len * std::f64::consts::PI * (diam_mm * 0.5).powi(2) / 1000.0;
    let mut out = String::with_capacity(text.len());
    for line in text.lines() {
        if line.trim_start().starts_with("; total filament volume [cm^3]") {
            out.push_str(&format!("; total filament volume [cm^3] : {:.4}\n", exact_cm3));
        } else {
            out.push_str(line);
            out.push('\n');
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fdm_planner_respects_cpu_limits_and_explicit_serial_execution() {
        assert_eq!(planner_threads(16, None), 4);
        assert_eq!(planner_threads(2, None), 2);
        assert_eq!(planner_threads(16, Some(1)), 1);
        assert_eq!(planner_threads(2, Some(6)), 2);
        assert_eq!(planner_threads(16, Some(0)), 4);
        assert_eq!(planner_threads(16, Some(32)), 6);
    }

    fn block(length: f64) -> Mesh {
        Mesh {
            verts: vec![
                [0., 0., 0.],
                [length, 0., 0.],
                [length, 8., 0.],
                [0., 8., 0.],
                [0., 0., 4.],
                [length, 0., 4.],
                [length, 8., 4.],
                [0., 8., 4.],
            ],
            tris: vec![
                [0, 2, 1],
                [0, 3, 2],
                [4, 5, 6],
                [4, 6, 7],
                [0, 1, 5],
                [0, 5, 4],
                [1, 2, 6],
                [1, 6, 5],
                [2, 3, 7],
                [2, 7, 6],
                [3, 0, 4],
                [3, 4, 7],
            ],
            paint: Vec::new(),
        }
    }

    #[test]
    fn invalid_slice_inputs_fail_before_planning() {
        let mut req = FabSliceRequest {
            part_id:"invalid",input_mesh_path:Path::new("invalid.stl"),out_dir:Path::new("unused"),
            layer_height_mm:0.2,nozzle_mm:0.4,infill_pct:20.,infill_pattern:"grid",wall_loops:2,support_enabled:false,
        };
        let mut mesh=block(12.);
        mesh.verts[0][0]=f64::INFINITY;
        assert!(slice(&req,mesh,"PLA+",true).is_err());
        req.layer_height_mm=f32::NAN;
        assert!(slice(&req,block(12.),"PLA+",true).is_err());
        req.layer_height_mm=0.2;
        req.infill_pct=f32::INFINITY;
        assert!(slice(&req,block(12.),"PLA+",true).is_err());
        req.infill_pct=20.;
        req.nozzle_mm=f32::NAN;
        assert!(slice(&req,block(12.),"PLA+",true).is_err());
    }

    #[test]
    fn fab_refuses_wrong_trays_limits_and_layers_on_all_materials() {
        use printer_link::safety::{check_gcode, MachineProfile};
        let root = std::env::temp_dir().join(format!("studio_verify_fab_{}", std::process::id()));
        let baseline = printer_link::entry_counts();
        for (i, material) in ["PLA+", "PETG", "PETG-CF", "PA12-CF"].into_iter().enumerate() {
            let preset = filament(material).unwrap();
            let nozzle = if i % 2 == 0 { 0.4 } else { 0.6 };
            let req = FabSliceRequest {
                part_id: "units",
                input_mesh_path: Path::new("units.stl"),
                out_dir: &root,
                layer_height_mm: 0.2,
                nozzle_mm: nozzle,
                infill_pct: 20.,
                infill_pattern: "grid",
                wall_loops: 2,
                support_enabled: false,
            };
            let r = slice(&req, block(16.), material, true).unwrap();
            let bytes = std::fs::read(&r.gcode_3mf_path).unwrap();
            let (setup, job) = check_virtual_package(bytes.clone(), "units", material, nozzle, 0.2).unwrap();
            assert_eq!(setup.trays[0].material.as_deref(), Some(material));
            assert_eq!(job.job.facts().first_layer_z, 0.2);
            let gc = std::fs::read_to_string(&r.gcode_path).unwrap();
            let cfg = build_fab_job(0.20, nozzle, 20., "grid", 2, false, false, material, &preset).cfg;
            let lookup = |key: &str| cfg.get(key).map(|v| v.as_vec()).unwrap_or_default();
            let profile = MachineProfile::from_settings(&lookup, vec![]).unwrap();
            let invalid = gc.replacen("M204 S1250", "M204 S8000", 1);
            assert!(invalid != gc && check_gcode(&invalid, &profile).unwrap_err().has("limit"));
            let invalid = gc.replacen(&format!("M104 S{}", preset.hotend), "M104 S999", 1);
            assert!(invalid != gc && check_gcode(&invalid, &profile).unwrap_err().has("temperature"));
            let other = if material == "PLA+" { "PETG" } else { "PLA+" };
            assert!(check_virtual_package(bytes.clone(), "units", other, nozzle, 0.2).is_err());
            assert!(check_virtual_package(bytes.clone(), "units", material, 0.8, 0.2).is_err());
            assert!(check_virtual_package(bytes, "units", material, nozzle, 0.16).is_err());
        }
        assert_eq!(printer_link::entry_counts(), baseline);
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn fdm_cancelled_preview_never_publishes_partial_paths() {
        use std::sync::atomic::{AtomicUsize, Ordering};
        let out = std::env::temp_dir().join(format!("solid_fab_stop_{}", std::process::id()));
        let req = FabSliceRequest {
            part_id: "cancel",
            input_mesh_path: Path::new("cancel.stl"),
            out_dir: &out,
            layer_height_mm: 0.20,
            nozzle_mm: 0.4,
            infill_pct: 25.,
            infill_pattern: "grid",
            wall_loops: 2,
            support_enabled: false,
        };
        let calls = AtomicUsize::new(0);
        let stop = || calls.fetch_add(1, Ordering::Relaxed) >= 2;
        assert!(matches!(preview_oriented(&req, block(16.), "PLA+", 0, &stop),
            Err(reason) if reason.contains("取消")));
        assert_eq!(std::fs::read_dir(&out).unwrap().count(), 0);
        let stages = std::cell::RefCell::new(Vec::new());
        let complete = preview_with_progress(&req, block(16.), "PLA+", 0, &|| false, &|stage| {
            stages.borrow_mut().push(stage);
        }).unwrap();
        assert_eq!(stages.into_inner(), [SliceStage::Planning, SliceStage::Writing, SliceStage::Encoding]);
        assert_eq!(complete.layer_count, 20);
        let bytes = std::fs::read(&complete.beads_path).unwrap();
        assert!(preview_oriented(&req, block(16.), "PLA+", 0, &|| true).is_err());
        assert_eq!(std::fs::read(&complete.beads_path).unwrap(), bytes);
        std::fs::remove_dir_all(out).unwrap();
    }

    #[test]
    fn orientation_changes_real_layers_and_preserves_the_full_size() {
        let out = std::env::temp_dir().join(format!("solid_fab_compare_{}", std::process::id()));
        let req = FabSliceRequest {
            part_id: "plate",
            input_mesh_path: Path::new("plate.stl"),
            out_dir: &out,
            layer_height_mm: 0.20,
            nozzle_mm: 0.4,
            infill_pct: 25.,
            infill_pattern: "gyroid",
            wall_loops: 2,
            support_enabled: true,
        };
        let normal = slice(&req, block(16.), "PLA+", false).unwrap();
        assert_eq!(normal.layer_count, 20);
        let vertical = slice_oriented(&req, block(16.), "PLA+", true, 90).unwrap();
        assert_eq!(vertical.layer_count, 80);
        let bytes = std::fs::read(&vertical.beads_path).unwrap();
        assert_eq!(
            bytes.len(),
            SBD1_HEADER_BYTES + vertical.total_moves as usize * SBD1_RECORD_BYTES
        );
        assert_eq!(&bytes[..4], b"SBD1");
        assert_ne!(vertical.beads_sha256, normal.beads_sha256);
        assert!(Path::new(&vertical.gcode_3mf_path).is_file());
        assert!(slice_oriented(&req, block(16.), "PLA+", true, 45).is_err());
        assert!(slice(&req, block(320.), "PLA+", true)
            .unwrap_err()
            .contains("256 mm"));
        assert_eq!(std::fs::read(&vertical.beads_path).unwrap(), bytes);
        assert_eq!(vertical_axis([12., 20., 4.], 90), Ok(1));
        std::fs::remove_dir_all(out).unwrap();
    }

    #[test]
    fn multi_part_plate_with_organic_tree_supports_exports_valid_gcode_3mf() {
        let out = std::env::temp_dir().join(format!("solid_fab_tree_plate_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&out);
        let box_at = |lo: [f64; 3], hi: [f64; 3]| -> Mesh {
            let verts = vec![
                [lo[0], lo[1], lo[2]],
                [hi[0], lo[1], lo[2]],
                [hi[0], hi[1], lo[2]],
                [lo[0], hi[1], lo[2]],
                [lo[0], lo[1], hi[2]],
                [hi[0], lo[1], hi[2]],
                [hi[0], hi[1], hi[2]],
                [lo[0], hi[1], hi[2]],
            ];
            let tris = vec![
                [0, 2, 1], [0, 3, 2],
                [4, 5, 6], [4, 6, 7],
                [0, 1, 5], [0, 5, 4],
                [2, 3, 7], [2, 7, 6],
                [1, 2, 6], [1, 6, 5],
                [3, 0, 4], [3, 4, 7],
            ];
            Mesh { verts, tris, ..Mesh::default() }
        };
        // Part 1: T-overhang bracket (needs organic tree support under overhang!)
        let stem = solid_geometry::cad_ops::apply_cad_op(
            &[
                [[6.0, 0.0, 0.0], [12.0, 12.0, 0.0], [12.0, 0.0, 0.0]],
                [[6.0, 0.0, 0.0], [6.0, 12.0, 0.0], [12.0, 12.0, 0.0]],
                [[6.0, 0.0, 10.0], [12.0, 0.0, 10.0], [12.0, 12.0, 10.0]],
                [[6.0, 0.0, 10.0], [12.0, 12.0, 10.0], [6.0, 12.0, 10.0]],
                [[6.0, 0.0, 0.0], [12.0, 0.0, 0.0], [12.0, 0.0, 10.0]],
                [[6.0, 0.0, 0.0], [12.0, 0.0, 10.0], [6.0, 0.0, 10.0]],
                [[12.0, 12.0, 0.0], [6.0, 12.0, 0.0], [6.0, 12.0, 10.0]],
                [[12.0, 12.0, 0.0], [6.0, 12.0, 10.0], [12.0, 12.0, 10.0]],
                [[12.0, 0.0, 0.0], [12.0, 12.0, 0.0], [12.0, 12.0, 10.0]],
                [[12.0, 0.0, 0.0], [12.0, 12.0, 10.0], [12.0, 0.0, 10.0]],
                [[6.0, 12.0, 0.0], [6.0, 0.0, 0.0], [6.0, 0.0, 10.0]],
                [[6.0, 12.0, 0.0], [6.0, 0.0, 10.0], [6.0, 12.0, 10.0]],
            ],
            &solid_geometry::cad_ops::CadOp::AddBox {
                min_mm: Some([0.0, 0.0, 7.0]),
                max_mm: Some([22.0, 12.0, 10.0]),
                center_mm: None,
                size_mm: None,
            },
        )
        .unwrap()
        .triangles;
        let mut t_mesh = Mesh::default();
        for t in stem {
            let base = t_mesh.verts.len() as u32;
            for p in t {
                t_mesh.verts.push([f64::from(p[0]), f64::from(p[1]), f64::from(p[2])]);
            }
            t_mesh.tris.push([base, base + 1, base + 2]);
        }

        let parts = vec![
            MultiPlatePart {
                part_id: "overhang_bracket".into(),
                mesh: t_mesh,
                x_mm: 20.0,
                y_mm: 20.0,
                rot_z_deg: 0,
            },
            MultiPlatePart {
                part_id: "spacer_block".into(),
                mesh: box_at([0.0, 0.0, 0.0], [18.0, 14.0, 6.0]),
                x_mm: 60.0,
                y_mm: 20.0,
                rot_z_deg: 90,
            },
        ];

        let rep = slice_multi_part_plate(
            "plate_1",
            &parts,
            &out,
            0.20,
            0.40,
            20.0,
            "gyroid",
            2,
            true,
            true,
            "PETG-CF",
        )
        .expect("multi-part plate with organic tree support must succeed");

        assert!(rep.slicer_engine.contains("tree_organic"));
        assert!(rep.layer_count >= 45);
        assert!(rep.role_counts.support > 0, "Expected real organic tree support beads!");
        assert!(Path::new(&rep.gcode_3mf_path).is_file());
        let g3mf_bytes = std::fs::read(&rep.gcode_3mf_path).unwrap();
        crate::plate_archive::preflight(&g3mf_bytes).expect("valid .gcode.3mf archive");
        std::fs::remove_dir_all(out).unwrap();
    }
}
