//! Layer-by-layer SLA exposure, supports, drainage and peel-force estimates.
//! Both raster masks and laser paths retain a record for every physical layer.
mod drainage;
mod hollow;
mod laser;
mod pose;
mod sld1;
#[cfg(test)]
mod tests;

use drainage::{
    detect_suction_cups, detect_unsupported_islands, punch_drain_holes,
    vent_internal_lattice_micro_pockets,
};
use hollow::build_hollow_and_lattice_grids;
use laser::generate_layer_borders_and_hatches;
pub use pose::{fits_at_tilt, supported_poses, SUPPORTED_TILTS};
use pose::{fits_envelope, tilt_and_seat_triangles};
use sld1::{encode_sld1, publish_sld1};
pub use sld1::{read_sld1, validate_sld1, write_sld1};

#[path = "sla_raster.rs"]
pub mod raster;
use crate::bvh_undercut::{load_tri_mesh_mm, TriMeshMm};
use solid_domain::SlaSliceTilesReport;
use solid_ingest::sha256_file;
use std::path::PathBuf;

/// Exact ASCII magic for `SLD1` binary SLA tile & laser hatch slice files.
pub const SLD1_MAGIC: [u8; 4] = *b"SLD1";
pub const SLD1_VERSION: u32 = 1;

pub const SLD1_FLAG_HOLLOW: u32 = 1 << 0;
pub const SLD1_FLAG_LATTICE: u32 = 1 << 1;
pub const SLD1_FLAG_DRAIN_HOLES: u32 = 1 << 2;
pub const SLD1_FLAG_TOP_DOWN_LASER: u32 = 1 << 3;

pub const RECT_ROLE_WALL: u8 = 0;
pub const RECT_ROLE_LATTICE: u8 = 1;
pub const RECT_ROLE_SUPPORT: u8 = 2;

pub const HATCH_ROLE_OUTER_BORDER: u8 = 0;
pub const HATCH_ROLE_INNER_BORDER: u8 = 1;
pub const HATCH_ROLE_45: u8 = 2;
pub const HATCH_ROLE_135: u8 = 3;
pub const HATCH_ROLE_LATTICE: u8 = 4;

// Internal cell state encoding on the 2D tile grid.
const CELL_EMPTY: u8 = 0;
const CELL_WALL: u8 = 1;
const CELL_LATTICE: u8 = 2;

/// Request parameters for `slice_sla_tiles` (Tool 58).
#[derive(Debug, Clone)]
pub struct SlaSliceTilesRequest {
    pub mesh_path: PathBuf,
    pub part_id: Option<String>,
    pub tilt_deg: f64,
    pub layer_height_mm: f64,
    pub hollow_enabled: bool,
    pub wall_thickness_mm: f64,
    pub lattice_infill: bool,
    pub drain_holes_enabled: bool,
    pub printer_arch: String,
    pub out_sld_path: Option<PathBuf>,
}

impl Default for SlaSliceTilesRequest {
    fn default() -> Self {
        Self {
            mesh_path: PathBuf::new(),
            part_id: None,
            tilt_deg: 35.0,
            layer_height_mm: 0.05,
            hollow_enabled: true,
            wall_thickness_mm: 2.0,
            lattice_infill: true,
            drain_holes_enabled: true,
            printer_arch: "bottom_up_msla".to_string(),
            out_sld_path: None,
        }
    }
}

/// Decoded `SLD1` 64-byte file header.
#[derive(Debug, Clone, PartialEq)]
pub struct Sld1Header {
    pub magic: [u8; 4],
    pub version: u32,
    pub layer_count: u32,
    pub physical_layer_count: u32,
    pub grid_nx: u16,
    pub grid_ny: u16,
    pub tile_pitch_mm: f32,
    pub layer_height_mm: f32,
    pub flags: u32,
    pub bbox_min_mm: [f32; 3],
    pub bbox_max_mm: [f32; 3],
    pub total_rects: u32,
    pub total_hatch_segs: u32,
    pub size_bytes: u64,
}

/// Per-slice directory record (`32` bytes in `SLD1`).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Sld1LayerDesc {
    pub z_mm: f32,
    pub thickness_mm: f32,
    pub area_cm2: f32,
    pub peel_force_n: f32,
    pub rect_offset: u32,
    pub rect_count: u32,
    pub hatch_offset: u32,
    pub hatch_count: u32,
}

/// Compact RLE merged UV exposure tile rectangle (`12` bytes in `SLD1`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Sld1Rect {
    pub x0: u16,
    pub y0: u16,
    pub x1: u16,
    pub y1: u16,
    pub role: u8,
}

