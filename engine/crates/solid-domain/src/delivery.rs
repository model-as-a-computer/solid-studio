use super::ProcessKind;
use serde::{Deserialize, Serialize};

/// ADR-15 Per-File Checksum Entry Inside an Atomic Manufacturing Unit Package.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct UnitDeliverableFile {
    pub rel_path: String,
    pub kind: String,
    pub size_bytes: u64,
    pub sha256: String,
}

/// ADR-15 Single Packaged Manufacturing / Atomic Unit Deliverable Folder.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct UnitDeliverablePackage {
    pub unit_id: String,
    pub unit_slug: String,
    pub display_name: String,
    pub process: ProcessKind,
    pub locked_indivisible: bool,
    pub part_ids: Vec<String>,
    pub dir_path: String,
    pub files: Vec<UnitDeliverableFile>,
}

/// ADR-15 Complete Unit-Packaged Delivery Report (`units_manifest.json`).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AtomicUnitsDeliveryReport {
    pub schema_version: String,
    pub assembly_name: String,
    pub out_dir: String,
    pub manifest_path: String,
    /// Only the response carries the digest of the final manifest bytes.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub manifest_sha256: String,
    #[serde(default)]
    pub source_sha256: String,
    /// Old atomic packages have no approval record and remain drafts.
    #[serde(default)]
    pub status: String,
    #[serde(default)]
    pub invalid_solid_ids: Vec<String>,
    pub total_units: usize,
    pub total_files: usize,
    pub units: Vec<UnitDeliverablePackage>,
}

// =============================================================================
// Phase 3 (v2.4 / v1.0.0): Full 4-Process Deliverables, Printer Queue,
// Autonomous Multi-Step Optimizer & Full Project Lifecycle (Tools 54..57)
// =============================================================================

/// Tool 54: Single validated file record in `export_process_deliverables` manifest.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ProcessDeliverableFile {
    pub relative_path: String,
    pub category: String,
    pub format: String,
    pub size_bytes: u64,
    pub sha256: String,
    pub validated: bool,
    pub validation_note: String,
}

/// Tool 54: `export_process_deliverables` full verified 5-process factory-ready manufacturing pack manifest.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ProcessDeliverablesReport {
    pub assembly_name: String,
    pub batch_qty: u32,
    pub out_dir: String,
    pub manifest_path: String,
    pub manifest_sha256: String,
    pub solve_time_ms: u64,
    pub bom_csv_path: String,
    pub mold_report_md_path: String,
    pub mold_report_html_path: String,
    pub cnc_setup_sheet_path: String,
    pub sla_exposure_spec_path: String,
    pub fdm_gcode_count: usize,
    pub mold_asset_count: usize,
    pub cnc_nc_count: usize,
    pub sla_supported_stl_count: usize,
    #[serde(default)]
    pub cnc_drawing_pdf_count: usize,
    #[serde(default)]
    pub sls_3mf_count: usize,
    #[serde(default)]
    pub sla_ctb_count: usize,
    #[serde(default)]
    pub assembly_guide_pdf_path: Option<String>,
    #[serde(default)]
    pub release_gates_passed: usize,
    #[serde(default)]
    pub release_gates_total: usize,
    pub total_files: usize,
    pub all_validated: bool,
    pub files: Vec<ProcessDeliverableFile>,
}

/// Tool 57: Single conversation turn stored in `<project_dir>/chat_history.json`.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ChatHistoryTurn {
    pub turn_id: usize,
    pub timestamp_unix: u64,
    pub role: String,
    pub content: String,
}

/// Tool 57: Summary row for `project_lifecycle_op(action="list")`.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LifecycleProjectSummary {
    pub project_name: String,
    pub project_dir: String,
    pub has_project_json: bool,
    pub chat_turn_count: usize,
}

/// Tool 57: `project_lifecycle_op` unified response.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ProjectLifecycleOpReport {
    pub action: String,
    pub project_dir: Option<String>,
    pub project_name: Option<String>,
    pub project_json_touched: bool,
    pub chat_history_path: Option<String>,
    pub chat_turn_count: usize,
    pub chat_turns: Vec<ChatHistoryTurn>,
    pub projects: Vec<LifecycleProjectSummary>,
}

/// A parts-only issue has its own revision and cannot attest robot motion or
/// installation into the parent assembly. Keys are canonical engine part IDs.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SubsystemIssue {
    pub parent_revision: String,
    pub version: String,
    pub member_paths: std::collections::BTreeMap<String, String>,
}

impl SubsystemIssue {
    pub fn revision(&self) -> Result<String, String> {
        use sha2::{Digest, Sha256};
        if self.member_paths.is_empty() || self.parent_revision.len() != 64
            || !self.parent_revision.bytes().all(|b| b.is_ascii_hexdigit())
        {
            return Err("Invalid subsystem revision".into());
        }
        let bytes = serde_json::to_vec(&("subsystem-parts-v1", self)).map_err(|e| e.to_string())?;
        Ok(format!("{:x}", Sha256::digest(bytes)))
    }
}
