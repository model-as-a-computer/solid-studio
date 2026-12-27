use serde::{Deserialize, Serialize};

// =============================================================================
// ADR-14 Direct 3D Print Bay Types (Slicer, Plate Manifest, Virtual/LAN Printers)
// =============================================================================

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AmsTray {
    pub tray_index: usize,
    pub label: String,
    pub material: String,
    pub color_name: String,
    pub color_hex: String,
    pub remaining_grams: f64,
    pub nozzle_temp_c: f64,
    pub bed_temp_c: f64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PrinterDeviceInfo {
    pub printer_id: String,
    pub name: String,
    pub model: String,
    pub protocol: String,
    pub is_virtual: bool,
    pub online: bool,
    pub bed_mm: [f64; 3],
    pub nozzle_current_c: f64,
    pub nozzle_target_c: f64,
    pub bed_current_c: f64,
    pub bed_target_c: f64,
    pub state: String,
    pub active_tray_index: usize,
    pub ams_trays: Vec<AmsTray>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct NestedPlatePart {
    pub index: usize,
    /// XYZ positions in millimetres, before any plate translation.
    #[serde(default)]
    pub source_mesh_sha256: String,
    #[serde(default)]
    pub translation_mm: [f64; 3],
    #[serde(default)]
    pub first_layer_moves: usize,
    pub part_id: String,
    pub display_name: String,
    pub source_stl: String,
    pub pos_xy_mm: [f64; 2],
    pub size_mm: [f64; 3],
    pub triangles: usize,
    pub overhang_warnings: usize,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PrintPlateManifest {
    pub schema_version: String,
    #[serde(default)]
    pub review_only: bool,
    #[serde(default)]
    pub slicer_engine: String,
    #[serde(default)]
    pub gcode_path: String,
    #[serde(default)]
    pub gcode_sha256: String,
    #[serde(default)]
    pub beads_path: String,
    #[serde(default)]
    pub beads_sha256: String,
    #[serde(default)]
    pub bed_origin: String,
    pub plate_id: String,
    pub printer_id: String,
    pub material: String,
    pub part_count: usize,
    pub bed_mm: [u32; 3],
    pub layer_height_mm: f64,
    pub total_layers: u32,
    pub preview_layer: u32,
    pub preview_z_mm: f64,
    pub filament_grams: f64,
    pub filament_cost_cny: f64,
    pub estimated_time_min: u32,
    pub estimated_time_label: String,
    pub overhang_warnings: u32,
    pub first_layer_ok: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub printing_bucket_tco_cny: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub molds_saved: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub robot_tco_cny: Option<f64>,
    pub gcode_3mf_path: String,
    pub gcode_3mf_size_bytes: u64,
    pub gcode_3mf_sha256: String,
    pub preview_meshbin_path: String,
    pub preview_meshbin_size_bytes: u64,
    pub preview_meshbin_sha256: String,
    pub manifest_json_path: String,
    pub total_triangles: usize,
    pub parts: Vec<NestedPlatePart>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PrinterJobStatus {
    pub printer_id: String,
    pub printer_name: String,
    pub state: String,
    pub job_name: Option<String>,
    pub plate_job_path: Option<String>,
    pub ams_tray_index: usize,
    pub ams_material: String,
    pub current_layer: u32,
    pub total_layers: u32,
    pub current_z_mm: f64,
    pub progress_pct: f64,
    pub remaining_min: u32,
    pub nozzle_current_c: f64,
    pub nozzle_target_c: f64,
    pub bed_current_c: f64,
    pub bed_target_c: f64,
    pub first_layer_ok: bool,
    pub eight_gates_passed: bool,
    pub message: String,
}

/// Tool 55: `printer_dispatch_job` queued/dispatched print job telemetry.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PrinterDispatchJobReport {
    pub job_id: String,
    #[serde(default)]
    pub file_sha256: String,
    pub file_path: String,
    pub file_size_bytes: u64,
    pub printer_profile: String,
    pub printer_name: String,
    pub requested_mode: String,
    pub effective_mode: String,
    pub endpoint_reachable: bool,
    pub build_volume_mm: [f64; 3],
    pub part_dims_mm: [f64; 3],
    pub fits_build_volume: bool,
    pub layer_count: u32,
    pub estimated_duration_min: f64,
    pub estimated_material_g: f64,
    pub status: String,
    pub progress_pct: f64,
    pub jobs_db_path: String,
    pub queue_depth: usize,
}

// =============================================================================
// v2.6 (`v1.1.0`): Pure-Rust True `SLD1` SLA Tile & Laser Hatch Slicer (Tool 58)
// =============================================================================

/// Tool 58: Single unsupported floating island detected on slice `layer` (zero 8-connected overlap with `layer - 1`).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SlaIslandSpot {
    pub layer: usize,
    pub z_mm: f64,
    pub x_mm: f64,
    pub y_mm: f64,
    pub area_mm2: f64,
}

/// Tool 58: `sla_slice_tiles` full pure-Rust SLA Tile + Laser Hatch + Photopolymer DFM report.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SlaSliceTilesReport {
    #[serde(default)]
    pub support_tips_mm: Vec<[f64; 3]>,
    #[serde(default)]
    pub support_pixels: usize,
    #[serde(default)]
    pub analysis_pitch_mm: f64,
    #[serde(default)]
    pub peak_force_layer: usize,
    pub part_id: String,
    pub mesh_path: String,
    pub printer_arch: String,
    pub solver_backend: String,
    pub solve_time_ms: u64,
    pub tilt_deg: f64,
    pub layer_height_mm: f64,
    #[serde(default)]
    pub oriented_height_mm: f64,
    pub physical_layer_count: u32,
    pub sliced_layer_count: u32,
    pub grid_nx: u16,
    pub grid_ny: u16,
    pub tile_pitch_mm: f64,
    pub bbox_min_mm: [f32; 3],
    pub bbox_max_mm: [f32; 3],
    pub hollow_enabled: bool,
    pub wall_thickness_mm: f64,
    pub lattice_infill: bool,
    pub drain_holes_enabled: bool,
    pub drain_holes_mm: Vec<[f32; 3]>,
    pub solid_volume_cm3: f64,
    pub hollow_volume_cm3: f64,
    pub resin_savings_pct: f64,
    pub wall_tile_count: usize,
    pub lattice_tile_count: usize,
    pub total_rle_rects: usize,
    pub total_hatch_vectors: usize,
    pub island_count: usize,
    pub islands: Vec<SlaIslandSpot>,
    pub suction_cups_before_drain: usize,
    pub suction_cups_after_drain: usize,
    pub peak_layer: usize,
    pub peak_area_cm2: f64,
    pub peak_peel_force_n: f64,
    pub layer_areas_cm2: Vec<f32>,
    pub sld_path: Option<String>,
    pub sld_size_bytes: u64,
    pub sld_sha256: Option<String>,
}

impl SlaSliceTilesReport {
    /// All cured mask pixels including support structures, in cubic cm.
    /// Net model resin and hollowing savings remain separate fields.
    pub fn cured_resin_cm3(&self) -> f64 {
        let pixels = self.wall_tile_count as f64
            + self.lattice_tile_count as f64
            + self.support_pixels as f64;
        (pixels * self.tile_pitch_mm.powi(2) * self.layer_height_mm).round() / 1000.
    }
}