/// 2D Laser border or alternating 45°/135° hatch scan vector (`20` bytes in `SLD1`).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Sld1HatchSeg {
    pub x0: f32,
    pub y0: f32,
    pub x1: f32,
    pub y1: f32,
    pub role: u8,
}

/// Full decoded `SLD1` binary payload (for round-trip tests & consumers).
#[derive(Debug, Clone)]
pub struct Sld1FileData {
    pub header: Sld1Header,
    pub layers: Vec<Sld1LayerDesc>,
    pub rects: Vec<Sld1Rect>,
    pub hatches: Vec<Sld1HatchSeg>,
}

/// Normalize `printer_arch` string into canonical `"bottom_up_msla"` or `"top_down_laser"`.
pub fn normalize_printer_arch(arch: &str) -> &'static str {
    let l = arch.trim().to_ascii_lowercase();
    if l.contains("laser") || l.contains("top_down") || l.contains("top-down") || l.contains("355")
    {
        "top_down_laser"
    } else {
        "bottom_up_msla"
    }
}

/// Entry point: load `.stl` or `SM3D` `.meshbin` and run the full pure-Rust SLA Tile + Laser Hatch slicer.
#[allow(clippy::disallowed_types, clippy::disallowed_methods)]
pub fn slice_sla_tiles(req: &SlaSliceTilesRequest) -> Result<SlaSliceTilesReport, String> {
    let t0 = std::time::Instant::now();
    let mesh = load_tri_mesh_mm(&req.mesh_path)?;
    let part_id = req.part_id.clone().unwrap_or_else(|| {
        req.mesh_path
            .file_stem()
            .and_then(|s| s.to_str())
            .unwrap_or("sla_part")
            .to_string()
    });
    let mut rep = slice_sla_tiles_mesh(&mesh, &part_id, req)?;
    rep.mesh_path = req.mesh_path.display().to_string();
    rep.solve_time_ms = t0.elapsed().as_millis() as u64;
    Ok(rep)
}

pub struct SlaJob {
    /// SHA-256 over the entire SLD1 stream, also available without writing a file.
    pub stream_sha256: String,
    pub report: SlaSliceTilesReport,
    pub oriented: Vec<raster::Triangle>,
    pub supports: Vec<raster::Triangle>,
    pub layers: Vec<Sld1LayerDesc>,
    pub rects: Vec<Sld1Rect>,
    pub hatches: Vec<Sld1HatchSeg>,
    pub trapped_per_layer: Vec<usize>,
    pub pockets: Vec<(usize, [f64; 3], f64)>,
}

/// Core pure-Rust SLA Tile + Laser Hatch slicer operating directly on an in-memory `TriMeshMm`.
#[allow(clippy::disallowed_types, clippy::disallowed_methods)]
pub fn slice_sla_tiles_mesh(
    mesh: &TriMeshMm,
    part_id: &str,
    req: &SlaSliceTilesRequest,
) -> Result<SlaSliceTilesReport, String> {
    Ok(prepare_sla_job(mesh, part_id, req)?.report)
}

