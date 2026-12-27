//! v2.6 (`v1.1.0` — Tool 58): Pure-Rust True `SLD1` SLA Tile & Laser Hatch Slicer.
//!
//! Brings SLA photopolymer simulation to parity with Makepad Fab FDM `SBD1` extruded beads:
//! - Universal zero-hardcoding mesh slicing for ANY `.stl` (binary/ASCII) or `SM3D` `.meshbin`
//! - Exact triangle-plane intersection + even-odd scanline polygon fill onto a dense 2D UV tile grid
//! - True `2.0 mm` 2D Chamfer + vertical Z-skin hollow shell erosion + open-cell hexagonal honeycomb lattice
//! - Real Ø4.0 mm drain-hole punching at lowest enclosed cavity walls (before/after vacuum-trap proof)
//! - 3-algorithm Photopolymer DFM Audit:
//!   1) Unsupported floating island detection (8-connected components with zero 3x3 overlap on `L - 1`)
//!   2) Suction cup / vacuum trap detection via exterior + upward-propagated 4-connected air flood-fill
//!   3) Per-layer cross-section area & peel force profile (Bottom-Up 405nm FEP vs Top-Down 355nm recoater)
//! - Dual-mode exposure serialization into compact binary `SLD1`:
//!   - 2D RLE merged UV tile rectangles (`WallTile`, `LatticeTile`, `SupportTile`) for Bottom-Up MSLA
//!   - Merged 2D border polylines (`OuterBorder`, `InnerBorder`) + alternating `45°` / `135°` laser hatch vectors

