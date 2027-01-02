use super::ProcessKind;
use serde::{Deserialize, Serialize};

// =============================================================================
// ADR-10 Part A: Real Open CASCADE (OCCT) B-Rep Geometry Engine Models
// =============================================================================

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct OcctInspectReport {
    pub input_path: String,
    pub occt_version: String,
    pub solid_count: usize,
    pub shell_count: usize,
    pub face_count: usize,
    pub edge_count: usize,
    pub bbox_min_mm: [f64; 3],
    pub bbox_max_mm: [f64; 3],
    pub dims_mm: [f64; 3],
    pub volume_cm3: f64,
    pub surface_area_cm2: f64,
    pub brep_valid: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct OcctDfmEditRequest {
    pub input_step: String,
    pub output_step: String,
    pub output_stl: Option<String>,
    pub draft_deg: Option<f64>,
    pub fillet_mm: Option<f64>,
    pub coring_mm: Option<f64>,
    pub shrinkage_pct: Option<f64>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct OcctDfmEditResult {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cavity_measurement: Option<solid_geometry::dfm::cavity::Measurement>,
    pub input_path: String,
    pub output_step_path: String,
    pub output_stl_path: Option<String>,
    pub occt_version: String,
    pub operations_applied: Vec<String>,
    pub before: OcctInspectReport,
    pub after: OcctInspectReport,
    pub scale_factor_applied: f64,
    pub output_step_sha256: String,
    pub output_step_size_bytes: u64,
    pub brep_check_passed: bool,
}

// =============================================================================
// Phase 2 (v2.3 / v0.9.0): Native OCCT STEP Import, True B-Rep DFM & 3D Structural FEA
// =============================================================================

/// Tool 50: Single solid/part entry extracted from a native STEP B-Rep assembly via OCCT.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct StepPartEntry {
    pub part_id: String,
    pub name: String,
    pub solid_index: usize,
    pub face_count: usize,
    pub edge_count: usize,
    pub triangle_count: usize,
    pub volume_cm3: f64,
    pub bbox_min_mm: [f64; 3],
    pub bbox_max_mm: [f64; 3],
    pub dims_mm: [f64; 3],
    pub brep_valid: bool,
    /// Certified bidirectional upper bound for corrections to the tessellation only.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub seam_correction_mm: Option<f64>,
    pub recommended_process: ProcessKind,
    pub stl_path: String,
    pub meshbin_path: String,
    /// Present only for an unambiguous, independently reimported body.
    #[serde(default)]
    pub brep_path: Option<String>,
    #[serde(default)]
    pub brep_sha256: Option<String>,
    #[serde(default)]
    pub step_entity: Option<u64>,
    #[serde(default)]
    pub step_instance_path: Vec<u64>,
}

/// Tool 50: `cad_import_step` response manifest.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CadImportStepReport {
    pub input_path: String,
    #[serde(default)]
    pub input_sha256: String,
    pub out_dir: String,
    pub solver_backend: String,
    pub occt_version: String,
    pub cache_hit: bool,
    pub solve_time_ms: u64,
    pub part_count: usize,
    pub total_volume_cm3: f64,
    pub bbox_min_mm: [f64; 3],
    pub bbox_max_mm: [f64; 3],
    pub bbox_mm: [f64; 3],
    pub meshbin_paths: Vec<String>,
    pub step_assembly_json_path: String,
    pub assembly_graph_path: String,
    pub parts: Vec<StepPartEntry>,
}

/// Tool 51: `cad_apply_dfm_brep` response (OCCT true B-Rep export OR pure-Rust mesh DFM transform).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CadApplyDfmBrepReport {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cavity_measurement: Option<solid_geometry::dfm::cavity::Measurement>,
    pub input_path: String,
    pub process: String,
    pub geometry_backend: String,
    pub occt_version: Option<String>,
    pub solve_time_ms: u64,
    pub operations_applied: Vec<String>,
    pub output_step_path: Option<String>,
    pub output_step_sha256: Option<String>,
    pub output_stl_path: String,
    pub output_meshbin_path: String,
    pub spec_json_path: String,
    pub roundtrip_reread_ok: bool,
    pub valid_solid: bool,
    pub before_volume_cm3: f64,
    pub after_volume_cm3: f64,
    pub volume_delta_pct: f64,
    pub before_dims_mm: [f64; 3],
    pub after_dims_mm: [f64; 3],
    pub before_face_count: usize,
    pub after_face_count: usize,
}

/// Tool 65 (`ADR-24`): Dimension / GD&T / thread / roughness callout placed on the ISO 2D drawing.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DrawingCalloutItem {
    pub kind: String,
    pub label: String,
    pub value_mm: Option<f64>,
    pub tolerance: String,
}

/// Tool 65 (`ADR-24`): `drawing_export_iso_2d_pdf` real vector ISO 128 engineering drawing PDF report.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Iso2dDrawingPdfReport {
    #[serde(default)]
    pub mesh_sha256: String,
    #[serde(default)]
    pub batch_qty: u32,
    #[serde(default)]
    pub process: Option<ProcessKind>,
    pub part_id: String,
    pub source_path: String,
    pub pdf_path: String,
    pub pdf_size_bytes: u64,
    pub pdf_sha256: String,
    pub projection_backend: String,
    pub views_rendered: Vec<String>,
    pub bbox_mm: [f64; 3],
    pub material_label: String,
    pub finish_spec: String,
    pub general_tolerance: String,
    pub callout_count: usize,
    pub callouts: Vec<DrawingCalloutItem>,
    pub vector_segment_count: usize,
    pub hatch_line_count: usize,
    pub valid_pdf_header: bool,
    pub solve_time_ms: u64,
}