pub fn prepare_sla_job(
    mesh: &TriMeshMm,
    part_id: &str,
    req: &SlaSliceTilesRequest,
) -> Result<SlaJob, String> {
    let t0 = std::time::Instant::now();
    if !(0.0..=85.).contains(&req.tilt_deg)
        || !(0.01..=0.5).contains(&req.layer_height_mm)
        || (req.hollow_enabled && !(0.5..=10.).contains(&req.wall_thickness_mm))
    {
        return Err("Invalid SLA orientation, layer height or shell thickness".into());
    }
    let arch = normalize_printer_arch(&req.printer_arch);
    let is_laser = arch == "top_down_laser";
    let tilt_deg = req.tilt_deg.clamp(0.0, 85.0);
    let layer_height_mm = if req.layer_height_mm.is_finite() && req.layer_height_mm > 0.0 {
        req.layer_height_mm.clamp(0.01, 0.50)
    } else if is_laser {
        0.10
    } else {
        0.05
    };
    let wall_thickness_mm = if req.wall_thickness_mm.is_finite() && req.wall_thickness_mm > 0.0 {
        req.wall_thickness_mm.clamp(0.5, 10.0)
    } else {
        2.0
    };

    // 1. Rotate mesh by `tilt_deg` around X (+ Z yaw when tilted so build-plate angle == tilt_deg)
    //    and seat lowest vertex at `z = 0.0` while centering XY around `(0, 0)`.
    let (tilted_tris, mesh_min, mesh_max) = tilt_and_seat_triangles(mesh, tilt_deg);
    let span_x = (mesh_max[0] - mesh_min[0]).max(1.0);
    let span_y = (mesh_max[1] - mesh_min[1]).max(1.0);
    let height_z = (mesh_max[2] - mesh_min[2]).max(layer_height_mm);

    if !fits_envelope([span_x, span_y, height_z]) {
        return Err(format!("Oriented SLA envelope {span_x:.2} × {span_y:.2} × {height_z:.2} mm exceeds the selected profile"));
    }
    let physical_layer_count = ((height_z / layer_height_mm - 1e-7).ceil() as u32).max(1);
    let sliced_layers = physical_layer_count as usize;
    let slice_dz = layer_height_mm;
    // Use a bounded working grid only for the internal lattice, vents and
    // connectivity audit. Never resample Z or the external mask outline.
    let limit = (24_000_000. / sliced_layers as f64)
        .sqrt()
        .min(144.)
        .max(24.);
    let pixels = ((span_x.max(span_y) / limit).max(0.10) / raster::PITCH).ceil();
    let tile_pitch_mm = pixels * raster::PITCH;
    let grid_nx = ((span_x / tile_pitch_mm).ceil() as usize + 2).max(6);
    let grid_ny = ((span_y / tile_pitch_mm).ceil() as usize + 2).max(6);
    let grid_min_x = -0.5 * grid_nx as f64 * tile_pitch_mm;
    let grid_min_y = -0.5 * grid_ny as f64 * tile_pitch_mm;
    let bbox_min_mm = mesh_min.map(|x| x as f32);
    let bbox_max_mm = mesh_max.map(|x| x as f32);
    let sections = raster::sections(&tilted_tris, sliced_layers, slice_dz, height_z)?;
    let coarse = raster::Grid {
        nx: grid_nx,
        ny: grid_ny,
        origin: [grid_min_x, grid_min_y],
        pitch: tile_pitch_mm,
    };
    let solid_masks = coarse.masks(&sections)?;
    let mut total_solid_cells = 0usize;
    let cell_vol_cm3 = raster::PITCH * raster::PITCH * slice_dz / 1000.;

    // 4. True 2 mm Hollow Shell Erosion + Open-Cell Hexagonal Honeycomb Lattice.
    let mut tile_grids = build_hollow_and_lattice_grids(
        &solid_masks,
        sliced_layers,
        grid_nx,
        grid_ny,
        grid_min_x,
        grid_min_y,
        tile_pitch_mm,
        slice_dz,
        req.hollow_enabled,
        wall_thickness_mm,
        req.lattice_infill,
    );

    // 5. Suction-Cup / Vacuum-Trap Audit BEFORE drain holes.
    let before_suction = detect_suction_cups(&tile_grids, grid_nx, grid_ny, tile_pitch_mm);
    let suction_cups_before_drain = before_suction.total_suction_cups;

    // 6. Punch up to 2 real Ø4.0 mm drain holes at lowest enclosed cavities when enabled.
    let mut drain_holes_mm: Vec<[f32; 3]> = Vec::new();
    if req.drain_holes_enabled && suction_cups_before_drain > 0 {
        drain_holes_mm = punch_drain_holes(
            &mut tile_grids,
            grid_nx,
            grid_ny,
            grid_min_x,
            grid_min_y,
            tile_pitch_mm,
            slice_dz,
        );
        // Ensure internal open-cell honeycomb ribs never pinch off micro-pockets from the vented cavity
        // (strictly modifies internal `CELL_LATTICE` cells only, never touches `CELL_WALL`).
        vent_internal_lattice_micro_pockets(&mut tile_grids, grid_nx, grid_ny, tile_pitch_mm);
    }

    // 7. Re-audit Suction Cups AFTER drain holes (proving real vacuum relief!).
    let after_suction = detect_suction_cups(&tile_grids, grid_nx, grid_ny, tile_pitch_mm);
    let suction_cups_after_drain = after_suction.total_suction_cups;

    // 8. Unsupported Floating Island Detection (8-connected components with zero 3x3 overlap on L-1).
    let islands = detect_unsupported_islands(
        &tile_grids,
        grid_nx,
        grid_ny,
        grid_min_x,
        grid_min_y,
        tile_pitch_mm,
        slice_dz,
    );
    let island_count = islands.len();

    let (supports, support_tips_mm) = if tilt_deg > 0.0 {
        raster::supports(&tilted_tris, [span_x, span_y], &drain_holes_mm)?
    } else {
        (Vec::new(), Vec::new())
    };
    let support_sections = raster::sections(&supports, sliced_layers, slice_dz, height_z)?;
    let mut support_pixels = 0;
    let mut peak_force_layer = 0;
    let mut max_pixels = 0usize;
    let support_grids = if is_laser && !supports.is_empty() {
        Some(coarse.masks(&support_sections)?)
    } else {
        None
    };
    // Areas, peaks and exposure exports all consume the very same pixel spans.
    let mut wall_tile_count = 0usize;
    let mut lattice_tile_count = 0usize;
    let mut layer_descs: Vec<Sld1LayerDesc> = Vec::with_capacity(sliced_layers);
    let mut all_rects: Vec<Sld1Rect> = Vec::new();
    let mut all_hatches: Vec<Sld1HatchSeg> = Vec::new();
    let mut layer_areas_cm2: Vec<f32> = Vec::with_capacity(sliced_layers);

    let mut peak_layer = 0usize;
    let mut peak_area_cm2 = 0.0_f64;
    let mut peak_peel_force_n = 0.0_f64;

    let cell_area_cm2 = raster::PITCH * raster::PITCH / 100.;
    for l in 0..sliced_layers {
        let layer = raster::layer(
            &coarse,
            &sections[l],
            &support_sections[l],
            &solid_masks[l],
            &tile_grids[l],
        )?;
        total_solid_cells += layer.solid;
        wall_tile_count += layer.wall;
        lattice_tile_count += layer.lattice;
        support_pixels += layer.support;
        let layer_active = layer.wall + layer.lattice + layer.support;
        let grid = &mut tile_grids[l];
        if let Some(post) = &support_grids {
            for (v, &on) in grid.iter_mut().zip(&post[l]) {
                if on != 0 && *v == 0 {
                    *v = CELL_WALL;
                }
            }
        }
        let area_cm2 = (layer_active as f64) * cell_area_cm2;
        let peel_force_n = if is_laser {
            // Top-Down 355nm Laser SLA: no FEP film; only recoater viscous drag (~0.12 N/cm²)
            area_cm2 * 0.12
        } else {
            // Bottom-Up 405nm MSLA: FEP adhesion (~0.85 N/cm²) + vacuum suction cavity drag (~1.2 N/cm² + 1.5 N lip seal)
            area_cm2 * 0.85
                + after_suction.suction_area_cm2_per_layer[l] * 1.2
                + (after_suction.cups_per_layer[l] as f64) * 1.5
        };

        if peel_force_n > peak_peel_force_n {
            peak_peel_force_n = peel_force_n;
            peak_force_layer = l;
        }
        if layer_active > max_pixels {
            max_pixels = layer_active;
            peak_layer = l;
            peak_area_cm2 = area_cm2;
        }
        layer_areas_cm2.push(area_cm2 as f32);
        let rect_offset = all_rects.len() as u32;
        let mut layer_rects = layer.rects;
        let rect_count = layer_rects.len() as u32;
        all_rects.append(&mut layer_rects);

        let hatch_offset = all_hatches.len() as u32;
        let mut layer_hatches = generate_layer_borders_and_hatches(
            grid,
            &after_suction.vented_air[l],
            l,
            grid_nx,
            grid_ny,
            grid_min_x,
            grid_min_y,
            tile_pitch_mm,
        );
        if all_rects.len() > sld1::MAX_RECTS
            || all_hatches.len() + layer_hatches.len() > sld1::MAX_HATCHES
        {
            return Err("SLA job too large for the in-memory preview".into());
        }
        let hatch_count = layer_hatches.len() as u32;
        all_hatches.append(&mut layer_hatches);

        layer_descs.push(Sld1LayerDesc {
            z_mm: ((l as f64 + 0.5) * slice_dz) as f32,
            thickness_mm: slice_dz as f32,
            area_cm2: area_cm2 as f32,
            peel_force_n: peel_force_n as f32,
            rect_offset,
            rect_count,
            hatch_offset,
            hatch_count,
        });
    }

    if total_solid_cells == 0 {
        return Err("No exposed pixels in SLA job".into());
    }
    let solid_volume_cm3 = total_solid_cells as f64 * cell_vol_cm3;
    let total_active_cells = wall_tile_count + lattice_tile_count;
    let hollow_volume_cm3 = (total_active_cells as f64) * cell_vol_cm3;
    let resin_savings_pct = if solid_volume_cm3 > 1e-9 {
        (((solid_volume_cm3 - hollow_volume_cm3) / solid_volume_cm3) * 100.0).clamp(0.0, 99.0)
    } else {
        0.0
    };

    // 10. Optional compact binary `SLD1` serialization + SHA-256 verification.
    let mut flags = 0u32;
    if req.hollow_enabled {
        flags |= SLD1_FLAG_HOLLOW;
    }
    if req.lattice_infill && req.hollow_enabled {
        flags |= SLD1_FLAG_LATTICE;
    }
    if req.drain_holes_enabled {
        flags |= SLD1_FLAG_DRAIN_HOLES;
    }
    if is_laser {
        flags |= SLD1_FLAG_TOP_DOWN_LASER;
    }

    let (hdr, stream) = encode_sld1(
        physical_layer_count,
        raster::RES_X,
        raster::RES_Y,
        raster::PITCH as f32,
        layer_height_mm as f32,
        flags,
        [
            -(raster::BED_X / 2.) as f32,
            -(raster::BED_Y / 2.) as f32,
            0.,
        ],
        [
            (raster::BED_X / 2.) as f32,
            (raster::BED_Y / 2.) as f32,
            height_z as f32,
        ],
        &layer_descs,
        &all_rects,
        &all_hatches,
    )?;
    use sha2::{Digest, Sha256};
    let stream_sha256 = format!("{:x}", Sha256::digest(&stream));
    let (sld_path, sld_size_bytes, sld_sha256) = if let Some(ref out_p) = req.out_sld_path {
        publish_sld1(out_p, &stream)?;
        let (sz, sha) = sha256_file(out_p).map_err(|e| e.to_string())?;
        if sha != stream_sha256 {
            return Err("SLD1 digest changed while writing the job".into());
        }
        if sz != hdr.size_bytes {
            return Err(format!(
                "SLD1 byte count mismatch on disk: header={} disk={}",
                hdr.size_bytes, sz
            ));
        }
        (Some(out_p.display().to_string()), sz, Some(sha))
    } else {
        (None, 0, None)
    };

    let report = SlaSliceTilesReport {
        support_tips_mm,
        support_pixels,
        analysis_pitch_mm: tile_pitch_mm,
        peak_force_layer,
        part_id: part_id.to_string(),
        mesh_path: req.mesh_path.display().to_string(),
        printer_arch: arch.to_string(),
        solver_backend: "pure_rust_sld1_tile_laser_slicer".to_string(),
        solve_time_ms: t0.elapsed().as_millis() as u64,
        tilt_deg: round2(tilt_deg),
        layer_height_mm,
        oriented_height_mm: height_z,
        physical_layer_count,
        sliced_layer_count: sliced_layers as u32,
        grid_nx: raster::RES_X,
        grid_ny: raster::RES_Y,
        tile_pitch_mm: raster::PITCH,
        bbox_min_mm,
        bbox_max_mm,
        hollow_enabled: req.hollow_enabled,
        wall_thickness_mm,
        lattice_infill: req.lattice_infill && req.hollow_enabled,
        drain_holes_enabled: req.drain_holes_enabled,
        drain_holes_mm,
        solid_volume_cm3: round3(solid_volume_cm3),
        hollow_volume_cm3: round3(hollow_volume_cm3),
        resin_savings_pct: round2(resin_savings_pct),
        wall_tile_count,
        lattice_tile_count,
        total_rle_rects: all_rects.len(),
        total_hatch_vectors: all_hatches.len(),
        island_count,
        islands,
        suction_cups_before_drain,
        suction_cups_after_drain,
        peak_layer,
        peak_area_cm2: peak_area_cm2 as f32 as f64,
        peak_peel_force_n: round3(peak_peel_force_n),
        layer_areas_cm2,
        sld_path,
        sld_size_bytes,
        sld_sha256,
    };
    Ok(SlaJob {
        stream_sha256,
        report,
        oriented: tilted_tris,
        supports,
        layers: layer_descs,
        rects: all_rects,
        hatches: all_hatches,
        pockets: after_suction
            .centers
            .iter()
            .map(|&(layer, x, y, n)| {
                (
                    layer,
                    [
                        grid_min_x + x * tile_pitch_mm,
                        grid_min_y + y * tile_pitch_mm,
                        (layer as f64 + 0.5) * slice_dz,
                    ],
                    (n as f64 / std::f64::consts::PI).sqrt() * tile_pitch_mm,
                )
            })
            .collect(),
        trapped_per_layer: after_suction.cups_per_layer,
    })
}

fn round2(v: f64) -> f64 {
    (v * 100.0).round() / 100.0
}

fn round3(v: f64) -> f64 {
    (v * 1000.0).round() / 1000.0
}

fn round2_f32(v: f32) -> f32 {
    (v * 100.0).round() / 100.0
}