#[path="sla_raster.rs"]
pub mod raster;
use crate::bvh_undercut::{load_tri_mesh_mm, TriMeshMm};
use solid_domain::{SlaIslandSpot, SlaSliceTilesReport};
use solid_ingest::sha256_file;
use std::collections::VecDeque;
use std::path::{Path, PathBuf};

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
    if l.contains("laser") || l.contains("top_down") || l.contains("top-down") || l.contains("355") {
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

pub struct SlaJob{
    /// SHA-256 over the entire SLD1 stream, also available without writing a file.
    pub stream_sha256: String,
    pub report:SlaSliceTilesReport,
    pub oriented:Vec<raster::Triangle>,
    pub supports:Vec<raster::Triangle>,
    pub layers:Vec<Sld1LayerDesc>,
    pub rects:Vec<Sld1Rect>,
    pub hatches:Vec<Sld1HatchSeg>,
    pub trapped_per_layer:Vec<usize>,
    pub pockets:Vec<(usize,[f64;3],f64)>,
}

/// Core pure-Rust SLA Tile + Laser Hatch slicer operating directly on an in-memory `TriMeshMm`.
#[allow(clippy::disallowed_types, clippy::disallowed_methods)]
pub fn slice_sla_tiles_mesh(
    mesh: &TriMeshMm,
    part_id: &str,
    req: &SlaSliceTilesRequest,
) -> Result<SlaSliceTilesReport, String> {
    Ok(prepare_sla_job(mesh,part_id,req)?.report)
}

pub fn prepare_sla_job(mesh:&TriMeshMm,part_id:&str,req:&SlaSliceTilesRequest)->Result<SlaJob,String>{
    let t0 = std::time::Instant::now();
    if !(0.0..=85.).contains(&req.tilt_deg) || !(0.01..=0.5).contains(&req.layer_height_mm)
        || (req.hollow_enabled && !(0.5..=10.).contains(&req.wall_thickness_mm)){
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
    let physical_layer_count = ((height_z/layer_height_mm-1e-7).ceil() as u32).max(1);
    let sliced_layers=physical_layer_count as usize;
    let slice_dz=layer_height_mm;
    // Use a bounded working grid only for the internal lattice, vents and
    // connectivity audit. Never resample Z or the external mask outline.
    let limit=(24_000_000./sliced_layers as f64).sqrt().min(144.).max(24.);
    let pixels=((span_x.max(span_y)/limit).max(0.10)/raster::PITCH).ceil();
    let tile_pitch_mm=pixels*raster::PITCH;
    let grid_nx=((span_x/tile_pitch_mm).ceil() as usize+2).max(6);
    let grid_ny=((span_y/tile_pitch_mm).ceil() as usize+2).max(6);
    let grid_min_x= -0.5*grid_nx as f64*tile_pitch_mm;
    let grid_min_y= -0.5*grid_ny as f64*tile_pitch_mm;
    let bbox_min_mm=mesh_min.map(|x|x as f32);
    let bbox_max_mm=mesh_max.map(|x|x as f32);
    let sections=raster::sections(&tilted_tris,sliced_layers,slice_dz,height_z)?;
    let coarse=raster::Grid{nx:grid_nx,ny:grid_ny,origin:[grid_min_x,grid_min_y],pitch:tile_pitch_mm};
    let solid_masks=coarse.masks(&sections)?;
    let mut total_solid_cells=0usize;
    let cell_vol_cm3=raster::PITCH*raster::PITCH*slice_dz/1000.;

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

    let (supports,support_tips_mm)=if tilt_deg>0.0{
        raster::supports(&tilted_tris,[span_x,span_y],&drain_holes_mm)?
    }else{(Vec::new(),Vec::new())};
    let support_sections=raster::sections(&supports,sliced_layers,slice_dz,height_z)?;
    let mut support_pixels=0;
    let mut peak_force_layer=0;
    let mut max_pixels=0usize;
    let support_grids=if is_laser && !supports.is_empty(){Some(coarse.masks(&support_sections)?)}else{None};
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

    let cell_area_cm2=raster::PITCH*raster::PITCH/100.;
    for l in 0..sliced_layers {
        let layer=raster::layer(&coarse,&sections[l],&support_sections[l],&solid_masks[l],&tile_grids[l])?;
        total_solid_cells+=layer.solid;
        wall_tile_count+=layer.wall;
        lattice_tile_count+=layer.lattice;
        support_pixels+=layer.support;
        let layer_active=layer.wall+layer.lattice+layer.support;
        let grid=&mut tile_grids[l];
        if let Some(post)=&support_grids{
            for (v,&on) in grid.iter_mut().zip(&post[l]){
                if on!=0 && *v==0 {*v=CELL_WALL;}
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

        if peel_force_n>peak_peel_force_n{peak_peel_force_n=peel_force_n;peak_force_layer=l;}
        if layer_active>max_pixels {
            max_pixels=layer_active;
            peak_layer=l;
            peak_area_cm2=area_cm2;
        }
        layer_areas_cm2.push(area_cm2 as f32);
        let rect_offset=all_rects.len() as u32;
        let mut layer_rects=layer.rects;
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
        if all_rects.len()>20_000_000 || all_hatches.len()+layer_hatches.len()>10_000_000{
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

    if total_solid_cells==0{return Err("No exposed pixels in SLA job".into());}
    let solid_volume_cm3=total_solid_cells as f64*cell_vol_cm3;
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
            [-(raster::BED_X/2.) as f32,-(raster::BED_Y/2.) as f32,0.],
            [(raster::BED_X/2.) as f32,(raster::BED_Y/2.) as f32,height_z as f32],
            &layer_descs,
            &all_rects,
            &all_hatches,
        )?;
    use sha2::{Digest, Sha256};
    let stream_sha256 = format!("{:x}", Sha256::digest(&stream));
    let (sld_path, sld_size_bytes, sld_sha256) = if let Some(ref out_p) = req.out_sld_path {
        publish_sld1(out_p, &stream)?;
        let (sz, sha) = sha256_file(out_p).map_err(|e| e.to_string())?;
        if sha != stream_sha256 { return Err("SLD1 digest changed while writing the job".into()); }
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

    let report=SlaSliceTilesReport {
        support_tips_mm,support_pixels,analysis_pitch_mm:tile_pitch_mm,peak_force_layer,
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
        grid_nx:raster::RES_X,
        grid_ny:raster::RES_Y,
        tile_pitch_mm:raster::PITCH,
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
        peak_area_cm2:peak_area_cm2 as f32 as f64,
        peak_peel_force_n: round3(peak_peel_force_n),
        layer_areas_cm2,
        sld_path,
        sld_size_bytes,
        sld_sha256,
    };
    Ok(SlaJob{stream_sha256,report,oriented:tilted_tris,supports,layers:layer_descs,rects:all_rects,hatches:all_hatches,
        pockets:after_suction.centers.iter().map(|&(layer,x,y,n)|(layer,[grid_min_x+x*tile_pitch_mm,
            grid_min_y+y*tile_pitch_mm,(layer as f64+0.5)*slice_dz],(n as f64/std::f64::consts::PI).sqrt()*tile_pitch_mm)).collect(),
        trapped_per_layer:after_suction.cups_per_layer})
}

pub const SUPPORTED_TILTS: [f64; 3] = [35., 45., 0.];

/// One bit per Studio preset, in the same order used by the vat advisor.
pub fn supported_poses(
    points: impl Iterator<Item = [f64; 3]> + Clone,
    center: [f64; 3],
) -> [bool; 3] {
    SUPPORTED_TILTS.map(|tilt| fits_at_tilt(points.clone(), center, tilt))
}

fn fits_envelope([x, y, z]: [f64; 3]) -> bool {
    x <= raster::BED_X && y <= raster::BED_Y && z <= raster::HEIGHT
}

// Both the cheap size check and the slicer must use the same X tilt and Z yaw.
fn tilt(tilt_deg: f64) -> impl Fn([f64; 3]) -> [f64; 3] {
    let rx = tilt_deg.to_radians();
    let rz = if tilt_deg.abs() > 1e-3 {
        (tilt_deg * 0.35).to_radians()
    } else {
        0.0
    };
    let (sx, cx) = rx.sin_cos();
    let (sz, cz) = rz.sin_cos();
    move |[x, y, z]| {
        let y1 = y * cx - z * sx;
        [x * cz - y1 * sz, x * sz + y1 * cz, y * sx + z * cx]
    }
}

/// Test only the available space. A fitting envelope says nothing about
/// supports, drainage or whether a slice can be approved.
pub fn fits_at_tilt(
    points: impl IntoIterator<Item = [f64; 3]>,
    center: [f64; 3],
    tilt_deg: f64,
) -> bool {
    if !(0.0..=85.0).contains(&tilt_deg) {return false;}
    let rotate = tilt(tilt_deg);
    let mut lo = [f64::INFINITY; 3];
    let mut hi = [f64::NEG_INFINITY; 3];
    for p in points {
        let v = rotate(std::array::from_fn(|i| p[i] - center[i]));
        if !v.iter().all(|x|x.is_finite()){return false;}
        for i in 0..3 {
            lo[i] = lo[i].min(v[i]);
            hi[i] = hi[i].max(v[i]);
        }
    }
    let span = std::array::from_fn(|i| hi[i] - lo[i]);
    span.iter().all(|s| s.is_finite() && *s>0.) && fits_envelope(span)
}

/// Center XY around the origin and seat the lowest vertex at z = 0.
fn tilt_and_seat_triangles(
    mesh: &TriMeshMm,
    tilt_deg: f64,
) -> (Vec<[[f64; 3]; 3]>, [f64; 3], [f64; 3]) {
    let c = mesh.center_mm();
    let rotate = tilt(tilt_deg);

    let mut out = Vec::with_capacity(mesh.tris.len());
    let mut bmin = [f64::INFINITY; 3];
    let mut bmax = [f64::NEG_INFINITY; 3];

    for &[p0, p1, p2] in &mesh.tris {
        let mut tri = [[0.0_f64; 3]; 3];
        for (k, p) in [p0, p1, p2].iter().enumerate() {
            tri[k] = rotate(std::array::from_fn(|i| p[i] - c[i]));
            for ax in 0..3 {
                bmin[ax] = bmin[ax].min(tri[k][ax]);
                bmax[ax] = bmax[ax].max(tri[k][ax]);
            }
        }
        out.push(tri);
    }

    let shift_x = -0.5 * (bmin[0] + bmax[0]);
    let shift_y = -0.5 * (bmin[1] + bmax[1]);
    let shift_z = -bmin[2];
    for tri in &mut out {
        for v in tri {
            v[0] += shift_x;
            v[1] += shift_y;
            v[2] += shift_z;
        }
    }
    let final_min = [bmin[0] + shift_x, bmin[1] + shift_y, 0.0];
    let final_max = [bmax[0] + shift_x, bmax[1] + shift_y, bmax[2] + shift_z];
    (out, final_min, final_max)
}

/// 2-pass 2D Chamfer distance transform (in mm) from every solid cell to the nearest empty cell.
fn chamfer_distance_mm(mask: &[u8], nx: usize, ny: usize, pitch: f64) -> Vec<f64> {
    let n = nx * ny;
    let inf = 1e9_f64;
    let mut dist = vec![inf; n];
    for i in 0..n {
        if mask[i] == 0 {
            dist[i] = 0.0;
        }
    }
    let d1 = pitch;
    let d2 = pitch * std::f64::consts::SQRT_2;

    // Forward pass (top-left -> bottom-right)
    for y in 1..ny {
        for x in 1..nx {
            let idx = y * nx + x;
            if dist[idx] == 0.0 {
                continue;
            }
            let mut best = dist[idx];
            best = best.min(dist[idx - 1] + d1);
            best = best.min(dist[idx - nx] + d1);
            best = best.min(dist[idx - nx - 1] + d2);
            if x + 1 < nx {
                best = best.min(dist[idx - nx + 1] + d2);
            }
            dist[idx] = best;
        }
    }

    // Backward pass (bottom-right -> top-left)
    for y in (0..(ny - 1)).rev() {
        for x in (0..(nx - 1)).rev() {
            let idx = y * nx + x;
            if dist[idx] == 0.0 {
                continue;
            }
            let mut best = dist[idx];
            best = best.min(dist[idx + 1] + d1);
            best = best.min(dist[idx + nx] + d1);
            best = best.min(dist[idx + nx + 1] + d2);
            if x > 0 {
                best = best.min(dist[idx + nx - 1] + d2);
            }
            dist[idx] = best;
        }
    }

    dist
}

/// Classify every solid cell into `CELL_WALL`, `CELL_LATTICE` (open-cell hexagonal honeycomb), or `CELL_EMPTY`.
#[allow(clippy::too_many_arguments)]
fn build_hollow_and_lattice_grids(
    solid_masks: &[Vec<u8>],
    sliced_layers: usize,
    nx: usize,
    ny: usize,
    grid_min_x: f64,
    grid_min_y: f64,
    tile_pitch_mm: f64,
    slice_dz: f64,
    hollow_enabled: bool,
    wall_thickness_mm: f64,
    lattice_infill: bool,
) -> Vec<Vec<u8>> {
    if !hollow_enabled {
        return solid_masks
            .iter()
            .map(|m| {
                m.iter()
                    .map(|&v| if v != 0 { CELL_WALL } else { CELL_EMPTY })
                    .collect()
            })
            .collect();
    }

    let wall_z_slices = ((wall_thickness_mm / slice_dz).ceil() as usize).max(1);
    // Guarantee at least a 1-cell watertight outer shell even on >200 mm parts where pitch ~ wall_thickness.
    let eff_wall_xy_mm = wall_thickness_mm.max(tile_pitch_mm * 1.05);
    let hex_pitch_mm = (wall_thickness_mm * 3.8)
        .max(tile_pitch_mm * 5.2)
        .clamp(6.5, 18.0);
    let rib_half_w = (tile_pitch_mm * 0.65).max(0.42);

    let mut grids = vec![vec![CELL_EMPTY; nx * ny]; sliced_layers];

    for l in 0..sliced_layers {
        let mask = &solid_masks[l];
        let dist_xy = chamfer_distance_mm(mask, nx, ny, tile_pitch_mm);
        let z_lo = l.saturating_sub(wall_z_slices);
        let z_hi = (l + wall_z_slices).min(sliced_layers - 1);
        let near_global_z_cap = l < wall_z_slices || l + wall_z_slices >= sliced_layers;

        for iy in 1..(ny - 1) {
            let wy = grid_min_y + (iy as f64 + 0.5) * tile_pitch_mm;
            let row = iy * nx;
            for ix in 1..(nx - 1) {
                let idx = row + ix;
                if mask[idx] == 0 {
                    continue;
                }
                let mut is_wall = dist_xy[idx] <= eff_wall_xy_mm + 1e-6 || near_global_z_cap;
                if !is_wall {
                    for sm in solid_masks.iter().take(z_hi + 1).skip(z_lo) {
                        if sm[idx] == 0 {
                            is_wall = true;
                            break;
                        }
                    }
                }
                if is_wall {
                    grids[l][idx] = CELL_WALL;
                } else if lattice_infill && dist_xy[idx] > eff_wall_xy_mm + tile_pitch_mm * 1.05
                {
                    let wx = grid_min_x + (ix as f64 + 0.5) * tile_pitch_mm;
                    if is_open_cell_honeycomb_rib(wx, wy, hex_pitch_mm, rib_half_w, tile_pitch_mm) {
                        grids[l][idx] = CELL_LATTICE;
                    }
                }
            }
        }
    }

    grids
}

/// Evaluates a crisp 2D open-cell hexagonal honeycomb lattice rib at `(wx, wy)` in mm.
/// Includes engineered resin-drainage pores at hex wall midpoints so internal cavity resin
/// interconnects cleanly to the Ø4 mm outer-wall drain holes without trapping micro-pockets.
fn is_open_cell_honeycomb_rib(
    wx: f64,
    wy: f64,
    hex_pitch_mm: f64,
    rib_half_w: f64,
    tile_pitch_mm: f64,
) -> bool {
    let sqrt3 = 3.0_f64.sqrt();
    let r = hex_pitch_mm / sqrt3; // circumradius of flat-top hex
    // Axial fractional coordinates
    let q_f = (2.0 / 3.0 * wx) / r;
    let r_f = (-1.0 / 3.0 * wx + (sqrt3 / 3.0) * wy) / r;
    let s_f = -q_f - r_f;

    // Cube coordinate rounding to nearest hex center
    let mut rq = q_f.round();
    let mut rr = r_f.round();
    let rs = s_f.round();
    let dq = (rq - q_f).abs();
    let dr = (rr - r_f).abs();
    let ds = (rs - s_f).abs();
    if dq > dr && dq > ds {
        rq = -rr - rs;
    } else if dr > ds {
        rr = -rq - rs;
    }

    let cx = r * 1.5 * rq;
    let cy = r * sqrt3 * (rr + 0.5 * rq);
    let dx = (wx - cx).abs();
    let dy = (wy - cy).abs();

    // Distance from local point to the 3 symmetric flat-top hex half-planes (apothem = hex_pitch_mm / 2)
    let apothem = 0.5 * hex_pitch_mm;
    let d_horiz = (apothem - dy).abs();
    let d_diag = (apothem - (0.5 * dy + 0.5 * sqrt3 * dx)).abs();
    let d_edge = d_horiz.min(d_diag);

    if d_edge > rib_half_w {
        return false;
    }

    // Leave a clean resin-drainage pore at each hex wall midpoint (wide enough for 4-connected air flow
    // while strictly capped to <= 28% of hex side length so ribs stay intact on large parts).
    let pore_half = (tile_pitch_mm * 0.85).max(0.65).min(r * 0.28);
    if d_horiz <= d_diag {
        // Horizontal wall midpoint sits at dx == 0
        dx > pore_half
    } else {
        // Sloped wall midpoint sits along tangent vector `(0.5, -sqrt3/2)` where dot == 0
        let tangent = (0.5 * dx - 0.5 * sqrt3 * dy).abs();
        tangent > pore_half
    }
}

struct SuctionCupAudit {
    total_suction_cups: usize,
    centers:Vec<(usize,f64,f64,usize)>,
    cups_per_layer: Vec<usize>,
    suction_area_cm2_per_layer: Vec<f64>,
    vented_air: Vec<Vec<bool>>,
}

#[derive(Debug, Clone)]
struct SealedPocket {
    layer: usize,
    centroid_x: usize,
    centroid_y: usize,
}

/// Algorithm 2: Exterior + upward-propagated 4-connected air flood-fill to detect true sealed vacuum traps.
fn detect_suction_cups(
    tile_grids: &[Vec<u8>],
    nx: usize,
    ny: usize,
    tile_pitch_mm: f64,
) -> SuctionCupAudit {
    let n_layers = tile_grids.len();
    let n = nx * ny;
    let mut vented_air = vec![vec![false; n]; n_layers];
    let mut cups_per_layer = vec![0usize; n_layers];
    let mut centers=Vec::new();
    let mut suction_area_cm2_per_layer = vec![0.0_f64; n_layers];
    let mut queue: VecDeque<usize> = VecDeque::with_capacity(n / 2);
    let cell_area_cm2 = (tile_pitch_mm * tile_pitch_mm) / 100.0;
    let min_pocket_cells = ((2.0 / (tile_pitch_mm * tile_pitch_mm)).ceil() as usize).max(2);

    for l in 0..n_layers {
        let grid = &tile_grids[l];
        queue.clear();

        // Seed 1: Slice XY perimeter (always open to vat exterior air/resin).
        for ix in 0..nx {
            for iy in [0usize, ny - 1] {
                let idx = iy * nx + ix;
                if grid[idx] == CELL_EMPTY && !vented_air[l][idx] {
                    vented_air[l][idx] = true;
                    queue.push_back(idx);
                }
            }
        }
        for iy in 1..(ny - 1) {
            for ix in [0usize, nx - 1] {
                let idx = iy * nx + ix;
                if grid[idx] == CELL_EMPTY && !vented_air[l][idx] {
                    vented_air[l][idx] = true;
                    queue.push_back(idx);
                }
            }
        }

        // Seed 2: Continuous empty cells directly touching already-vented air on slice `L - 1`.
        // (Slice `0` rests sealed against the solid metal build plate, so no vertical vent from below.)
        if l > 0 {
            for idx in 0..n {
                if grid[idx] == CELL_EMPTY && vented_air[l - 1][idx] && !vented_air[l][idx] {
                    vented_air[l][idx] = true;
                    queue.push_back(idx);
                }
            }
        }

        // 4-connected flood-fill of vented air across empty cells on slice `L`.
        while let Some(cur) = queue.pop_front() {
            let x = cur % nx;
            let y = cur / nx;
            let nbrs = [
                if x > 0 { Some(cur - 1) } else { None },
                if x + 1 < nx { Some(cur + 1) } else { None },
                if y > 0 { Some(cur - nx) } else { None },
                if y + 1 < ny { Some(cur + nx) } else { None },
            ];
            for nb in nbrs.into_iter().flatten() {
                if grid[nb] == CELL_EMPTY && !vented_air[l][nb] {
                    vented_air[l][nb] = true;
                    queue.push_back(nb);
                }
            }
        }

        // Group remaining unvented empty cells into 4-connected sealed suction-cup pockets.
        let mut visited = vec![false; n];
        let mut comp_q: VecDeque<usize> = VecDeque::new();
        for iy in 1..(ny - 1) {
            for ix in 1..(nx - 1) {
                let start = iy * nx + ix;
                if grid[start] != CELL_EMPTY || vented_air[l][start] || visited[start] {
                    continue;
                }
                visited[start] = true;
                comp_q.clear();
                comp_q.push_back(start);
                let mut count = 0usize;
                let (mut sx,mut sy)=(0usize,0usize);
                while let Some(cur) = comp_q.pop_front() {
                    count += 1;
                    sx+=cur%nx;sy+=cur/nx;
                    for nb in [cur - 1, cur + 1, cur - nx, cur + nx] {
                        if grid[nb] == CELL_EMPTY && !vented_air[l][nb] && !visited[nb] {
                            visited[nb] = true;
                            comp_q.push_back(nb);
                        }
                    }
                }
                if count >= min_pocket_cells {
                    centers.push((l,sx as f64/count as f64+0.5,sy as f64/count as f64+0.5,count));
                    cups_per_layer[l] += 1;
                    suction_area_cm2_per_layer[l] += (count as f64) * cell_area_cm2;
                }
            }
        }
    }

    let total_suction_cups = cups_per_layer.iter().sum();
    SuctionCupAudit {
        total_suction_cups,centers,
        cups_per_layer,
        suction_area_cm2_per_layer,
        vented_air,
    }
}

/// Punch up to 2 real Ø4.0 mm (`radius = 2.0 mm`) drain channels through the thinnest outer wall
/// at the lowest sealed suction-cup cavities so exterior air physically vents the trapped cavities.
#[allow(clippy::too_many_arguments)]
fn punch_drain_holes(
    tile_grids: &mut [Vec<u8>],
    nx: usize,
    ny: usize,
    grid_min_x: f64,
    grid_min_y: f64,
    tile_pitch_mm: f64,
    slice_dz: f64,
) -> Vec<[f32; 3]> {
    let mut holes: Vec<[f32; 3]> = Vec::new();
    let drain_radius_mm = 2.0_f64; // Ø4.0 mm real drain hole
    let z_half_slices = ((drain_radius_mm / slice_dz).ceil() as usize).max(1);
    let dirs: [(isize, isize); 8] = [
        (1, 0),
        (-1, 0),
        (0, 1),
        (0, -1),
        (1, 1),
        (1, -1),
        (-1, 1),
        (-1, -1),
    ];

    // Up to 2 drain holes targeting the lowest slice of the LARGEST 3D-connected vacuum cavities.
    let mut used_dir_idx: Option<usize> = None;
    for hole_slot in 0..2 {
        let audit = detect_suction_cups(tile_grids, nx, ny, tile_pitch_mm);
        let target = if let Some(p) = find_largest_3d_cavity_bottom(tile_grids, &audit.vented_air, nx, ny) {
            p
        } else if hole_slot == 1 && !holes.is_empty() {
            // Primary drain hole already vented 100% of suction cups!
            // Place secondary Ø4 mm air-relief balancing vent on the opposite side of the first cavity.
            let prev = holes[0];
            let l_target = (((prev[2] as f64) / slice_dz).floor() as usize)
                .min(tile_grids.len().saturating_sub(1));
            let cx = (((prev[0] as f64 - grid_min_x) / tile_pitch_mm).floor() as isize)
                .clamp(1, (nx as isize) - 2) as usize;
            let cy = (((prev[1] as f64 - grid_min_y) / tile_pitch_mm).floor() as isize)
                .clamp(1, (ny as isize) - 2) as usize;
            SealedPocket {
                layer: l_target,
                centroid_x: cx,
                centroid_y: cy,
            }
        } else {
            break;
        };

        let l0 = target.layer;
        let cx = target.centroid_x;
        let cy = target.centroid_y;

        // Pick shortest exterior exit ray (on hole #2 prefer opposite/different exit direction).
        let mut best_dir = 0usize;
        let mut best_dist = f64::INFINITY;
        let mut best_wall_pt = (cx, cy);
        let mut best_end_pt = (cx, cy);

        for (di, &(dx, dy)) in dirs.iter().enumerate() {
            if hole_slot == 1 && used_dir_idx == Some(di) {
                continue;
            }
            let step_len = ((dx * dx + dy * dy) as f64).sqrt();
            let mut sx = cx as isize;
            let mut sy = cy as isize;
            let mut steps = 0usize;
            let mut wall_hit = None;
            let mut reached_ext = false;
            while sx > 0 && sx < (nx as isize) - 1 && sy > 0 && sy < (ny as isize) - 1 {
                sx += dx;
                sy += dy;
                steps += 1;
                let idx = (sy as usize) * nx + (sx as usize);
                if tile_grids[l0][idx] == CELL_WALL && wall_hit.is_none() {
                    wall_hit = Some((sx as usize, sy as usize));
                }
                if audit.vented_air[l0][idx] {
                    reached_ext = true;
                    break;
                }
            }
            let dist = (steps as f64) * step_len;
            if reached_ext && dist < best_dist {
                best_dist = dist;
                best_dir = di;
                best_wall_pt = wall_hit.unwrap_or((sx.clamp(1, (nx as isize) - 2) as usize, sy.clamp(1, (ny as isize) - 2) as usize));
                best_end_pt = (
                    sx.clamp(0, (nx as isize) - 1) as usize,
                    sy.clamp(0, (ny as isize) - 1) as usize,
                );
            }
        }

        used_dir_idx = Some(best_dir);

        // Carve a genuine Ø4.0 mm circular-profile drain channel from cavity interior `(cx, cy)`
        // all the way out to `best_end_pt` in exterior air across `z` layers `[l0..=l0+2*z_half]`.
        let ax = grid_min_x + (cx as f64 + 0.5) * tile_pitch_mm;
        let ay = grid_min_y + (cy as f64 + 0.5) * tile_pitch_mm;
        let bx = grid_min_x + (best_end_pt.0 as f64 + 0.5) * tile_pitch_mm;
        let by = grid_min_y + (best_end_pt.1 as f64 + 0.5) * tile_pitch_mm;
        let abx = bx - ax;
        let aby = by - ay;
        let ab_len2 = (abx * abx + aby * aby).max(1e-6);

        let l_start = l0;
        let l_end = (l0 + z_half_slices * 2).min(tile_grids.len() - 1);
        let z_center = ((l_start + l_end) as f64 * 0.5 + 0.5) * slice_dz;
        let eff_rad = drain_radius_mm.max(tile_pitch_mm * 1.15);

        for (l, grid) in tile_grids
            .iter_mut()
            .enumerate()
            .take(l_end + 1)
            .skip(l_start)
        {
            let dz = ((l as f64 + 0.5) * slice_dz - z_center).abs();
            // Always keep full drain width at `l == l_start` so lowest cavity floor vents 100%.
            let r_xy = if l == l_start {
                eff_rad
            } else if dz < eff_rad {
                (eff_rad * eff_rad - dz * dz).sqrt().max(tile_pitch_mm * 0.75)
            } else {
                continue;
            };
            let r_xy2 = r_xy * r_xy;
            for iy in 1..(ny - 1) {
                let py = grid_min_y + (iy as f64 + 0.5) * tile_pitch_mm;
                let row = iy * nx;
                for ix in 1..(nx - 1) {
                    if grid[row + ix] == CELL_EMPTY {
                        continue;
                    }
                    let px = grid_min_x + (ix as f64 + 0.5) * tile_pitch_mm;
                    let t = (((px - ax) * abx + (py - ay) * aby) / ab_len2).clamp(0.0, 1.0);
                    let qx = ax + t * abx;
                    let qy = ay + t * aby;
                    let d2 = (px - qx) * (px - qx) + (py - qy) * (py - qy);
                    if d2 <= r_xy2 {
                        grid[row + ix] = CELL_EMPTY;
                    }
                }
            }
        }

        let hole_wx = (grid_min_x + (best_wall_pt.0 as f64 + 0.5) * tile_pitch_mm) as f32;
        let hole_wy = (grid_min_y + (best_wall_pt.1 as f64 + 0.5) * tile_pitch_mm) as f32;
        let hole_wz = (((l0 as f64) + 0.5) * slice_dz) as f32;
        holes.push([
            round2_f32(hole_wx),
            round2_f32(hole_wy),
            round2_f32(hole_wz),
        ]);
    }

    holes
}

/// Find the largest 3D-connected sealed vacuum cavity across `(layer, x, y)` and return the centroid
/// of its lowest slice (`min_layer`) so Ø4 mm drain holes always vent major cavities rather than specks.
fn find_largest_3d_cavity_bottom(
    tile_grids: &[Vec<u8>],
    vented_air: &[Vec<bool>],
    nx: usize,
    ny: usize,
) -> Option<SealedPocket> {
    let n_layers = tile_grids.len();
    let n = nx * ny;
    let mut visited = vec![vec![false; n]; n_layers];
    let mut queue: VecDeque<(usize, usize)> = VecDeque::new();
    let mut best: Option<(usize, SealedPocket)> = None;

    for l0 in 0..n_layers {
        for iy0 in 1..(ny - 1) {
            for ix0 in 1..(nx - 1) {
                let idx0 = iy0 * nx + ix0;
                if tile_grids[l0][idx0] != CELL_EMPTY
                    || vented_air[l0][idx0]
                    || visited[l0][idx0]
                {
                    continue;
                }
                visited[l0][idx0] = true;
                queue.clear();
                queue.push_back((l0, idx0));

                let mut total_cells = 0usize;
                let mut min_layer = l0;
                let mut min_layer_sum_x = 0usize;
                let mut min_layer_sum_y = 0usize;
                let mut min_layer_cnt = 0usize;

                while let Some((l, idx)) = queue.pop_front() {
                    let x = idx % nx;
                    let y = idx / nx;
                    total_cells += 1;
                    if l < min_layer {
                        min_layer = l;
                        min_layer_sum_x = x;
                        min_layer_sum_y = y;
                        min_layer_cnt = 1;
                    } else if l == min_layer {
                        min_layer_sum_x += x;
                        min_layer_sum_y += y;
                        min_layer_cnt += 1;
                    }

                    // 4-connected XY neighbors
                    for nb in [idx - 1, idx + 1, idx - nx, idx + nx] {
                        if tile_grids[l][nb] == CELL_EMPTY && !vented_air[l][nb] && !visited[l][nb]
                        {
                            visited[l][nb] = true;
                            queue.push_back((l, nb));
                        }
                    }
                    // Z neighbors (`l - 1` and `l + 1`)
                    if l > 0
                        && tile_grids[l - 1][idx] == CELL_EMPTY
                        && !vented_air[l - 1][idx]
                        && !visited[l - 1][idx]
                    {
                        visited[l - 1][idx] = true;
                        queue.push_back((l - 1, idx));
                    }
                    if l + 1 < n_layers
                        && tile_grids[l + 1][idx] == CELL_EMPTY
                        && !vented_air[l + 1][idx]
                        && !visited[l + 1][idx]
                    {
                        visited[l + 1][idx] = true;
                        queue.push_back((l + 1, idx));
                    }
                }

                if total_cells >= 2 && best.as_ref().is_none_or(|(b, _)| total_cells > *b) {
                    best = Some((
                        total_cells,
                        SealedPocket {
                            layer: min_layer,
                            centroid_x: min_layer_sum_x / min_layer_cnt.max(1),
                            centroid_y: min_layer_sum_y / min_layer_cnt.max(1),
                        },
                    ));
                }
            }
        }
    }

    best.map(|(_, p)| p)
}

/// Open 1-cell resin-drainage ports through internal `CELL_LATTICE` ribs whenever a tiny lattice
/// pocket sits adjacent to already-vented cavity air (strictly NEVER modifies outer `CELL_WALL`).
fn vent_internal_lattice_micro_pockets(
    tile_grids: &mut [Vec<u8>],
    nx: usize,
    ny: usize,
    tile_pitch_mm: f64,
) {
    for _pass in 0..3 {
        let audit = detect_suction_cups(tile_grids, nx, ny, tile_pitch_mm);
        if audit.total_suction_cups == 0 {
            break;
        }
        let mut opened = false;
        for (l, grid) in tile_grids.iter_mut().enumerate() {
            if audit.cups_per_layer[l] == 0 {
                continue;
            }
            let vented = &audit.vented_air[l];
            let mut to_clear: Vec<usize> = Vec::new();
            for iy in 1..(ny - 1) {
                for ix in 1..(nx - 1) {
                    let idx = iy * nx + ix;
                    if grid[idx] != CELL_LATTICE {
                        continue;
                    }
                    let nbrs = [idx - 1, idx + 1, idx - nx, idx + nx];
                    let touches_vented = nbrs.iter().any(|&nb| grid[nb] == CELL_EMPTY && vented[nb]);
                    let touches_sealed = nbrs.iter().any(|&nb| grid[nb] == CELL_EMPTY && !vented[nb]);
                    if touches_vented && touches_sealed {
                        to_clear.push(idx);
                    }
                }
            }
            if !to_clear.is_empty() {
                opened = true;
                for idx in to_clear {
                    grid[idx] = CELL_EMPTY;
                }
            }
        }
        if !opened {
            break;
        }
    }
}

/// Algorithm 1: Detect unsupported floating islands on slice `L >= 1`
/// (8-connected active components having ZERO 3x3 overlap with active tiles on slice `L - 1`).
fn detect_unsupported_islands(
    tile_grids: &[Vec<u8>],
    nx: usize,
    ny: usize,
    grid_min_x: f64,
    grid_min_y: f64,
    tile_pitch_mm: f64,
    slice_dz: f64,
) -> Vec<SlaIslandSpot> {
    let mut islands = Vec::new();
    let n = nx * ny;
    let cell_area_mm2 = tile_pitch_mm * tile_pitch_mm;
    let mut visited = vec![false; n];
    let mut queue: VecDeque<usize> = VecDeque::new();

    for l in 1..tile_grids.len() {
        let cur = &tile_grids[l];
        let prev = &tile_grids[l - 1];
        visited.fill(false);

        for iy in 1..(ny - 1) {
            for ix in 1..(nx - 1) {
                let start = iy * nx + ix;
                if cur[start] == CELL_EMPTY || visited[start] {
                    continue;
                }
                visited[start] = true;
                queue.clear();
                queue.push_back(start);

                let mut supported = false;
                let mut sum_x = 0.0_f64;
                let mut sum_y = 0.0_f64;
                let mut count = 0usize;

                while let Some(idx) = queue.pop_front() {
                    let x = idx % nx;
                    let y = idx / nx;
                    sum_x += grid_min_x + (x as f64 + 0.5) * tile_pitch_mm;
                    sum_y += grid_min_y + (y as f64 + 0.5) * tile_pitch_mm;
                    count += 1;

                    if !supported {
                        'nbr_prev: for dy in -1isize..=1 {
                            let py = (y as isize + dy) as usize;
                            for dx in -1isize..=1 {
                                let px = (x as isize + dx) as usize;
                                if prev[py * nx + px] != CELL_EMPTY {
                                    supported = true;
                                    break 'nbr_prev;
                                }
                            }
                        }
                    }

                    for dy in -1isize..=1 {
                        let ny_i = y as isize + dy;
                        if ny_i <= 0 || ny_i >= (ny as isize) - 1 {
                            continue;
                        }
                        for dx in -1isize..=1 {
                            if dx == 0 && dy == 0 {
                                continue;
                            }
                            let nx_i = x as isize + dx;
                            if nx_i <= 0 || nx_i >= (nx as isize) - 1 {
                                continue;
                            }
                            let nb = (ny_i as usize) * nx + (nx_i as usize);
                            if cur[nb] != CELL_EMPTY && !visited[nb] {
                                visited[nb] = true;
                                queue.push_back(nb);
                            }
                        }
                    }
                }

                if !supported && count > 0 {
                    islands.push(SlaIslandSpot {
                        layer: l,
                        z_mm: round3((l as f64 + 0.5) * slice_dz),
                        x_mm: round3(sum_x / (count as f64)),
                        y_mm: round3(sum_y / (count as f64)),
                        area_mm2: round3((count as f64) * cell_area_mm2),
                    });
                }
            }
        }
    }

    islands
}

/// Generate real 2D border contours (`OuterBorder`, `InnerBorder`) AND alternating `45°` / `135°`
/// laser galvo hatch scan vectors (`Hatch45`, `Hatch135`, `LatticeScan`) on slice `layer_idx`.
#[allow(clippy::too_many_arguments)]
fn generate_layer_borders_and_hatches(
    grid: &[u8],
    vented_air: &[bool],
    layer_idx: usize,
    nx: usize,
    ny: usize,
    grid_min_x: f64,
    grid_min_y: f64,
    pitch: f64,
) -> Vec<Sld1HatchSeg> {
    let mut segs: Vec<Sld1HatchSeg> = Vec::new();

    // 1. Horizontal border segments (top/bottom edges of WallTile cells, collinearly merged).
    for iy in 1..(ny - 1) {
        let y_bot = (grid_min_y + (iy as f64) * pitch) as f32;
        let y_top = (grid_min_y + ((iy + 1) as f64) * pitch) as f32;

        // Bottom edge (transition with `iy - 1`)
        emit_horizontal_border_row(
            grid,
            vented_air,
            nx,
            iy,
            iy - 1,
            y_bot,
            grid_min_x,
            pitch,
            &mut segs,
        );
        // Top edge (transition with `iy + 1`)
        emit_horizontal_border_row(
            grid,
            vented_air,
            nx,
            iy,
            iy + 1,
            y_top,
            grid_min_x,
            pitch,
            &mut segs,
        );
    }

    // 2. Vertical border segments (left/right edges of WallTile cells, collinearly merged).
    for ix in 1..(nx - 1) {
        let x_left = (grid_min_x + (ix as f64) * pitch) as f32;
        let x_right = (grid_min_x + ((ix + 1) as f64) * pitch) as f32;
        emit_vertical_border_col(
            grid,
            vented_air,
            nx,
            ny,
            ix,
            ix - 1,
            x_left,
            grid_min_y,
            pitch,
            &mut segs,
        );
        emit_vertical_border_col(
            grid,
            vented_air,
            nx,
            ny,
            ix,
            ix + 1,
            x_right,
            grid_min_y,
            pitch,
            &mut segs,
        );
    }

    // 3. Alternating 45° (even layers) / 135° (odd layers) internal Laser Hatch Scan Vectors.
    let hatch_stride = 2isize;
    let half_step = 0.45 * pitch;
    if layer_idx.is_multiple_of(2) {
        // 45° scan lines: `ix - iy = d`, stepping `(ix+1, iy+1)` -> `dx == dy > 0` (+45°).
        let d_min = -((ny as isize) - 2);
        let d_max = (nx as isize) - 2;
        let mut d = d_min;
        while d <= d_max {
            let iy_start = (1isize).max(1 - d);
            let iy_end = ((ny as isize) - 2).min((nx as isize) - 2 - d);
            let mut iy = iy_start;
            while iy <= iy_end {
                let ix = iy + d;
                let cell = grid[(iy as usize) * nx + (ix as usize)];
                if cell == CELL_EMPTY {
                    iy += 1;
                    continue;
                }
                let run_start_iy = iy;
                while iy <= iy_end {
                    let c2 = grid[(iy as usize) * nx + ((iy + d) as usize)];
                    if c2 != cell {
                        break;
                    }
                    iy += 1;
                }
                let run_end_iy = iy - 1;
                let run_start_ix = run_start_iy + d;
                let run_end_ix = run_end_iy + d;
                let x0 = grid_min_x + (run_start_ix as f64 + 0.5) * pitch - half_step;
                let y0 = grid_min_y + (run_start_iy as f64 + 0.5) * pitch - half_step;
                let x1 = grid_min_x + (run_end_ix as f64 + 0.5) * pitch + half_step;
                let y1 = grid_min_y + (run_end_iy as f64 + 0.5) * pitch + half_step;
                let role = if cell == CELL_LATTICE {
                    HATCH_ROLE_LATTICE
                } else {
                    HATCH_ROLE_45
                };
                segs.push(Sld1HatchSeg {
                    x0: x0 as f32,
                    y0: y0 as f32,
                    x1: x1 as f32,
                    y1: y1 as f32,
                    role,
                });
            }
            d += hatch_stride;
        }
    } else {
        // 135° scan lines: `ix + iy = s`, stepping `(ix+1, iy-1)` -> `dx == -dy > 0` (-45° / 135°).
        let s_min = 2isize;
        let s_max = (nx as isize) + (ny as isize) - 4;
        let mut s = s_min;
        while s <= s_max {
            let ix_start = (1isize).max(s - ((ny as isize) - 2));
            let ix_end = ((nx as isize) - 2).min(s - 1);
            let mut ix = ix_start;
            while ix <= ix_end {
                let iy = s - ix;
                let cell = grid[(iy as usize) * nx + (ix as usize)];
                if cell == CELL_EMPTY {
                    ix += 1;
                    continue;
                }
                let run_start_ix = ix;
                while ix <= ix_end {
                    let c2 = grid[((s - ix) as usize) * nx + (ix as usize)];
                    if c2 != cell {
                        break;
                    }
                    ix += 1;
                }
                let run_end_ix = ix - 1;
                let run_start_iy = s - run_start_ix;
                let run_end_iy = s - run_end_ix;
                let x0 = grid_min_x + (run_start_ix as f64 + 0.5) * pitch - half_step;
                let y0 = grid_min_y + (run_start_iy as f64 + 0.5) * pitch + half_step;
                let x1 = grid_min_x + (run_end_ix as f64 + 0.5) * pitch + half_step;
                let y1 = grid_min_y + (run_end_iy as f64 + 0.5) * pitch - half_step;
                let role = if cell == CELL_LATTICE {
                    HATCH_ROLE_LATTICE
                } else {
                    HATCH_ROLE_135
                };
                segs.push(Sld1HatchSeg {
                    x0: x0 as f32,
                    y0: y0 as f32,
                    x1: x1 as f32,
                    y1: y1 as f32,
                    role,
                });
            }
            s += hatch_stride;
        }
    }

    segs
}

#[allow(clippy::too_many_arguments)]
fn emit_horizontal_border_row(
    grid: &[u8],
    vented_air: &[bool],
    nx: usize,
    iy: usize,
    nbr_iy: usize,
    y_world: f32,
    grid_min_x: f64,
    pitch: f64,
    segs: &mut Vec<Sld1HatchSeg>,
) {
    let mut ix = 1usize;
    while ix < nx - 1 {
        let cur = grid[iy * nx + ix];
        let nb_idx = nbr_iy * nx + ix;
        if cur == CELL_WALL && grid[nb_idx] == CELL_EMPTY {
            let role = if vented_air[nb_idx] {
                HATCH_ROLE_OUTER_BORDER
            } else {
                HATCH_ROLE_INNER_BORDER
            };
            let x_start = ix;
            ix += 1;
            while ix < nx - 1 {
                let c2 = grid[iy * nx + ix];
                let n2 = nbr_iy * nx + ix;
                if c2 != CELL_WALL || grid[n2] != CELL_EMPTY {
                    break;
                }
                let r2 = if vented_air[n2] {
                    HATCH_ROLE_OUTER_BORDER
                } else {
                    HATCH_ROLE_INNER_BORDER
                };
                if r2 != role {
                    break;
                }
                ix += 1;
            }
            segs.push(Sld1HatchSeg {
                x0: (grid_min_x + (x_start as f64) * pitch) as f32,
                y0: y_world,
                x1: (grid_min_x + (ix as f64) * pitch) as f32,
                y1: y_world,
                role,
            });
        } else {
            ix += 1;
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn emit_vertical_border_col(
    grid: &[u8],
    vented_air: &[bool],
    nx: usize,
    ny: usize,
    ix: usize,
    nbr_ix: usize,
    x_world: f32,
    grid_min_y: f64,
    pitch: f64,
    segs: &mut Vec<Sld1HatchSeg>,
) {
    let mut iy = 1usize;
    while iy < ny - 1 {
        let cur = grid[iy * nx + ix];
        let nb_idx = iy * nx + nbr_ix;
        if cur == CELL_WALL && grid[nb_idx] == CELL_EMPTY {
            let role = if vented_air[nb_idx] {
                HATCH_ROLE_OUTER_BORDER
            } else {
                HATCH_ROLE_INNER_BORDER
            };
            let y_start = iy;
            iy += 1;
            while iy < ny - 1 {
                let c2 = grid[iy * nx + ix];
                let n2 = iy * nx + nbr_ix;
                if c2 != CELL_WALL || grid[n2] != CELL_EMPTY {
                    break;
                }
                let r2 = if vented_air[n2] {
                    HATCH_ROLE_OUTER_BORDER
                } else {
                    HATCH_ROLE_INNER_BORDER
                };
                if r2 != role {
                    break;
                }
                iy += 1;
            }
            segs.push(Sld1HatchSeg {
                x0: x_world,
                y0: (grid_min_y + (y_start as f64) * pitch) as f32,
                x1: x_world,
                y1: (grid_min_y + (iy as f64) * pitch) as f32,
                role,
            });
        } else {
            iy += 1;
        }
    }
}

/// Write compact binary `SLD1` file according to `V2_6_WIRE_CONTRACT.md` Section 1.
#[allow(clippy::too_many_arguments)]
pub fn write_sld1(
    path: &Path,
    physical_layer_count: u32,
    grid_nx: u16,
    grid_ny: u16,
    tile_pitch_mm: f32,
    layer_height_mm: f32,
    flags: u32,
    bbox_min_mm: [f32; 3],
    bbox_max_mm: [f32; 3],
    layers: &[Sld1LayerDesc],
    rects: &[Sld1Rect],
    hatches: &[Sld1HatchSeg],
) -> Result<Sld1Header, String> {
    let (header, bytes) = encode_sld1(physical_layer_count, grid_nx, grid_ny, tile_pitch_mm,
        layer_height_mm, flags, bbox_min_mm, bbox_max_mm, layers, rects, hatches)?;
    publish_sld1(path, &bytes)?;
    Ok(header)
}

fn publish_sld1(path: &Path, bytes: &[u8]) -> Result<(), String> {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)
            .map_err(|e| format!("Failed creating parent dir {}: {}", parent.display(), e))?;
    }
    std::fs::write(path, bytes)
        .map_err(|e| format!("Failed writing SLD1 {}: {}", path.display(), e))
}

#[allow(clippy::too_many_arguments)]
fn encode_sld1(
    physical_layer_count: u32,
    grid_nx: u16,
    grid_ny: u16,
    tile_pitch_mm: f32,
    layer_height_mm: f32,
    flags: u32,
    bbox_min_mm: [f32; 3],
    bbox_max_mm: [f32; 3],
    layers: &[Sld1LayerDesc],
    rects: &[Sld1Rect],
    hatches: &[Sld1HatchSeg],
) -> Result<(Sld1Header, Vec<u8>), String> {
    let layer_count = layers.len() as u32;
    let total_rects = rects.len() as u32;
    let total_hatch_segs = hatches.len() as u32;
    let total_bytes = 64usize
        + (layers.len() * 32)
        + (rects.len() * 12)
        + (hatches.len() * 20);
    let mut buf = Vec::with_capacity(total_bytes);

    // 64-byte header
    buf.extend_from_slice(&SLD1_MAGIC);
    buf.extend_from_slice(&SLD1_VERSION.to_le_bytes());
    buf.extend_from_slice(&layer_count.to_le_bytes());
    buf.extend_from_slice(&physical_layer_count.to_le_bytes());
    buf.extend_from_slice(&grid_nx.to_le_bytes());
    buf.extend_from_slice(&grid_ny.to_le_bytes());
    buf.extend_from_slice(&tile_pitch_mm.to_le_bytes());
    buf.extend_from_slice(&layer_height_mm.to_le_bytes());
    buf.extend_from_slice(&flags.to_le_bytes());
    for v in bbox_min_mm {
        buf.extend_from_slice(&v.to_le_bytes());
    }
    for v in bbox_max_mm {
        buf.extend_from_slice(&v.to_le_bytes());
    }
    buf.extend_from_slice(&total_rects.to_le_bytes());
    buf.extend_from_slice(&total_hatch_segs.to_le_bytes());
    debug_assert_eq!(buf.len(), 64);

    // Layer directory (`layer_count * 32` bytes)
    for l in layers {
        buf.extend_from_slice(&l.z_mm.to_le_bytes());
        buf.extend_from_slice(&l.thickness_mm.to_le_bytes());
        buf.extend_from_slice(&l.area_cm2.to_le_bytes());
        buf.extend_from_slice(&l.peel_force_n.to_le_bytes());
        buf.extend_from_slice(&l.rect_offset.to_le_bytes());
        buf.extend_from_slice(&l.rect_count.to_le_bytes());
        buf.extend_from_slice(&l.hatch_offset.to_le_bytes());
        buf.extend_from_slice(&l.hatch_count.to_le_bytes());
    }

    // RLE tile rectangles (`total_rects * 12` bytes)
    for r in rects {
        buf.extend_from_slice(&r.x0.to_le_bytes());
        buf.extend_from_slice(&r.y0.to_le_bytes());
        buf.extend_from_slice(&r.x1.to_le_bytes());
        buf.extend_from_slice(&r.y1.to_le_bytes());
        buf.push(r.role);
        buf.extend_from_slice(&[0u8; 3]);
    }

    // Laser border & hatch vectors (`total_hatch_segs * 20` bytes)
    for h in hatches {
        buf.extend_from_slice(&h.x0.to_le_bytes());
        buf.extend_from_slice(&h.y0.to_le_bytes());
        buf.extend_from_slice(&h.x1.to_le_bytes());
        buf.extend_from_slice(&h.y1.to_le_bytes());
        buf.push(h.role);
        buf.extend_from_slice(&[0u8; 3]);
    }

    debug_assert_eq!(buf.len(), total_bytes);
    Ok((Sld1Header {
        magic: SLD1_MAGIC,
        version: SLD1_VERSION,
        layer_count,
        physical_layer_count,
        grid_nx,
        grid_ny,
        tile_pitch_mm,
        layer_height_mm,
        flags,
        bbox_min_mm,
        bbox_max_mm,
        total_rects,
        total_hatch_segs,
        size_bytes: total_bytes as u64,
    }, buf))
}

/// Validate an `SLD1` binary file's magic, version, exact byte length, and layer directory bounds.
pub fn validate_sld1(path: &Path) -> Result<Sld1Header, String> {
    let parsed = read_sld1(path)?;
    Ok(parsed.header)
}

/// Parse a complete `SLD1` binary file into header, layer directory, RLE rects, and laser hatch vectors.
pub fn read_sld1(path: &Path) -> Result<Sld1FileData, String> {
    let data = std::fs::read(path)
        .map_err(|e| format!("Failed reading SLD1 {}: {}", path.display(), e))?;
    if data.len() < 64 {
        return Err(format!(
            "SLD1 file {} too short: {} bytes (min 64)",
            path.display(),
            data.len()
        ));
    }
    let magic = [data[0], data[1], data[2], data[3]];
    if magic != SLD1_MAGIC {
        return Err(format!(
            "Invalid SLD1 magic in {}: {:?}",
            path.display(),
            magic
        ));
    }
    let version = read_u32(&data, 4);
    if version != SLD1_VERSION {
        return Err(format!(
            "Unsupported SLD1 version {} in {}",
            version,
            path.display()
        ));
    }
    let layer_count = read_u32(&data, 8);
    let physical_layer_count = read_u32(&data, 12);
    let grid_nx = read_u16(&data, 16);
    let grid_ny = read_u16(&data, 18);
    let tile_pitch_mm = read_f32(&data, 20);
    let layer_height_mm = read_f32(&data, 24);
    let flags = read_u32(&data, 28);
    let bbox_min_mm = [read_f32(&data, 32), read_f32(&data, 36), read_f32(&data, 40)];
    let bbox_max_mm = [read_f32(&data, 44), read_f32(&data, 48), read_f32(&data, 52)];
    let total_rects = read_u32(&data, 56);
    let total_hatch_segs = read_u32(&data, 60);

    let expected = 64usize
        .saturating_add((layer_count as usize).saturating_mul(32))
        .saturating_add((total_rects as usize).saturating_mul(12))
        .saturating_add((total_hatch_segs as usize).saturating_mul(20));
    if data.len() != expected {
        return Err(format!(
            "SLD1 size mismatch in {}: got {} bytes, expected {}",
            path.display(),
            data.len(),
            expected
        ));
    }

    let mut off = 64usize;
    let mut layers = Vec::with_capacity(layer_count as usize);
    for _ in 0..layer_count {
        let desc = Sld1LayerDesc {
            z_mm: read_f32(&data, off),
            thickness_mm: read_f32(&data, off + 4),
            area_cm2: read_f32(&data, off + 8),
            peel_force_n: read_f32(&data, off + 12),
            rect_offset: read_u32(&data, off + 16),
            rect_count: read_u32(&data, off + 20),
            hatch_offset: read_u32(&data, off + 24),
            hatch_count: read_u32(&data, off + 28),
        };
        if (desc.rect_offset as u64) + (desc.rect_count as u64) > (total_rects as u64) {
            return Err(format!(
                "SLD1 rect bounds overflow in {}: off={} count={} total={}",
                path.display(),
                desc.rect_offset,
                desc.rect_count,
                total_rects
            ));
        }
        if (desc.hatch_offset as u64) + (desc.hatch_count as u64) > (total_hatch_segs as u64) {
            return Err(format!(
                "SLD1 hatch bounds overflow in {}: off={} count={} total={}",
                path.display(),
                desc.hatch_offset,
                desc.hatch_count,
                total_hatch_segs
            ));
        }
        layers.push(desc);
        off += 32;
    }

    let mut rects = Vec::with_capacity(total_rects as usize);
    for _ in 0..total_rects {
        rects.push(Sld1Rect {
            x0: read_u16(&data, off),
            y0: read_u16(&data, off + 2),
            x1: read_u16(&data, off + 4),
            y1: read_u16(&data, off + 6),
            role: data[off + 8],
        });
        off += 12;
    }

    let mut hatches = Vec::with_capacity(total_hatch_segs as usize);
    for _ in 0..total_hatch_segs {
        hatches.push(Sld1HatchSeg {
            x0: read_f32(&data, off),
            y0: read_f32(&data, off + 4),
            x1: read_f32(&data, off + 8),
            y1: read_f32(&data, off + 12),
            role: data[off + 16],
        });
        off += 20;
    }

    if layer_count==0 || layer_count!=physical_layer_count || grid_nx==0 || grid_ny==0 ||
        !tile_pitch_mm.is_finite() || tile_pitch_mm<=0. || !(0.01..=0.5).contains(&layer_height_mm) ||
        bbox_min_mm.iter().chain(&bbox_max_mm).any(|v|!v.is_finite()) ||
        (0..3).any(|i|bbox_min_mm[i]>=bbox_max_mm[i]) || flags & !15!=0{
        return Err("Incomplete SLD1 layer stack or invalid dimensions".into());
    }
    let (mut cursor,mut laser)=(0usize,0usize);
    for (i,desc) in layers.iter().enumerate(){
        if desc.rect_offset as usize!=cursor || desc.hatch_offset as usize!=laser ||
            !desc.z_mm.is_finite() || !desc.peel_force_n.is_finite() || desc.peel_force_n<0. ||
            !desc.area_cm2.is_finite() || desc.thickness_mm!=layer_height_mm ||
            (desc.z_mm-(i as f32+0.5)*layer_height_mm).abs()>0.0001{
            return Err(format!("Invalid SLD1 layer directory at {}",i+1));
        }
        let start=cursor;
        cursor+=desc.rect_count as usize;
        laser+=desc.hatch_count as usize;
        let mut exposed=0u64;
        for r in &rects[start..cursor]{
            if r.x0>=r.x1 || r.y0>=r.y1 || r.x1>grid_nx || r.y1>grid_ny || r.role>RECT_ROLE_SUPPORT{
                return Err(format!("Invalid SLD1 rectangle at layer {}",i+1));
            }
            exposed+=(r.x1-r.x0) as u64*(r.y1-r.y0) as u64;
        }
        let area=exposed as f64*(tile_pitch_mm as f64).powi(2)/100.;
        if (area-desc.area_cm2 as f64).abs()>0.000001*area.max(1.){
            return Err(format!("SLD1 pixel area mismatch at layer {}",i+1));
        }
    }
    if cursor!=rects.len() || laser!=hatches.len() || hatches.iter().any(|h|h.role>HATCH_ROLE_LATTICE ||
        [h.x0,h.y0,h.x1,h.y1].iter().any(|v|!v.is_finite())){
        return Err("Unclaimed or invalid SLD1 records".into());
    }
    Ok(Sld1FileData {
        header: Sld1Header {
            magic,
            version,
            layer_count,
            physical_layer_count,
            grid_nx,
            grid_ny,
            tile_pitch_mm,
            layer_height_mm,
            flags,
            bbox_min_mm,
            bbox_max_mm,
            total_rects,
            total_hatch_segs,
            size_bytes: data.len() as u64,
        },
        layers,
        rects,
        hatches,
    })
}

fn read_u16(b: &[u8], off: usize) -> u16 {
    u16::from_le_bytes([b[off], b[off + 1]])
}

fn read_u32(b: &[u8], off: usize) -> u32 {
    u32::from_le_bytes([b[off], b[off + 1], b[off + 2], b[off + 3]])
}

fn read_f32(b: &[u8], off: usize) -> f32 {
    f32::from_le_bytes([b[off], b[off + 1], b[off + 2], b[off + 3]])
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::bvh_undercut::append_box_tris;

    fn make_box_mesh(lo: [f64; 3], hi: [f64; 3]) -> TriMeshMm {
        let mut tris = Vec::new();
        append_box_tris(&mut tris, lo, hi);
        TriMeshMm::from_tris(tris).unwrap()
    }

    #[test]
    fn sld1_binary_roundtrip_header_and_layer_integrity() {
        let tmp = std::env::temp_dir().join(format!("solid_v26_sld1_rt_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&tmp);
        std::fs::create_dir_all(&tmp).unwrap();
        let sld_path = tmp.join("box_tilted.sld");

        let mesh = make_box_mesh([0.0, 0.0, 0.0], [30.0, 24.0, 20.0]);
        let req = SlaSliceTilesRequest {
            tilt_deg: 35.0,
            layer_height_mm: 0.05,
            hollow_enabled: true,
            wall_thickness_mm: 2.0,
            lattice_infill: true,
            drain_holes_enabled: true,
            printer_arch: "bottom_up_msla".to_string(),
            out_sld_path: Some(sld_path.clone()),
            ..Default::default()
        };

        let rep = slice_sla_tiles_mesh(&mesh, "test_box", &req).expect("slice must succeed");
        assert!(sld_path.is_file());
        assert_eq!(rep.printer_arch, "bottom_up_msla");
        assert!(rep.sliced_layer_count >= 16);
        assert!(rep.physical_layer_count >= rep.sliced_layer_count);
        assert!(rep.total_rle_rects > 0);
        assert!(rep.total_hatch_vectors > 0);
        assert_eq!(rep.sld_sha256.as_ref().map(|s| s.len()), Some(64));

        let parsed = read_sld1(&sld_path).expect("read_sld1 must succeed");
        assert_eq!(parsed.header.magic, *b"SLD1");
        assert_eq!(parsed.header.version, 1);
        assert_eq!(parsed.header.layer_count, rep.sliced_layer_count);
        assert_eq!(parsed.header.physical_layer_count, rep.physical_layer_count);
        assert_eq!(parsed.header.grid_nx, rep.grid_nx);
        assert_eq!(parsed.header.grid_ny, rep.grid_ny);
        assert_eq!(parsed.header.total_rects as usize, rep.total_rle_rects);
        assert_eq!(parsed.header.total_hatch_segs as usize, rep.total_hatch_vectors);
        assert_eq!(parsed.header.size_bytes, rep.sld_size_bytes);
        assert_eq!(parsed.layers.len(), rep.sliced_layer_count as usize);
        assert!(parsed.header.flags & SLD1_FLAG_HOLLOW != 0);
        assert!(parsed.header.flags & SLD1_FLAG_LATTICE != 0);
        assert!(parsed.header.flags & SLD1_FLAG_DRAIN_HOLES != 0);
        assert!(parsed.header.flags & SLD1_FLAG_TOP_DOWN_LASER == 0);

        let _ = std::fs::remove_dir_all(&tmp);
    }

    #[test]
    fn hollow_and_honeycomb_produces_wall_and_lattice_tiles_with_25pct_resin_savings() {
        let tmp = std::env::temp_dir().join(format!("solid_v26_hollow_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&tmp);
        std::fs::create_dir_all(&tmp).unwrap();
        let sld_path = tmp.join("hollow_block.sld");

        let mesh = make_box_mesh([0.0, 0.0, 0.0], [40.0, 40.0, 40.0]);
        let req = SlaSliceTilesRequest {
            tilt_deg: 0.0,
            layer_height_mm: 0.10,
            hollow_enabled: true,
            wall_thickness_mm: 2.0,
            lattice_infill: true,
            drain_holes_enabled: true,
            printer_arch: "bottom_up_msla".to_string(),
            out_sld_path: Some(sld_path.clone()),
            ..Default::default()
        };

        let rep = slice_sla_tiles_mesh(&mesh, "hollow_block", &req).expect("slice must succeed");
        assert!(rep.wall_tile_count > 0, "wall_tile_count must be > 0");
        assert!(rep.lattice_tile_count > 0, "lattice_tile_count must be > 0");
        assert!(
            rep.hollow_volume_cm3 < rep.solid_volume_cm3,
            "hollow ({}) must be < solid ({})",
            rep.hollow_volume_cm3,
            rep.solid_volume_cm3
        );
        assert!(
            rep.resin_savings_pct >= 25.0,
            "expected >= 25% resin savings, got {}%",
            rep.resin_savings_pct
        );

        let parsed = read_sld1(&sld_path).expect("read_sld1 must succeed");
        assert!(parsed.rects.iter().any(|r| r.role == RECT_ROLE_WALL));
        assert!(parsed.rects.iter().any(|r| r.role == RECT_ROLE_LATTICE));
        // Hollow cavity should also trigger suction cup before drain and clear after drain!
        assert!(rep.suction_cups_before_drain > 0);
        assert_eq!(rep.suction_cups_after_drain, 0);

        let _ = std::fs::remove_dir_all(&tmp);
    }

    #[test]
    fn island_detector_catches_floating_overhanging_ledge() {
        // Main vertical post seated at z=0..24 + disconnected floating ledge at z=12..16.
        let mut tris = Vec::new();
        append_box_tris(&mut tris, [0.0, 0.0, 0.0], [10.0, 10.0, 24.0]);
        append_box_tris(&mut tris, [18.0, 0.0, 12.0], [30.0, 10.0, 16.0]);
        let mesh = TriMeshMm::from_tris(tris).unwrap();

        let req = SlaSliceTilesRequest {
            tilt_deg: 0.0,
            layer_height_mm: 0.25,
            hollow_enabled: false,
            lattice_infill: false,
            drain_holes_enabled: false,
            printer_arch: "bottom_up_msla".to_string(),
            ..Default::default()
        };
        let rep = slice_sla_tiles_mesh(&mesh, "floating_ledge", &req).expect("slice must succeed");
        assert!(
            rep.island_count >= 1,
            "expected >= 1 unsupported floating island, got 0"
        );
        let ledge_island = rep
            .islands
            .iter()
            .find(|i| (11.0..=13.5).contains(&i.z_mm) && i.area_mm2 > 20.0);
        assert!(
            ledge_island.is_some(),
            "expected island near z=12mm, got {:?}",
            rep.islands
        );
    }

    #[test]
    fn suction_cup_detector_flags_enclosed_cup_and_clears_with_drain_holes() {
        // Open-bottom inverted cup resting on z=0: 4 solid walls (3 mm thick) + closed top dome (z=21..24).
        let mut tris = Vec::new();
        append_box_tris(&mut tris, [0.0, 0.0, 0.0], [32.0, 3.0, 21.0]); // front wall
        append_box_tris(&mut tris, [0.0, 29.0, 0.0], [32.0, 32.0, 21.0]); // back wall
        append_box_tris(&mut tris, [0.0, 3.0, 0.0], [3.0, 29.0, 21.0]); // left wall
        append_box_tris(&mut tris, [29.0, 3.0, 0.0], [32.0, 29.0, 21.0]); // right wall
        append_box_tris(&mut tris, [0.0, 0.0, 21.0], [32.0, 32.0, 24.0]); // closed top dome
        let mesh = TriMeshMm::from_tris(tris).unwrap();

        let no_drain = slice_sla_tiles_mesh(
            &mesh,
            "inverted_cup_sealed",
            &SlaSliceTilesRequest {
                tilt_deg: 0.0,
                layer_height_mm: 0.25,
                hollow_enabled: false,
                lattice_infill: false,
                drain_holes_enabled: false,
                printer_arch: "bottom_up_msla".to_string(),
                ..Default::default()
            },
        )
        .expect("slice without drain must succeed");
        assert!(
            no_drain.suction_cups_before_drain >= 10,
            "expected strong suction cup on inverted cup, got {}",
            no_drain.suction_cups_before_drain
        );
        assert_eq!(
            no_drain.suction_cups_after_drain,
            no_drain.suction_cups_before_drain
        );

        let with_drain = slice_sla_tiles_mesh(
            &mesh,
            "inverted_cup_vented",
            &SlaSliceTilesRequest {
                tilt_deg: 0.0,
                layer_height_mm: 0.25,
                hollow_enabled: false,
                lattice_infill: false,
                drain_holes_enabled: true,
                printer_arch: "bottom_up_msla".to_string(),
                ..Default::default()
            },
        )
        .expect("slice with drain must succeed");
        assert_eq!(
            with_drain.suction_cups_before_drain,
            no_drain.suction_cups_before_drain
        );
        assert!(
            !with_drain.drain_holes_mm.is_empty(),
            "expected punched drain holes"
        );
        assert_eq!(
            with_drain.suction_cups_after_drain, 0,
            "drain holes must eliminate all vacuum traps, remaining={}",
            with_drain.suction_cups_after_drain
        );
        assert!(
            with_drain.peak_peel_force_n < no_drain.peak_peel_force_n,
            "vented peak peel ({}) should be lower than sealed ({})",
            with_drain.peak_peel_force_n,
            no_drain.peak_peel_force_n
        );
    }

    #[test]
    fn laser_hatch_generator_produces_alternating_45_and_135_scan_vectors() {
        let tmp = std::env::temp_dir().join(format!("solid_v26_laser_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&tmp);
        std::fs::create_dir_all(&tmp).unwrap();
        let sld_path = tmp.join("laser_scan.sld");

        let mesh = make_box_mesh([0.0, 0.0, 0.0], [32.0, 26.0, 18.0]);
        let req = SlaSliceTilesRequest {
            tilt_deg: 20.0,
            layer_height_mm: 0.10,
            hollow_enabled: true,
            wall_thickness_mm: 2.0,
            lattice_infill: true,
            drain_holes_enabled: true,
            printer_arch: "top_down_laser".to_string(),
            out_sld_path: Some(sld_path.clone()),
            ..Default::default()
        };

        let rep = slice_sla_tiles_mesh(&mesh, "laser_box", &req).expect("laser slice must succeed");
        assert_eq!(rep.printer_arch, "top_down_laser");
        assert!(rep.total_hatch_vectors > 0);

        let parsed = read_sld1(&sld_path).expect("read_sld1 must succeed");
        assert!(parsed.header.flags & SLD1_FLAG_TOP_DOWN_LASER != 0);

        let mut count_border = 0usize;
        let mut count_45 = 0usize;
        let mut count_135 = 0usize;
        let mut count_lattice = 0usize;

        for (l_idx, l_desc) in parsed.layers.iter().enumerate() {
            let start = l_desc.hatch_offset as usize;
            let end = start + (l_desc.hatch_count as usize);
            for h in &parsed.hatches[start..end] {
                let dx = h.x1 - h.x0;
                let dy = h.y1 - h.y0;
                match h.role {
                    HATCH_ROLE_OUTER_BORDER | HATCH_ROLE_INNER_BORDER => count_border += 1,
                    HATCH_ROLE_45 => {
                        assert_eq!(l_idx % 2, 0, "Hatch45 must appear on even layers");
                        assert!(dx > 0.0 && (dx - dy).abs() < 1e-2, "expected +45° slope, dx={} dy={}", dx, dy);
                        count_45 += 1;
                    }
                    HATCH_ROLE_135 => {
                        assert_eq!(l_idx % 2, 1, "Hatch135 must appear on odd layers");
                        assert!(dx > 0.0 && (dx + dy).abs() < 1e-2, "expected 135° slope, dx={} dy={}", dx, dy);
                        count_135 += 1;
                    }
                    HATCH_ROLE_LATTICE => count_lattice += 1,
                    other => panic!("unexpected hatch role {}", other),
                }
            }
        }

        assert!(count_border > 0, "must emit outer/inner border polylines");
        assert!(count_45 > 0, "must emit 45° laser hatch vectors on even layers");
        assert!(count_135 > 0, "must emit 135° laser hatch vectors on odd layers");
        assert!(count_lattice > 0, "must emit internal lattice scan vectors");

        let _ = std::fs::remove_dir_all(&tmp);
    }
}
