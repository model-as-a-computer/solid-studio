//! ADR-11 `.solidproj/` Directory Bundle Lifecycle, Cross-Stage Asset Manifest &
//! Strict Sandboxed Agent File-Ops Engine (100% pure Rust).

mod compat;
mod embedded;
mod files;
mod lifecycle;
pub mod lifecycle_op;
mod status;
pub use compat::blank_studio_state;
use compat::{build_ui_compat_map, parse_and_migrate_manifest};
pub use status::{
    count_manifest_stages, default_projects_root, list_projects_in_workspace, stage_counts_map,
};
pub mod sandbox;
pub mod workspace;

use sandbox::{
    append_audit_line, atomic_write_bytes, resolve_sandboxed_dir, resolve_sandboxed_path,
    sanitize_project_stem,
};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use solid_domain::{Stage, StudioState, ZoomLevel};
use solid_ingest::hex_encode;
use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use thiserror::Error;

pub const SCHEMA_VERSION: &str = "1.2";
const DEFAULT_READ_MAX_BYTES: usize = 256 * 1024;
pub const MAX_READ_BYTES: usize = 8 * 1024 * 1024;
static ID_SEQ: AtomicU64 = AtomicU64::new(1);

pub const STAGE_DIRS: [&str; 4] = ["01_brief", "02_explore", "03_tune", "04_ship"];

#[derive(Debug, Error)]
pub enum ProjectError {
    #[error("no_active_project: no .solidproj project is currently open")]
    NoActiveProject,
    #[error("dirty_guard_required: project '{project_name}' has {} unsaved change(s)", unsaved_summary.len())]
    DirtyGuardRequired {
        project_name: String,
        unsaved_summary: Vec<String>,
    },
    #[error("sandbox_violation: {0}")]
    SandboxViolation(String),
    #[error("project_not_found: {0}")]
    NotFound(String),
    #[error("E_DEST_EXISTS: destination already exists: {0}")]
    DestExists(String),
    #[error("invalid_project: {0}")]
    InvalidProject(String),
    #[error("io_error: {0}")]
    Io(String),
}

impl ProjectError {
    pub fn error_code(&self) -> &'static str {
        match self {
            Self::NoActiveProject => "no_active_project",
            Self::DirtyGuardRequired { .. } => "dirty_guard_required",
            Self::SandboxViolation(_) => "sandbox_violation",
            Self::NotFound(_) => "project_not_found",
            Self::DestExists(_) => "E_DEST_EXISTS",
            Self::InvalidProject(_) => "invalid_project",
            Self::Io(_) => "io_error",
        }
    }

    pub fn to_structured_json(&self) -> serde_json::Value {
        match self {
            Self::DirtyGuardRequired {
                project_name,
                unsaved_summary,
            } => serde_json::json!({
                "error_code": "dirty_guard_required",
                "message": self.to_string(),
                "project_name": project_name,
                "unsaved_summary": unsaved_summary,
            }),
            other => serde_json::json!({
                "error_code": other.error_code(),
                "message": other.to_string(),
            }),
        }
    }
}

pub type Result<T> = std::result::Result<T, ProjectError>;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ManifestEntry {
    pub path: String,
    pub stage: String,
    pub kind: String,
    pub size_bytes: u64,
    pub sha256: String,
    pub status: String,
    pub display_title: String,
    pub display_sub: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ProjectManifest {
    pub schema_version: String,
    pub project_id: String,
    pub name: String,
    pub template: String,
    pub created_at_utc: String,
    pub updated_at_utc: String,
    pub active_stage: Stage,
    pub zoom_level: ZoomLevel,
    pub zoom_target_id: String,
    pub fullscreen: bool,
    pub dirty: bool,
    pub delivery_stale: bool,
    pub unsaved_summary: Vec<String>,
    pub studio_state: StudioState,
    pub manifest_entries: Vec<ManifestEntry>,
    /// ADR-15 v2.0 relative path to persisted universal `AssemblyGraph` (e.g. `"01_brief/assembly_graph.json"`).
    #[serde(default)]
    pub assembly_graph_relpath: Option<String>,
    /// ADR-15 v2.0 schema flag (`true` once a universal CAD assembly has been loaded into this project).
    #[serde(default)]
    pub schema_v2: bool,
    /// Unified Makepad `solid_studio` UI card & snapshot metadata (auto-populated on save so
    /// `solid-gen`, `solid-mcp`, and `solid_studio` share the exact same `.solidproj/project.json`).
    #[serde(flatten, default)]
    pub ui_compat: serde_json::Map<String, serde_json::Value>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct StageFileCounts {
    pub brief: usize,
    pub explore: usize,
    pub tune: usize,
    pub ship: usize,
    pub total: usize,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ProjectIntegritySummary {
    pub verified: usize,
    pub modified: usize,
    pub missing: usize,
    pub all_verified: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ProjectStatusReport {
    pub open: bool,
    pub project_path: Option<String>,
    pub project_id: Option<String>,
    pub name: Option<String>,
    pub schema_version: String,
    pub active_stage: Option<Stage>,
    pub zoom_level: Option<ZoomLevel>,
    pub fullscreen: bool,
    pub batch_volume: Option<u32>,
    pub unit_tco_cny: Option<f64>,
    pub dirty: bool,
    pub delivery_stale: bool,
    pub unsaved_summary: Vec<String>,
    pub counts: StageFileCounts,
    pub recent_snapshots: Vec<String>,
    pub integrity: ProjectIntegritySummary,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ProjectHubCard {
    pub project_path: String,
    pub folder_name: String,
    pub project_id: String,
    pub name: String,
    pub template: String,
    pub updated_at_utc: String,
    pub active_stage: Stage,
    pub zoom_level: ZoomLevel,
    pub batch_volume: u32,
    pub unit_tco_cny: f64,
    pub all_gates_passed: bool,
    pub counts: StageFileCounts,
    pub dirty: bool,
    pub delivery_stale: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ProjectCloseReport {
    pub closed_project_path: String,
    pub closed_project_name: String,
    pub saved_before_close: bool,
    pub status: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AuditEvent {
    pub ts_utc: String,
    pub op: String,
    pub path: String,
    pub sha256: Option<String>,
    pub detail: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct FsListEntry {
    pub path: String,
    pub stage: String,
    pub kind: String,
    pub size_bytes: u64,
    pub sha256: String,
    pub status: String,
    pub display_title: String,
    pub display_sub: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct FsReadResult {
    pub path: String,
    pub stage: String,
    pub kind: String,
    pub is_binary: bool,
    pub size_bytes: u64,
    pub sha256: String,
    pub truncated: bool,
    pub content: Option<String>,
    pub format_magic: Option<String>,
    pub header_preview: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct FsDeleteResult {
    pub op: String,
    pub path: String,
    pub trash_id: String,
    pub trash_rel_path: String,
    pub recoverable: bool,
    pub dirty: bool,
}

/// Live active `.solidproj/` project manager maintained by `solid-gen` and `solid-mcp`.
#[derive(Debug, Clone, Default)]
pub struct ProjectManager {
    pub active_root: Option<PathBuf>,
    pub manifest: Option<ProjectManifest>,
    /// ADR-15 v2.0 universal `AssemblyGraph` synchronized with `01_brief/assembly_graph.json`.
    pub active_assembly: Option<solid_domain::AssemblyGraph>,
    // Standalone saves must acknowledge the same base as desktop saves.
    workspace_base: Option<String>,
    incompatible_changes: bool,
}

impl ProjectManager {
    pub fn is_open(&self) -> bool {
        self.active_root.is_some() && self.manifest.is_some()
    }

    pub fn active_root(&self) -> Result<&Path> {
        self.active_root
            .as_deref()
            .ok_or(ProjectError::NoActiveProject)
    }

    /// Update the in-memory v2.0 `AssemblyGraph` and mark the open project dirty if present.
    pub fn set_assembly_graph(
        &mut self,
        assembly: Option<solid_domain::AssemblyGraph>,
        note: &str,
    ) {
        if self.has_workspace() && assembly.is_some() {
            self.incompatible_changes = true;
        }
        self.active_assembly = assembly;
        if let Some(ref mut m) = self.manifest {
            if self.active_assembly.is_some() {
                m.schema_v2 = true;
                m.assembly_graph_relpath = Some("01_brief/assembly_graph.json".to_string());
                m.dirty = true;
                if !note.is_empty() && !m.unsaved_summary.iter().any(|s| s == note) {
                    m.unsaved_summary.push(note.to_string());
                }
                m.updated_at_utc = now_utc_iso();
            }
        }
    }

    /// Record an in-memory engineering mutation (e.g. from `dfm_apply_decision`, `bom_switch_process`,
    /// `moldflow_run_fast`, `zoom_navigate`) on the active project so `dirty`, `delivery_stale`,
    /// and `unsaved_summary` stay live-synced.
    pub fn mark_state_mutated(
        &mut self,
        summary_note: &str,
        affects_delivery: bool,
        new_state: StudioState,
    ) {
        if self.has_workspace() {
            self.incompatible_changes = true;
        }
        if let Some(ref mut m) = self.manifest {
            m.active_stage = new_state.active_stage;
            m.zoom_level = new_state.zoom.current_level;
            m.zoom_target_id = new_state.zoom.target_id.clone();
            m.fullscreen = new_state.zoom.fullscreen;
            m.studio_state = new_state;
            m.dirty = true;
            if affects_delivery {
                m.delivery_stale = true;
                for e in &mut m.manifest_entries {
                    if e.stage == "ship" && e.path.ends_with(".zip") {
                        e.status = "stale".to_string();
                    }
                }
            }
            if !summary_note.is_empty() && !m.unsaved_summary.iter().any(|s| s == summary_note) {
                m.unsaved_summary.push(summary_note.to_string());
            }
            m.updated_at_utc = now_utc_iso();
        }
    }

    /// Synchronize the in-memory `StudioState` into the active project manifest without forcing dirty.
    pub fn sync_studio_state(&mut self, new_state: StudioState) {
        if let Some(ref mut m) = self.manifest {
            m.active_stage = new_state.active_stage;
            m.zoom_level = new_state.zoom.current_level;
            m.zoom_target_id = new_state.zoom.target_id.clone();
            m.fullscreen = new_state.zoom.fullscreen;
            m.studio_state = new_state;
        }
    }

    /// Mark delivery artifacts as freshly exported (`delivery_stale = false`).
    pub fn mark_delivery_fresh(&mut self, new_state: StudioState) {
        if self.has_workspace() {
            return;
        }
        if !solid_domain::passed_all_gates(&new_state.gates)
            || !new_state.last_delivery.as_ref().is_some_and(|d| {
                !d.reference_only && d.all_gates_passed && solid_domain::passed_all_gates(&d.gates)
            })
        {
            self.mark_state_mutated("Delivery gates incomplete", true, new_state);
            return;
        }
        if let Some(ref mut m) = self.manifest {
            m.active_stage = new_state.active_stage;
            m.zoom_level = new_state.zoom.current_level;
            m.zoom_target_id = new_state.zoom.target_id.clone();
            m.fullscreen = new_state.zoom.fullscreen;
            m.studio_state = new_state;
            m.delivery_stale = false;
            for e in &mut m.manifest_entries {
                if e.stage == "ship" && e.status == "stale" {
                    e.status = "verified".to_string();
                }
            }
            m.updated_at_utc = now_utc_iso();
        }
    }

    /// Update display metadata for a tracked manifest entry (used by seeding & UI badges).
    pub fn set_manifest_entry_meta(&mut self, rel_path: &str, title: &str, sub: &str) {
        if let Some(ref mut m) = self.manifest {
            if let Some(e) = m.manifest_entries.iter_mut().find(|e| e.path == rel_path) {
                e.display_title = title.to_string();
                e.display_sub = sub.to_string();
            }
        }
    }

    fn reserve_current(&self, root: &Path) -> Result<solid_domain::storage::ProjectLock> {
        let lock = sandbox::lock_project(root).map_err(ProjectError::Io)?;
        solid_domain::storage::check_tree(root).map_err(ProjectError::SandboxViolation)?;
        let path = root.join("project.json");
        let current = match fs::read(&path) {
            Ok(bytes) => Some(sha256_bytes(&bytes)),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => None,
            Err(e) => return Err(ProjectError::Io(e.to_string())),
        };
        if current != self.workspace_base {
            return Err(ProjectError::InvalidProject(
                "Project changed on disk. Reopen before saving.".into(),
            ));
        }
        Ok(lock)
    }

    fn enforce_dirty_guard(&self, force_discard_dirty: bool) -> Result<()> {
        if let Some(ref m) = self.manifest {
            if m.dirty && !force_discard_dirty {
                return Err(ProjectError::DirtyGuardRequired {
                    project_name: m.name.clone(),
                    unsaved_summary: m.unsaved_summary.clone(),
                });
            }
        }
        Ok(())
    }

    fn write_audit(
        &self,
        op: &str,
        path: &str,
        sha256: Option<String>,
        detail: &str,
    ) -> Result<()> {
        if let Some(ref root) = self.active_root {
            let ev = AuditEvent {
                ts_utc: now_utc_iso(),
                op: op.to_string(),
                path: path.to_string(),
                sha256,
                detail: detail.to_string(),
            };
            let line = serde_json::to_string(&ev).map_err(|e| ProjectError::Io(e.to_string()))?;
            // Studio attaches to a project for inspection before the user
            // decides to migrate or save. Keep that navigation history local.
            // Changes, file operations and standalone MCP sessions retain
            // the normal per-project audit trail.
            if matches!(op, "project_load" | "project_close")
                && std::env::var("SOLID_STUDIO_CLIENT").as_deref() == Ok("1")
            {
                let session = solid_domain::resolve_solidworks_home().join("out/studio_sessions");
                append_audit_line(&session, &line).map_err(ProjectError::Io)?;
            } else {
                append_audit_line(root, &line).map_err(ProjectError::Io)?;
            }
        }
        Ok(())
    }
}

fn upsert_manifest_entry(entries: &mut Vec<ManifestEntry>, item: ManifestEntry) {
    if let Some(pos) = entries.iter().position(|e| e.path == item.path) {
        entries[pos] = item;
    } else {
        entries.push(item);
    }
}

fn mark_ship_zip_stale(entries: &mut [ManifestEntry]) {
    for e in entries {
        if e.stage == "ship" && e.path.ends_with(".zip") {
            e.status = "stale".to_string();
        }
    }
}

fn sha256_bytes(bytes: &[u8]) -> String {
    hex_encode(&Sha256::digest(bytes))
}

fn hash_file_bytes(path: &Path) -> Result<(u64, String)> {
    solid_ingest::sha256_file(path).map_err(|e| ProjectError::Io(e.to_string()))
}

fn fresh_project_id(stem: &str) -> String {
    let seq = ID_SEQ.fetch_add(1, Ordering::Relaxed);
    let secs = epoch_secs();
    format!(
        "proj_{}_{}_{}_{}",
        stem.to_ascii_lowercase(),
        secs,
        std::process::id(),
        seq
    )
}

#[cfg(not(target_arch = "wasm32"))]
#[allow(clippy::disallowed_types, clippy::disallowed_methods)]
fn epoch_secs() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(1_798_087_200)
}

#[cfg(target_arch = "wasm32")]
fn epoch_secs() -> u64 {
    1_798_087_200
}

/// Format current UTC timestamp as ISO-8601 (`YYYY-MM-DDTHH:MM:SSZ`) with zero extra crate deps.
pub fn now_utc_iso() -> String {
    let secs = epoch_secs();
    solid_domain::utc_timestamp(secs)
}

#[cfg(test)]
mod recovery_tests;
#[cfg(test)]
mod tests;
