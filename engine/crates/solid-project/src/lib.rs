//! ADR-11 `.solidproj/` Directory Bundle Lifecycle, Cross-Stage Asset Manifest &
//! Strict Sandboxed Agent File-Ops Engine (100% pure Rust).

pub mod lifecycle_op;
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
    pub fn set_assembly_graph(&mut self, assembly: Option<solid_domain::AssemblyGraph>, note: &str) {
        if self.has_workspace() && assembly.is_some(){self.incompatible_changes=true;}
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
        if self.has_workspace(){self.incompatible_changes=true;}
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
        if self.has_workspace(){return;}
        if !solid_domain::passed_all_gates(&new_state.gates) || !new_state.last_delivery.as_ref()
            .is_some_and(|d| !d.reference_only && d.all_gates_passed && solid_domain::passed_all_gates(&d.gates)) {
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

    /// 1. `project_new(name, root_dir, template)` — create canonical `.solidproj/` directory bundle.
    pub fn project_new(
        &mut self,
        name: &str,
        root_dir: &Path,
        template: &str,
        initial_state: StudioState,
        force_discard_dirty: bool,
    ) -> Result<ProjectManifest> {
        self.enforce_dirty_guard(force_discard_dirty)?;

        let stem = sanitize_project_stem(name);
        let folder_name = if stem.ends_with(".solidproj") {
            stem.clone()
        } else {
            format!("{}.solidproj", stem)
        };
        let proj_root = root_dir.join(&folder_name);
        if proj_root.is_symlink() {
            return Err(ProjectError::SandboxViolation("Linked project directory".into()));
        }
        // P0-01: Refuse to overwrite an existing / occupied project directory!
        if proj_root.join("project.json").is_file()
            || (proj_root.is_dir()
                && fs::read_dir(&proj_root)
                    .map(|mut rd| rd.next().is_some())
                    .unwrap_or(false))
        {
            return Err(ProjectError::DestExists(proj_root.display().to_string()));
        }
        fs::create_dir_all(&proj_root).map_err(|e| ProjectError::Io(e.to_string()))?;
        for sub in [
            "01_brief",
            "02_explore",
            "03_tune",
            "04_ship",
            "snapshots",
            "agent_log",
            ".trash",
        ] {
            fs::create_dir_all(proj_root.join(sub))
                .map_err(|e| ProjectError::Io(e.to_string()))?;
        }

        let ts = now_utc_iso();
        let pid = fresh_project_id(&stem);
        let tmpl = if template.trim().is_empty() {
            "adora_nano".to_string()
        } else {
            template.trim().to_string()
        };

        let manifest = ProjectManifest {
            schema_version: SCHEMA_VERSION.to_string(),
            project_id: pid,
            name: name.trim().to_string(),
            template: tmpl,
            created_at_utc: ts.clone(),
            updated_at_utc: ts,
            active_stage: initial_state.active_stage,
            zoom_level: initial_state.zoom.current_level,
            zoom_target_id: initial_state.zoom.target_id.clone(),
            fullscreen: initial_state.zoom.fullscreen,
            dirty: false,
            delivery_stale: true,
            unsaved_summary: Vec::new(),
            studio_state: initial_state,
            manifest_entries: Vec::new(),
            assembly_graph_relpath: None,
            schema_v2: false,
            ui_compat: serde_json::Map::new(),
        };

        self.active_root = Some(proj_root.clone());
        self.manifest = Some(manifest);
        self.active_assembly = None;

        self.workspace_base=None;
        self.incompatible_changes=false;

        // Write initial canonical stage JSON files & project.json atomically
        self.project_save(None)?;
        self.write_audit(
            "project_new",
            "project.json",
            None,
            &format!("Created project '{}' ({})", name, proj_root.display()),
        )?;

        Ok(self.manifest.clone().unwrap())
    }

    /// 2. `project_load(project_path, force_discard_dirty)` — validate manifest & SHA-256 checksums.
    pub fn project_load(
        &mut self,
        project_path: &Path,
        force_discard_dirty: bool,
    ) -> Result<(ProjectManifest, ProjectIntegritySummary)> {
        self.load_project(project_path, force_discard_dirty, true)
    }

    fn load_project(&mut self, project_path: &Path, force_discard_dirty: bool, log: bool)
        -> Result<(ProjectManifest, ProjectIntegritySummary)> {
        self.enforce_dirty_guard(force_discard_dirty)?;

        if !project_path.is_dir() {
            return Err(ProjectError::NotFound(format!(
                "Project directory not found: {}",
                project_path.display()
            )));
        }
        solid_domain::storage::check_tree(project_path).map_err(ProjectError::SandboxViolation)?;
        let manifest_path = project_path.join("project.json");
        if !manifest_path.is_file() {
            return Err(ProjectError::InvalidProject(format!(
                "Missing project.json inside {}",
                project_path.display()
            )));
        }
        let raw = fs::read_to_string(&manifest_path)
            .map_err(|e| ProjectError::Io(e.to_string()))?;
        let mut manifest = parse_and_migrate_manifest(&raw, project_path)?;

        let canonical_root = fs::canonicalize(project_path)
            .map_err(|e| ProjectError::Io(e.to_string()))?;

        // Verify SHA-256 integrity of every tracked manifest entry
        let mut verified = 0usize;
        let mut modified = 0usize;
        let mut missing = 0usize;
        for entry in &mut manifest.manifest_entries {
            resolve_sandboxed_path(&canonical_root, &entry.path).map_err(ProjectError::SandboxViolation)?;
            match resolve_sandboxed_path(&canonical_root, &entry.path) {
                Ok(sp) if sp.abs_path.is_file() => {
                    if let Ok((sz, sha)) = hash_file_bytes(&sp.abs_path) {
                        entry.size_bytes = sz;
                        if sha == entry.sha256 {
                            if entry.status != "stale" {
                                entry.status = "verified".to_string();
                            }
                            verified += 1;
                        } else {
                            entry.status = "modified".to_string();
                            modified += 1;
                        }
                    } else {
                        entry.status = "missing".to_string();
                        missing += 1;
                    }
                }
                _ => {
                    entry.status = "missing".to_string();
                    missing += 1;
                }
            }
        }

        // Restore persisted AssemblyGraph if present inside `.solidproj/`, rebase embedded meshes,
        // and verify per-part geometry_sha256 integrity (P0-02).
        let desktop=manifest.ui_compat.contains_key("workspace_revision");
        let mut restored_asm: Option<solid_domain::AssemblyGraph> = (!desktop)
            .then(||manifest.assembly_graph_relpath.as_deref().unwrap_or("01_brief/assembly_graph.json"))
            .and_then(|rel| {
                let p = resolve_sandboxed_path(&canonical_root,rel).ok()?.abs_path;
                fs::read(&p)
                    .ok()
                    .and_then(|b| serde_json::from_slice::<solid_domain::AssemblyGraph>(&b).ok())
            });
        if let Some(ref mut asm) = restored_asm {
            for p in &mut asm.parts {
                let safe_id = sanitize_project_stem(&p.part_id);
                let embedded = canonical_root
                    .join("01_brief/meshes")
                    .join(format!("{}.meshbin", safe_id));
                if embedded.is_file() {
                    p.meshbin_path = embedded.display().to_string();
                    p.source_mesh_path = embedded.display().to_string();
                    // Verify saved geometry_sha256 against actual embedded mesh if recorded
                    if let Some(ref expected_sha) = p.metrics.geometry_sha256 {
                        if let Ok(actual_sha) = compute_sm3d_geometry_sha256(&embedded) {
                            if &actual_sha != expected_sha {
                                modified += 1;
                            }
                        }
                    }
                } else {
                    // A manifest cannot authorize reads of arbitrary host files.
                    p.meshbin_path = embedded.display().to_string();
                    p.source_mesh_path = p.meshbin_path.clone();
                    missing += 1;
                }
            }
        }

        let integrity = ProjectIntegritySummary {
            verified,
            modified,
            missing,
            all_verified: modified == 0 && missing == 0,
        };

        // P1-10: Any modified or missing tracked dependency MUST invalidate signoff & mark delivery stale!
        if !integrity.all_verified {
            manifest.delivery_stale = true;
            manifest
                .ui_compat
                .insert("signed_off".to_string(), serde_json::json!(false));
        }

        self.active_root = Some(canonical_root.clone());
        self.manifest = Some(manifest.clone());
        self.active_assembly = restored_asm;
        self.workspace_base=Some(sha256_bytes(raw.as_bytes()));
        self.incompatible_changes=false;
        if !log { return Ok((manifest, integrity)); }
        self.write_audit(
            "project_load",
            "project.json",
            None,
            &format!(
                "Loaded '{}' (verified={}, modified={}, missing={})",
                manifest.name, verified, modified, missing
            ),
        )?;

        Ok((manifest, integrity))
    }

    /// 3. `project_save(snapshot_label)` — atomic write of stage states + `project.json` + optional named snapshot.
    pub fn project_save(&mut self, snapshot_label: Option<&str>) -> Result<ProjectManifest> {
        if self.has_workspace(){
            return self.checkpoint_current(None,snapshot_label);
        }
        let root = self.active_root()?.to_path_buf();
        let _lock = self.reserve_current(&root)?;
        let mut staged = sandbox::FileBatch::default();
        let mut next = self.manifest.clone().ok_or(ProjectError::NoActiveProject)?;
        let manifest = &mut next;
        let mut assembly = self.active_assembly.clone();
        let ts = now_utc_iso();
        manifest.updated_at_utc = ts.clone();
        manifest.active_stage = manifest.studio_state.active_stage;
        manifest.zoom_level = manifest.studio_state.zoom.current_level;
        manifest.zoom_target_id = manifest.studio_state.zoom.target_id.clone();
        manifest.fullscreen = manifest.studio_state.zoom.fullscreen;

        // Atomically persist canonical stage JSON state files
        let brief_json = serde_json::to_vec_pretty(&serde_json::json!({
            "brief": manifest.studio_state.brief,
            "zones": manifest.studio_state.zones,
        }))
        .map_err(|e| ProjectError::Io(e.to_string()))?;

        let explore_json = serde_json::to_vec_pretty(&serde_json::json!({
            "zoom": manifest.studio_state.zoom,
            "candidates": manifest.studio_state.candidates,
            "active_proposal": manifest.studio_state.active_proposal,
        }))
        .map_err(|e| ProjectError::Io(e.to_string()))?;

        let tune_json = serde_json::to_vec_pretty(&serde_json::json!({
            "batch_volume": manifest.studio_state.batch_volume,
            "bom": manifest.studio_state.bom,
            "dfm": manifest.studio_state.dfm,
        }))
        .map_err(|e| ProjectError::Io(e.to_string()))?;

        let ship_json = serde_json::to_vec_pretty(&serde_json::json!({
            "all_gates_passed": solid_domain::passed_all_gates(&manifest.studio_state.gates) && !manifest.delivery_stale,
            "gates": manifest.studio_state.gates,
            "last_delivery": manifest.studio_state.last_delivery,
        }))
        .map_err(|e| ProjectError::Io(e.to_string()))?;

        let stage_files: [(&str, &str, &str, &str, Vec<u8>); 4] = [
            (
                "01_brief/brief_state.json",
                "brief",
                "设计意图与空间约束 (.json)",
                "原底座 460 mm 锁死 · 三色空间蒙层",
                brief_json,
            ),
            (
                "02_explore/zoom_l0_l3_variants.json",
                "explore",
                "多层级探索变体方案 (.json)",
                "L0–L3 语义缩放与双臂冒泡账本",
                explore_json,
            ),
            (
                "03_tune/bom_tco_ledger.json",
                "tune",
                "整机工艺与成本账本 (.json)",
                "3 分组 6 项精确核算 · 96 颗热熔螺母",
                tune_json,
            ),
            (
                "04_ship/signoff_8gates.json",
                "ship",
                "8-Gate 签核证书 (.json)",
                "8 项门禁校验与下游交付追踪",
                ship_json,
            ),
        ];

        for (rel, stage, title, sub, bytes) in stage_files {
            let abs = root.join(rel);
            staged.put(&abs, &bytes).map_err(ProjectError::Io)?;
            let sha = sha256_bytes(&bytes);
            upsert_manifest_entry(
                &mut manifest.manifest_entries,
                ManifestEntry {
                    path: rel.to_string(),
                    stage: stage.to_string(),
                    kind: "json".to_string(),
                    size_bytes: bytes.len() as u64,
                    sha256: sha,
                    status: "verified".to_string(),
                    display_title: title.to_string(),
                    display_sub: sub.to_string(),
                },
            );
        }

        // P0-02: Embed full-resolution part meshes inside `<project>.solidproj/01_brief/meshes/`
        // and persist `01_brief/assembly_graph.json` with verified `geometry_sha256` per part so
        // unrelated imports or removed external input paths can NEVER corrupt a saved project!
        if let Some(ref mut asm) = assembly {
            let meshes_dir = root.join("01_brief/meshes");
            fs::create_dir_all(&meshes_dir).map_err(|e| ProjectError::Io(e.to_string()))?;
            for p in &mut asm.parts {
                let safe_id = sanitize_project_stem(&p.part_id);
                let emb_rel = format!("01_brief/meshes/{}.meshbin", safe_id);
                let emb_abs = root.join(&emb_rel);
                let src_mb = PathBuf::from(&p.meshbin_path);
                if src_mb.is_file() && src_mb != emb_abs {
                    let data = fs::read(&src_mb).map_err(|e| ProjectError::Io(e.to_string()))?;
                    staged.put(&emb_abs, &data).map_err(ProjectError::Io)?;
                }
                if emb_abs.is_file() {
                    if p.metrics.geometry_sha256.is_none() {
                        if let Ok(gsha) = compute_sm3d_geometry_sha256(&emb_abs) {
                            p.metrics.geometry_sha256 = Some(gsha);
                        }
                    }
                    p.meshbin_path = emb_abs.display().to_string();
                    if let Ok((sz, fsha)) = hash_file_bytes(&emb_abs) {
                        upsert_manifest_entry(
                            &mut manifest.manifest_entries,
                            ManifestEntry {
                                path: emb_rel,
                                stage: "brief".to_string(),
                                kind: "meshbin".to_string(),
                                size_bytes: sz,
                                sha256: fsha,
                                status: "verified".to_string(),
                                display_title: format!("嵌入式全精度网格 {} (.meshbin)", p.part_id),
                                display_sub: format!(
                                    "{} 三角面 · {:.2} cm³",
                                    p.metrics.tri_count, p.metrics.volume_cm3
                                ),
                            },
                        );
                    }
                }
            }

            let asm_rel = "01_brief/assembly_graph.json";
            let asm_bytes = serde_json::to_vec_pretty(asm)
                .map_err(|e| ProjectError::Io(e.to_string()))?;
            let abs = root.join(asm_rel);
            staged.put(&abs, &asm_bytes).map_err(ProjectError::Io)?;
            let sha = sha256_bytes(&asm_bytes);
            manifest.assembly_graph_relpath = Some(asm_rel.to_string());
            manifest.schema_v2 = true;
            upsert_manifest_entry(
                &mut manifest.manifest_entries,
                ManifestEntry {
                    path: asm_rel.to_string(),
                    stage: "brief".to_string(),
                    kind: "json".to_string(),
                    size_bytes: asm_bytes.len() as u64,
                    sha256: sha,
                    status: "verified".to_string(),
                    display_title: "通用零硬编码装配体图谱 v3.0 (.json)".to_string(),
                    display_sub: format!(
                        "{} · {} 件 · {} 制造单元 · 进度 {}%",
                        asm.assembly_name,
                        asm.rollup.total_parts,
                        asm.rollup.unit_count,
                        asm.rollup.progress_pct
                    ),
                },
            );
        }

        // Recalculate SHA-256 on all tracked files and mark clean
        for entry in &mut manifest.manifest_entries {
            let p = resolve_sandboxed_path(&root, &entry.path).map_err(ProjectError::SandboxViolation)?.abs_path;
            if p.is_file() {
                if let Ok((sz, sha)) = hash_file_bytes(&p) {
                    entry.size_bytes = sz;
                    entry.sha256 = sha;
                    if entry.status != "stale" {
                        entry.status = "verified".to_string();
                    }
                }
            }
        }
        manifest.dirty = false;
        manifest.unsaved_summary.clear();

        // Optional named snapshot under snapshots/<label>_<ts>.json (prepare file name first)
        let mut snap_rel_opt: Option<(String, String)> = None;
        if let Some(label) = snapshot_label {
            let safe_lbl = sanitize_project_stem(label);
            let ts_compact = ts.replace([':', '-'], "");
            let fname = format!("{}_{}_{}_{}.json", safe_lbl, ts_compact, std::process::id(), ID_SEQ.fetch_add(1, Ordering::Relaxed));
            snap_rel_opt = Some((label.to_string(), fname));
        }

        // Losslessly merge Makepad `solid_studio` compatible UI metadata onto existing `ui_compat`
        // so unknown external JSON fields are never silently dropped on save.
        let fresh_compat = build_ui_compat_map(&root, manifest, snap_rel_opt.as_ref());
        for (k, v) in fresh_compat {
            manifest.ui_compat.insert(k, v);
        }

        // Atomic write of project.json
        let manifest_bytes =
            serde_json::to_vec_pretty(&manifest).map_err(|e| ProjectError::Io(e.to_string()))?;
        let manifest_sha = sha256_bytes(&manifest_bytes);
        let mut snap_note = String::new();
        if let Some((_, ref fname)) = snap_rel_opt {
            let snap_rel = format!("snapshots/{}", fname);
            let path = resolve_sandboxed_path(&root, &snap_rel).map_err(ProjectError::SandboxViolation)?.abs_path;
            if path.exists() { return Err(ProjectError::DestExists(snap_rel)); }
            staged.put(&path, &manifest_bytes).map_err(ProjectError::Io)?;
            snap_note = format!(" + snapshot {}", snap_rel);
        }
        staged.put(&root.join("project.json"), &manifest_bytes).map_err(ProjectError::Io)?;
        self.write_audit(
            "project_save", "project.json", Some(manifest_sha.clone()),
            &format!("Saved '{}' ({} tracked files){}", manifest.name, manifest.manifest_entries.len(), snap_note),
        )?;
        staged.commit();
        self.workspace_base = Some(manifest_sha);
        self.active_assembly = assembly;
        self.manifest = Some(next.clone());
        Ok(next)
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
            return Err(ProjectError::InvalidProject("Project changed on disk. Reopen before saving.".into()));
        }
        Ok(lock)
    }

    /// Clone active `.solidproj/` recursively (`project_save_as`),
    /// excluding `.trash/`, into an independent project with a fresh `project_id`.
    pub fn project_save_as(
        &mut self,
        dest_path: &Path,
        new_name: &str,
    ) -> Result<ProjectManifest> {
        let src_root = self.active_root()?.to_path_buf();
        let src_manifest = self
            .manifest
            .clone()
            .ok_or(ProjectError::NoActiveProject)?;

        let final_dest = if dest_path
            .extension()
            .and_then(|e| e.to_str())
            .map(|e| e.eq_ignore_ascii_case("solidproj"))
            .unwrap_or(false)
        {
            dest_path.to_path_buf()
        } else {
            dest_path.join(format!("{}.solidproj", sanitize_project_stem(new_name)))
        };

        if self.has_workspace(){
            return self.checkpoint_current(Some((final_dest,new_name)),None);
        }

        sandbox::separate_destination(&src_root, &final_dest).map_err(ProjectError::InvalidProject)?;
        let _lock = self.reserve_current(&src_root)?;
        if final_dest.symlink_metadata().is_ok() {
            return Err(ProjectError::DestExists(final_dest.display().to_string()));
        }
        if let Some(parent) = final_dest.parent() {
            fs::create_dir_all(parent).map_err(|e|ProjectError::Io(e.to_string()))?;
        }
        fs::create_dir(&final_dest).map_err(|e|ProjectError::Io(e.to_string()))?;
        let publish = || -> Result<(ProjectManager, ProjectManifest)> {
            workspace::copy_branch(&src_root, &final_dest, Path::new(""), false)
                .map_err(ProjectError::Io)?;
            for sub in ["01_brief","02_explore","03_tune","04_ship","snapshots","agent_log",".trash"] {
                fs::create_dir_all(final_dest.join(sub)).map_err(|e|ProjectError::Io(e.to_string()))?;
            }
            let mut forked = src_manifest;
            forked.project_id = fresh_project_id(&sanitize_project_stem(new_name));
            forked.name = new_name.trim().to_string();
            forked.created_at_utc = now_utc_iso();
            forked.delivery_stale = true;
            forked.studio_state.last_delivery = None;
            forked.studio_state.gates.clear();
            forked.manifest_entries.retain(|e| e.stage != "ship"
                && !Path::new(&e.path.to_ascii_lowercase()).starts_with("04_ship"));
            let mut branch = self.clone();
            branch.active_root = Some(fs::canonicalize(&final_dest).map_err(|e|ProjectError::Io(e.to_string()))?);
            branch.manifest = Some(forked);
            branch.workspace_base = None;
            let saved = branch.project_save(Some("branched_save_as"))?;
            branch.write_audit("project_save_as", "project.json", None,
                &format!("Cloned from {} (new_id={})", src_root.display(), saved.project_id))?;
            Ok((branch, saved))
        };
        match publish() {
            Ok((manager, saved)) => { *self = manager; Ok(saved) }
            Err(e) => { let _ = fs::remove_dir_all(&final_dest); Err(e) }
        }
    }

    /// 5. `project_close(save_before_close, force_discard)` — enforces dirty guard before closing.
    pub fn project_close(
        &mut self,
        save_before_close: bool,
        force_discard: bool,
    ) -> Result<ProjectCloseReport> {
        let root = self.active_root()?.to_path_buf();
        let is_dirty = self.manifest.as_ref().map(|m| m.dirty).unwrap_or(false);
        let name = self
            .manifest
            .as_ref()
            .map(|m| m.name.clone())
            .unwrap_or_default();

        if is_dirty && !save_before_close && !force_discard {
            let summary = self
                .manifest
                .as_ref()
                .map(|m| m.unsaved_summary.clone())
                .unwrap_or_default();
            return Err(ProjectError::DirtyGuardRequired {
                project_name: name,
                unsaved_summary: summary,
            });
        }

        if save_before_close {
            self.project_save(None)?;
        }

        self.write_audit(
            "project_close",
            "project.json",
            None,
            &format!(
                "Closed '{}' (saved_before_close={}, force_discard={})",
                name, save_before_close, force_discard
            ),
        )?;

        self.active_root = None;
        self.manifest = None;
        self.active_assembly = None;
        self.workspace_base=None;
        self.incompatible_changes=false;

        Ok(ProjectCloseReport {
            closed_project_path: root.display().to_string(),
            closed_project_name: name,
            saved_before_close: save_before_close,
            status: "closed".to_string(),
        })
    }

    /// 6. `project_status()` — active project metadata, dirty/stale flags, stage counts, snapshots, integrity.
    pub fn project_status(&self) -> ProjectStatusReport {
        let (Some(root), Some(m)) = (&self.active_root, &self.manifest) else {
            return ProjectStatusReport {
                open: false,
                project_path: None,
                project_id: None,
                name: None,
                schema_version: SCHEMA_VERSION.to_string(),
                active_stage: None,
                zoom_level: None,
                fullscreen: false,
                batch_volume: None,
                unit_tco_cny: None,
                dirty: false,
                delivery_stale: false,
                unsaved_summary: Vec::new(),
                counts: StageFileCounts {
                    brief: 0,
                    explore: 0,
                    tune: 0,
                    ship: 0,
                    total: 0,
                },
                recent_snapshots: Vec::new(),
                integrity: ProjectIntegritySummary {
                    verified: 0,
                    modified: 0,
                    missing: 0,
                    all_verified: true,
                },
            };
        };

        let counts = count_manifest_stages(&m.manifest_entries);
        let mut verified = 0;
        let mut modified = 0;
        let mut missing = 0;
        for e in &m.manifest_entries {
            match e.status.as_str() {
                "missing" => missing += 1,
                "modified" => modified += 1,
                _ => verified += 1,
            }
        }
        let mut snaps: Vec<String> = fs::read_dir(root.join("snapshots"))
            .ok()
            .map(|rd| {
                rd.flatten()
                    .filter(|de| de.path().is_file())
                    .map(|de| de.file_name().to_string_lossy().to_string())
                    .collect()
            })
            .unwrap_or_default();
        snaps.sort();
        snaps.reverse();
        snaps.truncate(10);

        let effective_batch = self
            .active_assembly
            .as_ref()
            .map(|a| a.batch_qty)
            .unwrap_or(m.studio_state.batch_volume);
        let effective_tco = self
            .active_assembly
            .as_ref()
            .map(|a| a.rollup.total_unit_cost_cny)
            .unwrap_or(m.studio_state.bom.unit_tco_cny);

        ProjectStatusReport {
            open: true,
            project_path: Some(root.display().to_string()),
            project_id: Some(m.project_id.clone()),
            name: Some(m.name.clone()),
            schema_version: m.schema_version.clone(),
            active_stage: Some(m.active_stage),
            zoom_level: Some(m.zoom_level),
            fullscreen: m.fullscreen,
            batch_volume: Some(effective_batch),
            unit_tco_cny: (!self.has_workspace()).then_some(effective_tco),
            dirty: m.dirty,
            delivery_stale: m.delivery_stale,
            unsaved_summary: m.unsaved_summary.clone(),
            counts,
            recent_snapshots: snaps,
            integrity: ProjectIntegritySummary {
                verified,
                modified,
                missing,
                all_verified: modified == 0 && missing == 0,
            },
        }
    }

    // =========================================================================
    // Sandboxed Agent File-Ops (`fs_list`, `fs_read`, `fs_write`, `fs_import_asset`,
    // `fs_move_or_copy`, `fs_delete` to `.trash/` + restore)
    // =========================================================================

    /// 7. `fs_list(stage, rel_dir)` — list sandboxed files filterable by stage or subfolder.
    pub fn fs_list(&self, stage_filter: &str, rel_dir: Option<&str>) -> Result<Vec<FsListEntry>> {
        let root = self.active_root()?;
        let manifest = self.manifest.as_ref().ok_or(ProjectError::NoActiveProject)?;
        let filter = normalize_stage_filter(stage_filter);

        // Validate rel_dir inside sandbox if provided
        let prefix = if let Some(rd) = rel_dir {
            let trimmed = rd.trim().trim_matches('/');
            if !trimmed.is_empty() && trimmed != "." {
                let _ = resolve_sandboxed_dir(root, trimmed)
                    .map_err(ProjectError::SandboxViolation)?;
                Some(format!("{}/", trimmed))
            } else {
                None
            }
        } else {
            None
        };

        if filter == "snapshots" || filter == "trash" {
            let dir_name = if filter == "snapshots" {
                "snapshots"
            } else {
                ".trash"
            };
            solid_domain::storage::check_tree(root).map_err(ProjectError::SandboxViolation)?;
            let abs_dir = root.join(dir_name);
            let mut out = Vec::new();
            if abs_dir.is_dir() {
                for de in fs::read_dir(&abs_dir)
                    .map_err(|e| ProjectError::Io(e.to_string()))?
                {
                    let de = de.map_err(|e| ProjectError::Io(e.to_string()))?;
                    let p = de.path();
                    if p.is_file() {
                        let fname = de.file_name().to_string_lossy().to_string();
                        let (sz, sha) = hash_file_bytes(&p)?;
                        out.push(FsListEntry {
                            path: format!("{}/{}", dir_name, fname),
                            stage: filter.clone(),
                            kind: infer_kind(&fname).to_string(),
                            size_bytes: sz,
                            sha256: sha,
                            status: if filter == "trash" {
                                "trashed".to_string()
                            } else {
                                "verified".to_string()
                            },
                            display_title: fname,
                            display_sub: if filter == "trash" {
                                "可恢复回收站文件".to_string()
                            } else {
                                "命名项目快照".to_string()
                            },
                        });
                    }
                }
            }
            out.sort_by(|a, b| a.path.cmp(&b.path));
            return Ok(out);
        }

        let mut out: Vec<FsListEntry> = manifest
            .manifest_entries
            .iter()
            .filter(|e| filter == "all" || e.stage == filter)
            .filter(|e| {
                prefix
                    .as_ref()
                    .map(|p| e.path.starts_with(p))
                    .unwrap_or(true)
            })
            .map(|e| FsListEntry {
                path: e.path.clone(),
                stage: e.stage.clone(),
                kind: e.kind.clone(),
                size_bytes: e.size_bytes,
                sha256: e.sha256.clone(),
                status: e.status.clone(),
                display_title: e.display_title.clone(),
                display_sub: e.display_sub.clone(),
            })
            .collect();
        out.sort_by(|a, b| a.path.cmp(&b.path));
        Ok(out)
    }

    /// 8. `fs_read(rel_path, max_bytes)` — read text safely or return structured metadata for binary CAD/Office files.
    pub fn fs_read(&self, rel_path: &str, max_bytes: Option<usize>) -> Result<FsReadResult> {
        let root = self.active_root()?;
        let sp = resolve_sandboxed_path(root, rel_path).map_err(ProjectError::SandboxViolation)?;
        if !sp.abs_path.is_file() {
            return Err(ProjectError::NotFound(format!(
                "File not found inside project: {}",
                sp.rel_posix
            )));
        }

        let limit = max_bytes.unwrap_or(DEFAULT_READ_MAX_BYTES);
        if !(64..=MAX_READ_BYTES).contains(&limit) {
            return Err(ProjectError::InvalidProject(format!("Expected max_bytes between 64 and {MAX_READ_BYTES}")));
        }
        let kind = infer_kind(&sp.rel_posix).to_string();
        let stage = infer_stage_from_rel(&sp.rel_posix).to_string();
        let is_binary_ext = matches!(
            kind.as_str(),
            "3mf" | "xlsx" | "xls" | "pptx" | "zip" | "stl" | "png" | "binary"
        );
        let mut file = fs::File::open(&sp.abs_path).map_err(|e| ProjectError::Io(e.to_string()))?;
        let preview = if is_binary_ext { 32 } else { limit.max(4096) };
        let mut bytes = Vec::new();
        let (size_bytes, sha256) = sandbox::stream_file(&mut file, |chunk| {
            let keep = (preview - bytes.len()).min(chunk.len());
            bytes.extend_from_slice(&chunk[..keep]);
            Ok(())
        }).map_err(|e| ProjectError::Io(e.to_string()))?;
        let is_binary = is_binary_ext || std::str::from_utf8(&bytes).is_err_and(|error| {
            error.error_len().is_some() || size_bytes == bytes.len() as u64
        });

        if is_binary {
            let magic = detect_magic(&bytes);
            let preview_len = bytes.len().min(32);
            let header_preview = hex_encode(&bytes[..preview_len]);
            Ok(FsReadResult {
                path: sp.rel_posix,
                stage,
                kind,
                is_binary: true,
                size_bytes,
                sha256,
                truncated: false,
                content: None,
                format_magic: Some(magic),
                header_preview: Some(header_preview),
            })
        } else {
            let truncated = size_bytes > limit as u64;
            let slice = &bytes[..bytes.len().min(limit)];
            // Keep a valid UTF-8 prefix when a multibyte scalar straddles the byte limit.
            let text = match std::str::from_utf8(slice) {
                Ok(s) => s.to_owned(),
                Err(e) => String::from_utf8_lossy(&slice[..e.valid_up_to()]).into_owned(),
            };
            Ok(FsReadResult {
                path: sp.rel_posix,
                stage,
                kind,
                is_binary: false,
                size_bytes,
                sha256,
                truncated,
                content: Some(text),
                format_magic: Some("UTF-8 Text".to_string()),
                header_preview: None,
            })
        }
    }

    /// Atomically write inside project sandbox (`fs_write`), updating manifest,
    /// `dirty` / `delivery_stale` flags, and audit log.
    pub fn fs_write(
        &mut self,
        rel_path: &str,
        content: &str,
        stage_opt: Option<&str>,
    ) -> Result<ManifestEntry> {
        let root = self.active_root()?.to_path_buf();
        let _lock = self.reserve_current(&root)?;
        let target_rel = prefix_stage_if_needed(rel_path, stage_opt);
        let sp = resolve_sandboxed_path(&root, &target_rel).map_err(ProjectError::SandboxViolation)?;
        reject_reserved_internal_path(&sp.rel_posix)?;

        let bytes = content.as_bytes();
        let sha = sha256_bytes(bytes);
        let stage = infer_stage_from_rel(&sp.rel_posix).to_string();
        if stage_opt.is_some_and(|s| normalize_stage_name(s) != stage) {
            return Err(ProjectError::InvalidProject("Stage and destination disagree".into()));
        }
        let kind = infer_kind(&sp.rel_posix).to_string();
        let entry = ManifestEntry {
            path: sp.rel_posix.clone(),
            stage: stage.clone(),
            kind,
            size_bytes: bytes.len() as u64,
            sha256: sha.clone(),
            status: "modified".to_string(),
            display_title: default_display_title(&sp.rel_posix),
            display_sub: format!("{} · Agent 写入 ({} B)", stage, bytes.len()),
        };

        sandbox::write_with_receipt(&sp.abs_path, bytes, || {
            self.write_audit(
                "fs_write",
                &sp.rel_posix,
                Some(sha),
                &format!("stage={} bytes={}", stage, bytes.len()),
            )
                .map_err(|e| e.to_string())
        })
        .map_err(ProjectError::Io)?;

        if let Some(ref mut m) = self.manifest {
            upsert_manifest_entry(&mut m.manifest_entries, entry.clone());
            m.dirty = true;
            m.delivery_stale = true;
            mark_ship_zip_stale(&mut m.manifest_entries);
            m.unsaved_summary
                .push(format!("写入文件 {}", sp.rel_posix));
            m.updated_at_utc = now_utc_iso();
        }

        Ok(entry)
    }

    /// 10. `fs_import_asset(source_abs_path, stage, copy_mode)` — import external file into stage folder.
    pub fn fs_import_asset(
        &mut self,
        source_abs_path: &Path,
        stage: &str,
        copy_mode: &str,
        custom_rel_subpath: Option<&str>,
        display_title: Option<&str>,
        display_sub: Option<&str>,
    ) -> Result<ManifestEntry> {
        let root = self.active_root()?.to_path_buf();
        let _lock = self.reserve_current(&root)?;
        if !source_abs_path.is_file() {
            return Err(ProjectError::NotFound(format!(
                "External asset not found: {}",
                source_abs_path.display()
            )));
        }

        let norm_stage = normalize_stage_name(stage);
        let stage_dir = stage_to_dir(&norm_stage);
        let rel_path = if let Some(sub) = custom_rel_subpath {
            let trimmed = sub.trim();
            if trimmed.starts_with(['/', '\\']) {
                return Err(ProjectError::SandboxViolation("Expected relative subpath".into()));
            }
            if trimmed.starts_with(&format!("{stage_dir}/")) {
                trimmed.to_string()
            } else {
                format!("{}/{}", stage_dir, trimmed)
            }
        } else {
            let fname = source_abs_path
                .file_name()
                .ok_or_else(|| ProjectError::InvalidProject("Invalid source file name".into()))?
                .to_string_lossy()
                .to_string();
            format!("{}/{}", stage_dir, fname)
        };

        let sp = resolve_sandboxed_path(&root, &rel_path).map_err(ProjectError::SandboxViolation)?;
        reject_reserved_internal_path(&sp.rel_posix)?;

        let receipt = |sha: String| {
            self.write_audit("fs_import_asset", &sp.rel_posix, Some(sha),
                &format!("from={} stage={} mode={}", source_abs_path.display(), norm_stage, copy_mode))
                .map_err(|e| e.to_string())
        };
        let (size_bytes, sha) = if copy_mode.eq_ignore_ascii_case("link") {
            let (orig_sz, orig_sha) = hash_file_bytes(source_abs_path)?;
            let bytes = serde_json::to_vec_pretty(&serde_json::json!({
                "asset_link": true,
                "source_abs_path": source_abs_path.display().to_string(),
                "source_size_bytes": orig_sz,
                "source_sha256": orig_sha,
            })).map_err(|e| ProjectError::Io(e.to_string()))?;
            let sha = sha256_bytes(&bytes);
            sandbox::write_with_receipt(&sp.abs_path, &bytes, || receipt(sha.clone())).map_err(ProjectError::Io)?;
            (bytes.len() as u64, sha)
        } else if copy_mode.eq_ignore_ascii_case("copy") {
            sandbox::copy_with_receipt(source_abs_path, &sp.abs_path, |(_, sha)| receipt(sha.clone()))
                .map_err(ProjectError::Io)?
        } else {
            return Err(ProjectError::InvalidProject("Expected copy or link".into()));
        };

        let kind = infer_kind(&sp.rel_posix).to_string();
        let entry = ManifestEntry {
            path: sp.rel_posix.clone(),
            stage: norm_stage.clone(),
            kind,
            size_bytes,
            sha256: sha.clone(),
            status: "verified".to_string(),
            display_title: display_title
                .map(|s| s.to_string())
                .unwrap_or_else(|| default_display_title(&sp.rel_posix)),
            display_sub: display_sub
                .map(|s| s.to_string())
                .unwrap_or_else(|| format!("已导入 {} ({} B)", norm_stage, size_bytes)),
        };

        if let Some(ref mut m) = self.manifest {
            upsert_manifest_entry(&mut m.manifest_entries, entry.clone());
            m.dirty = true;
            m.delivery_stale = true;
            mark_ship_zip_stale(&mut m.manifest_entries);
            m.unsaved_summary
                .push(format!("导入资产 {}", sp.rel_posix));
            m.updated_at_utc = now_utc_iso();
        }

        Ok(entry)
    }

    /// 11. `fs_move_or_copy(src_rel_path, dst_rel_path, mode)` — move or copy strictly inside sandbox.
    pub fn fs_move_or_copy(
        &mut self,
        src_rel_path: &str,
        dst_rel_path: &str,
        mode: &str,
    ) -> Result<ManifestEntry> {
        let root = self.active_root()?.to_path_buf();
        let _lock = self.reserve_current(&root)?;
        let src =
            resolve_sandboxed_path(&root, src_rel_path).map_err(ProjectError::SandboxViolation)?;
        let dst =
            resolve_sandboxed_path(&root, dst_rel_path).map_err(ProjectError::SandboxViolation)?;
        reject_reserved_internal_path(&src.rel_posix)?;
        reject_reserved_internal_path(&dst.rel_posix)?;

        if !src.abs_path.is_file() {
            return Err(ProjectError::NotFound(format!(
                "Source file not found in project: {}",
                src.rel_posix
            )));
        }

        if src.rel_posix.eq_ignore_ascii_case(&dst.rel_posix)
            || dst.abs_path.try_exists().map_err(|e| ProjectError::Io(e.to_string()))? {
            return Err(ProjectError::DestExists(dst.rel_posix));
        }
        let is_move = mode.eq_ignore_ascii_case("move");
        let receipt = |sha: &String| {
            self.write_audit(
                if is_move { "fs_move" } else { "fs_copy" },
                &dst.rel_posix,
                Some(sha.clone()),
                &format!("src={} dst={}", src.rel_posix, dst.rel_posix),
            ).map_err(|e| e.to_string())
        };
        let (size_bytes, sha) = if is_move {
            let stats = hash_file_bytes(&src.abs_path)?;
            sandbox::rename_with_receipt(&src.abs_path, &dst.abs_path, || receipt(&stats.1))
                .map_err(ProjectError::Io)?;
            stats
        } else if mode.eq_ignore_ascii_case("copy") {
            sandbox::copy_with_receipt(&src.abs_path, &dst.abs_path, |(_, sha)| receipt(sha))
                .map_err(ProjectError::Io)?
        } else {
            return Err(ProjectError::InvalidProject("Expected move or copy".into()));
        };
        let dst_stage = infer_stage_from_rel(&dst.rel_posix).to_string();
        let entry = ManifestEntry {
            path: dst.rel_posix.clone(),
            stage: dst_stage.clone(),
            kind: infer_kind(&dst.rel_posix).to_string(),
            size_bytes,
            sha256: sha,
            status: "modified".to_string(),
            display_title: default_display_title(&dst.rel_posix),
            display_sub: format!(
                "{} from {}",
                if is_move { "Moved" } else { "Copied" },
                src.rel_posix
            ),
        };

        if let Some(ref mut m) = self.manifest {
            if is_move {
                m.manifest_entries.retain(|e| e.path != src.rel_posix);
            }
            upsert_manifest_entry(&mut m.manifest_entries, entry.clone());
            m.dirty = true;
            m.delivery_stale = true;
            mark_ship_zip_stale(&mut m.manifest_entries);
            m.unsaved_summary.push(format!(
                "{} {} -> {}",
                if is_move { "移动" } else { "复制" },
                src.rel_posix,
                dst.rel_posix
            ));
            m.updated_at_utc = now_utc_iso();
        }

        Ok(entry)
    }

    /// Soft-delete to `.trash/` (`fs_delete`, never hard delete) or restore
    /// from `.trash/` back into the project sandbox and `project.json`.
    pub fn fs_delete(
        &mut self,
        rel_path: &str,
        restore_from_trash: bool,
    ) -> Result<FsDeleteResult> {
        let root = self.active_root()?.to_path_buf();
        let _lock = self.reserve_current(&root)?;
        let trash_dir = resolve_sandboxed_path(&root, ".trash").map_err(ProjectError::SandboxViolation)?.abs_path;
        fs::create_dir_all(&trash_dir).map_err(|e| ProjectError::Io(e.to_string()))?;

        if !restore_from_trash {
            let sp =
                resolve_sandboxed_path(&root, rel_path).map_err(ProjectError::SandboxViolation)?;
            reject_reserved_internal_path(&sp.rel_posix)?;
            if !sp.abs_path.is_file() {
                return Err(ProjectError::NotFound(format!(
                    "File not found for soft-delete: {}",
                    sp.rel_posix
                )));
            }

            let (_, sha) = hash_file_bytes(&sp.abs_path)?;
            let time = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH)
                .map_err(|e| ProjectError::Io(e.to_string()))?.as_nanos();
            let seq = ID_SEQ.fetch_add(1, Ordering::Relaxed);
            let encoded = sp.rel_posix.replace('%', "%25").replace('/', "%2F");
            let trash_id = format!("v2_{time:024}_{}_{seq:020}__{encoded}", std::process::id());
            let trash_abs = trash_dir.join(&trash_id);
            sandbox::rename_with_receipt(&sp.abs_path, &trash_abs, || {
                self.write_audit("fs_delete_to_trash", &sp.rel_posix, Some(sha),
                    &format!("trash_id={trash_id}")).map_err(|e| e.to_string())
            }).map_err(ProjectError::Io)?;

            if let Some(ref mut m) = self.manifest {
                m.manifest_entries.retain(|e| e.path != sp.rel_posix);
                m.dirty = true;
                m.delivery_stale = true;
                mark_ship_zip_stale(&mut m.manifest_entries);
                m.unsaved_summary
                    .push(format!("移入回收站 {}", sp.rel_posix));
                m.updated_at_utc = now_utc_iso();
            }

            Ok(FsDeleteResult {
                op: "soft_deleted_to_trash".to_string(),
                path: sp.rel_posix,
                trash_id: trash_id.clone(),
                trash_rel_path: format!(".trash/{}", trash_id),
                recoverable: true,
                dirty: true,
            })
        } else {
            // Restore either by exact trash_id, ".trash/<trash_id>", or original relative path
            let needle = rel_path.trim().trim_start_matches(".trash/");
            let mut candidates = Vec::new();
            for entry in fs::read_dir(&trash_dir).map_err(|e| ProjectError::Io(e.to_string()))? {
                let de = entry.map_err(|e| ProjectError::Io(e.to_string()))?;
                if !de.file_type().map_err(|e| ProjectError::Io(e.to_string()))?.is_file() { continue; }
                let name = de.file_name().into_string()
                    .map_err(|_| ProjectError::InvalidProject("Non-UTF-8 trash ID".into()))?;
                let Some((tag, encoded)) = name.split_once("__") else { continue; };
                let original = if tag.starts_with("v2_") {
                    encoded.replace("%2F", "/").replace("%25", "%")
                } else {
                    encoded.replace("__SLASH__", "/")
                };
                if name == needle || original == needle {
                    candidates.push((name == needle, name, original));
                }
            }
            let (_, chosen_trash_id, original_rel) = candidates.into_iter().max().ok_or_else(|| {
                ProjectError::NotFound(format!("No matching item in .trash/ for '{rel_path}'"))
            })?;

            let dst = resolve_sandboxed_path(&root, &original_rel)
                .map_err(ProjectError::SandboxViolation)?;
            reject_reserved_internal_path(&dst.rel_posix)?;
            let trash_abs = resolve_sandboxed_path(&root, &format!(".trash/{chosen_trash_id}"))
                .map_err(ProjectError::SandboxViolation)?.abs_path;
            if dst.abs_path.try_exists().map_err(|e| ProjectError::Io(e.to_string()))? {
                return Err(ProjectError::DestExists(dst.rel_posix));
            }
            let (sz, sha) = hash_file_bytes(&trash_abs)?;
            sandbox::rename_with_receipt(&trash_abs, &dst.abs_path, || {
                self.write_audit("fs_restore_from_trash", &dst.rel_posix, Some(sha.clone()),
                    &format!("restored_from={chosen_trash_id}")).map_err(|e| e.to_string())
            }).map_err(ProjectError::Io)?;
            let stage = infer_stage_from_rel(&dst.rel_posix).to_string();
            let entry = ManifestEntry {
                path: dst.rel_posix.clone(),
                stage,
                kind: infer_kind(&dst.rel_posix).to_string(),
                size_bytes: sz,
                sha256: sha.clone(),
                status: "verified".to_string(),
                display_title: default_display_title(&dst.rel_posix),
                display_sub: format!("已从回收站恢复 ({} B)", sz),
            };

            if let Some(ref mut m) = self.manifest {
                upsert_manifest_entry(&mut m.manifest_entries, entry);
                m.dirty = true;
                m.delivery_stale = true;
                mark_ship_zip_stale(&mut m.manifest_entries);
                m.unsaved_summary
                    .push(format!("从回收站恢复 {}", dst.rel_posix));
                m.updated_at_utc = now_utc_iso();
            }

            Ok(FsDeleteResult {
                op: "restored_from_trash".to_string(),
                path: dst.rel_posix,
                trash_id: chosen_trash_id.clone(),
                trash_rel_path: format!(".trash/{}", chosen_trash_id),
                recoverable: false,
                dirty: true,
            })
        }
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
            let line =
                serde_json::to_string(&ev).map_err(|e| ProjectError::Io(e.to_string()))?;
            // Studio attaches to a project for inspection before the user
            // decides to migrate or save. Keep that navigation history local.
            // Changes, file operations and standalone MCP sessions retain
            // the normal per-project audit trail.
            if matches!(op,"project_load"|"project_close") && std::env::var("SOLID_STUDIO_CLIENT").as_deref()==Ok("1"){
                let session=solid_domain::resolve_solidworks_home().join("out/studio_sessions");
                append_audit_line(&session,&line).map_err(ProjectError::Io)?;
            }else{
                append_audit_line(root, &line).map_err(ProjectError::Io)?;
            }
        }
        Ok(())
    }
}

/// Scan `<projects_root>` (default `~/solidworks/projects/`) and return Project Hub cards for all `.solidproj/` bundles.
pub fn list_projects_in_workspace(projects_root: &Path) -> Vec<ProjectHubCard> {
    let mut cards = Vec::new();
    let Ok(rd) = fs::read_dir(projects_root) else {
        return cards;
    };
    for de in rd.flatten() {
        let p = de.path();
        if !de.file_type().is_ok_and(|t| t.is_dir()) {
            continue;
        }
        let fname = de.file_name().to_string_lossy().to_string();
        if !fname.ends_with(".solidproj") {
            continue;
        }
        let pj = p.join("project.json");
        if !pj.symlink_metadata().is_ok_and(|m|m.is_file()) { continue; }
        let Ok(raw) = fs::read_to_string(&pj) else {
            continue;
        };
        let Ok(m) = serde_json::from_str::<ProjectManifest>(&raw) else {
            continue;
        };
        let counts = count_manifest_stages(&m.manifest_entries);
        cards.push(ProjectHubCard {
            project_path: p.display().to_string(),
            folder_name: fname,
            project_id: m.project_id,
            name: m.name,
            template: m.template,
            updated_at_utc: m.updated_at_utc,
            active_stage: m.active_stage,
            zoom_level: m.zoom_level,
            batch_volume: m.studio_state.batch_volume,
            unit_tco_cny: m.studio_state.bom.unit_tco_cny,
            all_gates_passed: solid_domain::passed_all_gates(&m.studio_state.gates) && !m.delivery_stale,
            counts,
            dirty: m.dirty,
            delivery_stale: m.delivery_stale,
        });
    }
    cards.sort_by(|a, b| a.folder_name.cmp(&b.folder_name));
    cards
}

pub fn default_projects_root() -> PathBuf {
    solid_domain::resolve_solidworks_home().join("projects")
}

pub fn count_manifest_stages(entries: &[ManifestEntry]) -> StageFileCounts {
    let mut brief = 0;
    let mut explore = 0;
    let mut tune = 0;
    let mut ship = 0;
    for e in entries {
        match e.stage.as_str() {
            "brief" => brief += 1,
            "explore" => explore += 1,
            "tune" => tune += 1,
            "ship" => ship += 1,
            _ => {}
        }
    }
    StageFileCounts {
        brief,
        explore,
        tune,
        ship,
        total: brief + explore + tune + ship,
    }
}

fn upsert_manifest_entry(entries: &mut Vec<ManifestEntry>, item: ManifestEntry) {
    if let Some(pos) = entries.iter().position(|e| e.path == item.path) {
        entries[pos] = item;
    } else {
        entries.push(item);
    }
}

/// P1-10: Lossless schema migration parser for `.solidproj/project.json` supporting schema `1.2`,
/// `2.4` (`project_lifecycle_op`), `3.0`, and external Studio-written records without dropping unknown keys.
/// Empty, product-neutral compatibility view for clients that predate
/// workspace revisions. No robot brief, forces or gates have been assessed.
pub fn blank_studio_state(project_name:&str)->StudioState {
    StudioState {
            active_stage: Stage::Brief,
            viewport_mode: solid_domain::ViewportMode::Model,
            batch_volume: 200,
            selected_plan_id: String::new(),
            brief: solid_domain::DesignBrief::blank(project_name),
            zones: Vec::new(),
            zoom: solid_domain::ZoomScopeState {
                current_level: ZoomLevel::L0System,
                target_id: project_name.to_string(),
                target_label: project_name.to_string(),
                fullscreen: false,
                ghost_opacity: 0.15,
                breadcrumbs: Vec::new(),
                frozen_interfaces: Vec::new(),
                local_variants: Vec::new(),
                selected_variant_id: String::new(),
                bubble_up_chain: solid_domain::BubbleUpLedger {
                    l3_part_name: String::new(),
                    l3_part_cost_cny: 0.0,
                    l2_subassembly_name: String::new(),
                    l2_per_side_cost_cny: 0.0,
                    l2_dual_arm_cost_cny: 0.0,
                    l1_module_name: String::new(),
                    l1_module_cost_cny: 0.0,
                    l0_whole_robot_tco_cny: 0.0,
                    delta_vs_baseline_plan_b_cny: 0.0,
                    symmetric_dual_arm: false,
                    reconciled: true,
                },
            },
            baseline_physics: solid_domain::PhysicsResult {
                plan_id: "blank".into(),
                payload_g: 0.0,
                arm_reach_mm: 0.0,
                tip_deflection_mm: 0.0,
                deflection_delta_pct_vs_baseline: 0.0,
                deflection_pass: true,
                max_von_mises_mpa: 0.0,
                material_yield_mpa: 0.0,
                safety_factor: 0.0,
                j2_required_torque_nm: 0.0,
                sts3250_torque_nm: 0.0,
                torque_margin_ratio: 0.0,
                gimbal_clearance_deg: 0.0,
                gimbal_clearance_mm: 0.0,
                gimbal_clear: true,
                segment_deflections_mm: Vec::new(),
                fracture_risk: "low".into(),
            },
            candidates: Vec::new(),
            active_proposal: solid_domain::ProposalSnapshot {
                proposal_id: String::new(),
                version: 0,
                title: String::new(),
                status: solid_domain::ProposalStatus::Pending,
                ghost_enabled: false,
                temp_tab_active: false,
                camera_follow_anchor: String::new(),
                deltas: Vec::new(),
            },
            dfm: solid_domain::DfmInspectionReport {
                plan_id: String::new(),
                batch_volume: 200,
                action_required: Vec::new(),
                passed: Vec::new(),
                all_resolved: true,
            },
            bom: solid_domain::BomLedger {
                batch_volume: 200,
                groups: Vec::new(),
                unit_tco_cny: 0.0,
                baseline_steel_unit_tco_cny: 0.0,
                unit_savings_pct: 0.0,
                mold_count: 0,
                upfront_mold_cny: 0.0,
                baseline_steel_mold_count: 0,
                baseline_steel_upfront_cny: 0.0,
                upfront_savings_cny: 0.0,
                upfront_savings_pct: 0.0,
                m3x8_inserts: 0,
                m2x6_inserts: 0,
                total_inserts: 0,
                inflection_volume: 2400,
                ramp_curve: Vec::new(),
            },
            gates: Vec::new(),
            last_delivery: None,
        }
}

fn parse_and_migrate_manifest(raw: &str, project_path: &Path) -> Result<ProjectManifest> {
    if let Ok(m) = serde_json::from_str::<ProjectManifest>(raw) {
        return workspace::with_revision(m);
    }
    let mut val: serde_json::Value = serde_json::from_str(raw)
        .map_err(|e| ProjectError::InvalidProject(format!("Corrupt project.json: {}", e)))?;
    let obj = val.as_object_mut().ok_or_else(|| {
        ProjectError::InvalidProject("project.json root must be a JSON object".into())
    })?;

    let folder_stem = project_path
        .file_stem()
        .map(|s| s.to_string_lossy().to_string())
        .unwrap_or_else(|| "MigratedProject".to_string());
    let ts = now_utc_iso();

    if !obj.contains_key("schema_version") {
        obj.insert("schema_version".into(), serde_json::json!(SCHEMA_VERSION));
    }
    if !obj.contains_key("project_id") {
        obj.insert(
            "project_id".into(),
            serde_json::json!(fresh_project_id(&sanitize_project_stem(&folder_stem))),
        );
    }
    if !obj.contains_key("name") {
        let inferred = obj
            .get("project_name")
            .or_else(|| obj.get("title"))
            .and_then(|v| v.as_str())
            .map(|s| s.to_string())
            .unwrap_or_else(|| folder_stem.clone());
        obj.insert("name".into(), serde_json::json!(inferred));
    }
    if !obj.contains_key("template") {
        obj.insert("template".into(), serde_json::json!("blank"));
    }
    if !obj.contains_key("created_at_utc") {
        obj.insert("created_at_utc".into(), serde_json::json!(ts));
    }
    if !obj.contains_key("updated_at_utc") {
        obj.insert("updated_at_utc".into(), serde_json::json!(ts));
    }
    if !obj.contains_key("active_stage") {
        obj.insert("active_stage".into(), serde_json::json!("brief"));
    }
    if !obj.contains_key("zoom_level") {
        obj.insert("zoom_level".into(), serde_json::json!("l0_system"));
    }
    if !obj.contains_key("zoom_target_id") {
        obj.insert("zoom_target_id".into(), serde_json::json!(folder_stem));
    }
    if !obj.contains_key("fullscreen") {
        obj.insert("fullscreen".into(), serde_json::json!(false));
    }
    if !obj.contains_key("dirty") {
        obj.insert("dirty".into(), serde_json::json!(false));
    }
    if !obj.contains_key("delivery_stale") {
        obj.insert("delivery_stale".into(), serde_json::json!(true));
    }
    if !obj.contains_key("unsaved_summary") {
        obj.insert("unsaved_summary".into(), serde_json::json!([]));
    }
    if !obj.contains_key("manifest_entries") {
        obj.insert("manifest_entries".into(), serde_json::json!([]));
    }
    if !obj.contains_key("studio_state") {
        let default_state = blank_studio_state(&folder_stem);
        obj.insert(
            "studio_state".into(),
            serde_json::to_value(default_state).map_err(|e| ProjectError::Io(e.to_string()))?,
        );
    }

    serde_json::from_value::<ProjectManifest>(val)
        .map_err(|e| ProjectError::InvalidProject(format!("Corrupt project.json after migration: {}", e)))
        .and_then(workspace::with_revision)
}

/// P0-02: Compute order-invariant geometry SHA-256 directly from an `SM3D` `.meshbin` file.
fn compute_sm3d_geometry_sha256(path: &Path) -> std::result::Result<String, String> {
    let data = fs::read(path).map_err(|e| e.to_string())?;
    if data.len() < 12 || &data[0..4] != b"SM3D" {
        return Err("Not an SM3D meshbin file".to_string());
    }
    let ver = u32::from_le_bytes([data[4], data[5], data[6], data[7]]);
    let n_tris = u32::from_le_bytes([data[8], data[9], data[10], data[11]]) as usize;
    if data.len() < 12 + n_tris * 72 {
        return Err("Truncated SM3D meshbin".to_string());
    }
    let scale = if ver == 1 { 1000.0_f64 } else { 1.0_f64 };
    let mut tris = Vec::with_capacity(n_tris);
    let mut off = 12usize;
    for _ in 0..n_tris {
        let mut tri = [[0.0_f64; 3]; 3];
        for v in &mut tri {
            let x = f32::from_le_bytes([data[off], data[off + 1], data[off + 2], data[off + 3]]) as f64;
            let y = f32::from_le_bytes([data[off + 4], data[off + 5], data[off + 6], data[off + 7]]) as f64;
            let z = f32::from_le_bytes([data[off + 8], data[off + 9], data[off + 10], data[off + 11]]) as f64;
            *v = [x * scale, y * scale, z * scale];
            off += 24;
        }
        tris.push(tri);
    }
    Ok(solid_ingest::assembly::compute_tris_geometry_sha256(&tris))
}

fn mark_ship_zip_stale(entries: &mut [ManifestEntry]) {
    for e in entries {
        if e.stage == "ship" && e.path.ends_with(".zip") {
            e.status = "stale".to_string();
        }
    }
}

fn reject_reserved_internal_path(rel_posix: &str) -> Result<()> {
    let folded = rel_posix.to_ascii_lowercase();
    let mut parts = folded.split('/');
    let key = parts.next().unwrap_or_default();
    let stage_item = parts.next().unwrap_or_default();
    let managed = match key {
        "01_brief" => matches!(stage_item, "brief_state.json" | "assembly_graph.json" | "meshes"
            | "assembly_cache" | "linked" | "references" | "history")
            || (stage_item.len() == 64 && stage_item.bytes().all(|b| b.is_ascii_hexdigit())),
        "02_explore" => stage_item == "zoom_l0_l3_variants.json",
        "03_tune" => stage_item == "bom_tco_ledger.json",
        "04_ship" => stage_item == "signoff_8gates.json"
            || stage_item.starts_with("verified-") || stage_item.starts_with("draft-"),
        _ => false,
    };
    if managed || matches!(key, "project.json" | "agent_log" | ".trash" | "snapshots"
        | ".studio-saving" | "chat_history.json" | "studio_ui.json")
        || folded.split('/').any(|part| part.starts_with(".solid.") || part.starts_with(".stage-"))
    {
        return Err(ProjectError::SandboxViolation(format!(
            "direct mutation of internal control path '{}' is forbidden",
            rel_posix
        )));
    }
    Ok(())
}

fn normalize_stage_filter(s: &str) -> String {
    match s.trim().to_ascii_lowercase().as_str() {
        "" | "all" => "all".to_string(),
        "01_brief" | "brief" => "brief".to_string(),
        "02_explore" | "explore" => "explore".to_string(),
        "03_tune" | "tune" => "tune".to_string(),
        "04_ship" | "ship" => "ship".to_string(),
        "snapshots" => "snapshots".to_string(),
        "trash" | ".trash" => "trash".to_string(),
        _ => "all".to_string(),
    }
}

fn normalize_stage_name(s: &str) -> String {
    match s.trim().to_ascii_lowercase().as_str() {
        "01_brief" | "brief" => "brief".to_string(),
        "02_explore" | "explore" => "explore".to_string(),
        "03_tune" | "tune" => "tune".to_string(),
        "04_ship" | "ship" => "ship".to_string(),
        _ => "tune".to_string(),
    }
}

fn stage_to_dir(stage: &str) -> &'static str {
    match stage {
        "brief" => "01_brief",
        "explore" => "02_explore",
        "tune" => "03_tune",
        "ship" => "04_ship",
        _ => "03_tune",
    }
}

fn prefix_stage_if_needed(rel_path: &str, stage_opt: Option<&str>) -> String {
    let trimmed = rel_path.trim();
    if trimmed.starts_with('/')
        || trimmed.starts_with('\\')
        || trimmed.contains("..")
        || trimmed.contains('\0')
    {
        // Let sandbox validator reject unsafe input unmodified
        return trimmed.to_string();
    }
    for sd in STAGE_DIRS {
        if trimmed.starts_with(&format!("{}/", sd)) {
            return trimmed.to_string();
        }
    }
    if let Some(st) = stage_opt {
        let dir = stage_to_dir(&normalize_stage_name(st));
        format!("{}/{}", dir, trimmed)
    } else {
        trimmed.to_string()
    }
}

fn infer_stage_from_rel(rel: &str) -> &'static str {
    let rel = rel.to_ascii_lowercase();
    if rel.starts_with("01_brief/") {
        "brief"
    } else if rel.starts_with("02_explore/") {
        "explore"
    } else if rel.starts_with("03_tune/") {
        "tune"
    } else if rel.starts_with("04_ship/") {
        "ship"
    } else if rel.starts_with("snapshots/") {
        "snapshots"
    } else {
        "tune"
    }
}

fn infer_kind(path: &str) -> &'static str {
    let lower = path.to_ascii_lowercase();
    if lower.ends_with(".stp") || lower.ends_with(".step") {
        "step"
    } else if lower.ends_with(".urdf") {
        "urdf"
    } else if lower.ends_with(".pptx") {
        "pptx"
    } else if lower.ends_with(".xlsx") {
        "xlsx"
    } else if lower.ends_with(".xls") {
        "xls"
    } else if lower.ends_with(".3mf") {
        "3mf"
    } else if lower.ends_with(".zip") {
        "zip"
    } else if lower.ends_with(".stl") {
        "stl"
    } else if lower.ends_with(".png") {
        "png"
    } else if lower.ends_with(".json") {
        "json"
    } else if lower.ends_with(".md") {
        "markdown"
    } else if lower.contains("openfoam_cases/") {
        "openfoam"
    } else {
        "text"
    }
}

fn default_display_title(rel: &str) -> String {
    Path::new(rel)
        .file_name()
        .map(|s| s.to_string_lossy().to_string())
        .unwrap_or_else(|| rel.to_string())
}

fn detect_magic(bytes: &[u8]) -> String {
    if bytes.starts_with(&[0x50, 0x4B, 0x03, 0x04]) {
        "ZIP / OPC Archive (PK\\x03\\x04)".into()
    } else if bytes.starts_with(&[0xD0, 0xCF, 0x11, 0xE0, 0xA1, 0xB1, 0x1A, 0xE1]) {
        "OLE2 Compound Binary (.xls)".into()
    } else if bytes.starts_with(&[0x89, 0x50, 0x4E, 0x47]) {
        "PNG Image".into()
    } else if bytes.starts_with(b"ISO-10303-21") {
        "ISO-10303-21 STEP".into()
    } else {
        "Binary CAD/Mesh Asset".into()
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
    format!("proj_{}_{}_{}_{}", stem.to_ascii_lowercase(), secs, std::process::id(), seq)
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

fn build_ui_compat_map(
    root: &Path,
    manifest: &ProjectManifest,
    new_snap: Option<&(String, String)>,
) -> serde_json::Map<String, serde_json::Value> {
    let dir_name = root
        .file_name()
        .map(|s| s.to_string_lossy().to_string())
        .unwrap_or_else(|| format!("{}.solidproj", sanitize_project_stem(&manifest.name)));
    let counts = count_manifest_stages(&manifest.manifest_entries);
    let batch = manifest.studio_state.batch_volume;
    let tco = manifest.studio_state.bom.unit_tco_cny.round() as u64;
    let all_gates = solid_domain::passed_all_gates(&manifest.studio_state.gates) && !manifest.delivery_stale;
    let is_steel = batch >= 2400;
    let is_l2_proto = manifest.template == "so102_shoulder_proto"
        || manifest.zoom_level == ZoomLevel::L2SubAssembly && batch <= 50;

    let display_name = match manifest.name.as_str() {
        "AdoraNano_SO102" => "Adora Nano · SO-102 强化升级".to_string(),
        "AdoraNano_5k_Steel" => "Adora Nano · 5k 永久钢模量产版".to_string(),
        "SO-102_Shoulder_Proto" => "SO-ARM102 · 双侧轴承环试产验证".to_string(),
        other => other.to_string(),
    };
    let (status_badge, status_tone, preview) = if is_l2_proto {
        ("CNC 样件待验收", "Warn", "ZoomL2")
    } else if is_steel {
        ("另存分支 · 718H 钢模", "Accent", "Moldflow")
    } else if all_gates {
        ("8/8 门禁通过", "Ok", "Hero")
    } else {
        ("DFM 精调中", "Warn", "Hero")
    };

    let (cost_prefix, cost_accent) = if is_l2_proto {
        (format!("小批试产 {} 台 · 单肩 ", batch), "¥148".to_string())
    } else if is_steel {
        (
            format!("放量 {} 台 · 单台 ", fmt_thousands(batch as u64)),
            format!("¥{}", fmt_thousands(tco)),
        )
    } else {
        (
            format!("首批 {} 台 · 单台 ", fmt_thousands(batch as u64)),
            format!("¥{}", fmt_thousands(tco)),
        )
    };

    let stage_variant = match manifest.active_stage {
        Stage::Brief => "Brief",
        Stage::Explore => "Explore",
        Stage::Tune => "Tune",
        Stage::Ship => "Ship",
    };
    let zoom_variant = match manifest.zoom_level {
        ZoomLevel::L0System => "L0",
        ZoomLevel::L1Module => "L1",
        ZoomLevel::L2SubAssembly => "L2",
        ZoomLevel::L3Part => "L3",
    };
    let m02_choice_variant = if is_steel { "Steel718H" } else { "AluSteelInsert" };
    let m01_proc_variant = if is_steel { "Steel718H" } else { "Alu7075" };

    let mut snap_entries = manifest.ui_compat.get("snapshots")
        .and_then(serde_json::Value::as_array).cloned().unwrap_or_default();
    if let Some((lbl, fname)) = new_snap {
        snap_entries.push(serde_json::json!({
            "id": format!("snap-{}", fname),
            "label": lbl,
            "created_at": "刚刚",
            "summary": format!("N={} 台 · 单台 ¥{}", batch, fmt_thousands(tco)),
            "file_name": fname,
        }));
    }
    let mut snap_map = serde_json::Map::new();
    snap_map.insert("stage".into(), serde_json::json!({ stage_variant: [] }));
    snap_map.insert("brief_tab".into(), serde_json::json!({ "Intent": [] }));
    snap_map.insert("tune_tab".into(), serde_json::json!({ "Moldflow": [] }));
    snap_map.insert("viewport_mode".into(), serde_json::json!({ "Model": [] }));
    snap_map.insert("progress_card_visible".into(), serde_json::json!(true));
    snap_map.insert("pool_fdm".into(), serde_json::json!(true));
    snap_map.insert("pool_cnc".into(), serde_json::json!(true));
    snap_map.insert("pool_alu_mold".into(), serde_json::json!(true));
    snap_map.insert("pool_steel_mold".into(), serde_json::json!(true));
    snap_map.insert("zone_preserve_on".into(), serde_json::json!(true));
    snap_map.insert("zone_avoid_on".into(), serde_json::json!(true));
    snap_map.insert("zone_grow_on".into(), serde_json::json!(true));
    snap_map.insert("zone_scope".into(), serde_json::json!({ "DualArm": [] }));
    let is_blank_tmpl = matches!(
        manifest.template.trim().to_ascii_lowercase().as_str(),
        "empty" | "blank" | "universal" | "v3"
    );
    snap_map.insert(
        "zone_prompt".into(),
        serde_json::json!(if is_blank_tmpl {
            ""
        } else {
            "移植 SO-102 轴承环与双侧支撑，严丝合缝对齐原底座"
        }),
    );
    snap_map.insert("batch_volume".into(), serde_json::json!(batch));
    snap_map.insert("selected_plan".into(), serde_json::json!({ "PlanB": [] }));
    snap_map.insert("ghost_enabled".into(), serde_json::json!(true));
    snap_map.insert("closeup_mode".into(), serde_json::json!(false));
    snap_map.insert("proposal_accepted".into(), serde_json::json!(true));
    snap_map.insert("m02_choice".into(), serde_json::json!({ m02_choice_variant: [] }));
    snap_map.insert(
        "m02_confirmed".into(),
        serde_json::json!(!manifest.studio_state.dfm.action_required.iter().any(|f| f.id == "m02_sliders")),
    );
    snap_map.insert(
        "m04_fixed".into(),
        serde_json::json!(!manifest.studio_state.dfm.action_required.iter().any(|f| f.id == "m04_draft")),
    );
    snap_map.insert("dfm_passed_expanded".into(), serde_json::json!(false));
    snap_map.insert("bom_m02_proc".into(), serde_json::json!({ m02_choice_variant: [] }));
    snap_map.insert("bom_m01_m04_proc".into(), serde_json::json!({ m01_proc_variant: [] }));
    snap_map.insert("bom_arm_proc".into(), serde_json::json!({ "Cnc6061": [] }));
    snap_map.insert("bom_brackets_proc".into(), serde_json::json!({ "FdmPetCf": [] }));
    snap_map.insert("selected_bucket".into(), serde_json::json!({ "MoldAluSteel": [] }));
    snap_map.insert("ai_open".into(), serde_json::json!(false));
    snap_map.insert("ai_follow".into(), serde_json::json!(true));
    snap_map.insert("explore_view".into(), serde_json::json!({ "Stage": [] }));
    snap_map.insert("zoom_level".into(), serde_json::json!({ zoom_variant: [] }));
    snap_map.insert("stage_fullscreen".into(), serde_json::json!(manifest.fullscreen));
    snap_map.insert("ghost_context_15pct".into(), serde_json::json!(true));
    snap_map.insert("local_variant_idx".into(), serde_json::json!(0));
    snap_map.insert("adopted_arm_delta_yuan".into(), serde_json::json!(0));
    snap_map.insert("moldflow_gate".into(), serde_json::json!({ "G1": [] }));
    snap_map.insert("moldflow_field".into(), serde_json::json!({ "FillTime": [] }));
    snap_map.insert("moldflow_adopted".into(), serde_json::json!({ "G1": [] }));
    snap_map.insert("moldflow_progress".into(), serde_json::json!(1.0));
    snap_map.insert("moldflow_playing".into(), serde_json::json!(false));

    let obj = serde_json::json!({
        "dir_name": dir_name,
        "display_name": display_name,
        "status_badge": status_badge,
        "status_tone": { status_tone: [] },
        "last_saved_label": "刚刚已保存",
        "last_location_label": format!("上次停留在: {} ({})", zoom_variant, manifest.zoom_target_id),
        "cost_prefix_text": cost_prefix,
        "cost_accent_text": cost_accent,
        "preview": { preview: [] },
        "counts": {
            "brief": counts.brief,
            "explore": counts.explore,
            "tune": counts.tune,
            "ship": counts.ship,
        },
        "stage_progress": if all_gates { 3 } else { 2 },
        "stage_tune_tone": { status_tone: [] },
        "signed_off": all_gates,
        "updated_epoch_secs": epoch_secs(),
        "snapshots": snap_entries,
        "snapshot": serde_json::Value::Object(snap_map),
    });
    obj.as_object().cloned().unwrap_or_default()
}

fn fmt_thousands(n: u64) -> String {
    let s = n.to_string();
    let mut out = String::new();
    for (i, ch) in s.chars().rev().enumerate() {
        if i > 0 && i % 3 == 0 {
            out.push(',');
        }
        out.push(ch);
    }
    out.chars().rev().collect()
}

/// Format current UTC timestamp as ISO-8601 (`YYYY-MM-DDTHH:MM:SSZ`) with zero extra crate deps.
pub fn now_utc_iso() -> String {
    let secs = epoch_secs();
    solid_domain::utc_timestamp(secs)
}

/// Helper to summarize stage counts per manifest as a stable map (used in CLI/MCP reports).
pub fn stage_counts_map(entries: &[ManifestEntry]) -> BTreeMap<String, usize> {
    let c = count_manifest_stages(entries);
    let mut map = BTreeMap::new();
    map.insert("brief".into(), c.brief);
    map.insert("explore".into(), c.explore);
    map.insert("tune".into(), c.tune);
    map.insert("ship".into(), c.ship);
    map.insert("total".into(), c.total);
    map
}

#[cfg(test)]
mod tests {
    use super::*;
    use solid_dfm_tco::adora_reference::{default_proposal_snapshot, DfmTcoModel};
    use solid_domain::{default_spatial_zones, DesignBrief, ViewportMode};
    use solid_physics::adora_reference::solve_variant_physics;

    fn sample_studio_state() -> StudioState {
        let model = DfmTcoModel::default();
        let baseline = solve_variant_physics("orig_10_31", 300.0, &model.constraints);
        let candidates = model.explore_pareto(300.0, 3.5);
        let zoom = model.zoom_scope(ZoomLevel::L0System, "adora_nano_robot", false, None);
        StudioState {
            active_stage: Stage::Tune,
            viewport_mode: ViewportMode::Dfm,
            batch_volume: 200,
            selected_plan_id: "plan_b".into(),
            brief: DesignBrief::default(),
            zones: default_spatial_zones(),
            zoom,
            baseline_physics: baseline,
            candidates,
            active_proposal: default_proposal_snapshot(),
            dfm: model.dfm_inspect("plan_b"),
            bom: model.compute_bom_ledger(),
            gates: model.reference_checks(),
            last_delivery: None,
        }
    }

    #[test]
    fn failed_receipt_restores_existing_asset_and_removes_new_entries() {
        let ws = std::env::temp_dir().join(format!("solid_proj_receipt_{}", std::process::id()));
        fs::create_dir(&ws).unwrap();
        let mut pm = ProjectManager::default();
        pm.project_new("Receipt", &ws, "adora_nano", sample_studio_state(), false).unwrap();
        let root = pm.active_root().unwrap().to_path_buf();
        let target = root.join("03_tune/candidate.mfield");
        let source = ws.join("next.mfield");
        fs::write(&target, b"original").unwrap();
        fs::write(&source, b"replacement").unwrap();
        let before = serde_json::to_value(&pm.manifest).unwrap();
        let log = root.join("agent_log/audit.jsonl");
        fs::rename(&log, ws.join("audit.jsonl")).unwrap();
        fs::create_dir(&log).unwrap();
        let result = pm.fs_import_asset(&source, "tune", "copy", Some("candidate.mfield"), None, None);
        assert!(result.is_err());
        assert_eq!(fs::read(target).unwrap(), b"original");
        assert!(pm.fs_write("03_tune/new.json", "{}", Some("tune")).is_err());
        assert!(!root.join("03_tune/new.json").exists());
        assert_eq!(serde_json::to_value(&pm.manifest).unwrap(), before);
        assert!(fs::read_dir(root.join("03_tune")).unwrap().all(|item|
            !item.unwrap().file_name().to_string_lossy().starts_with(".solid.")));
        fs::remove_dir_all(ws).unwrap();
    }

    #[test]
    fn full_lifecycle_roundtrip_with_dirty_guard_save_as_trash_restore_and_audit() {
        let ws = std::env::temp_dir().join(format!("solid_proj_lifecycle_{}", std::process::id()));
        let _ = fs::remove_dir_all(&ws);
        fs::create_dir_all(&ws).unwrap();

        let ext_asset = ws.join("external_sample.md");
        fs::write(&ext_asset, "# External Reference Asset\n460.0 mm locked\n").unwrap();

        let mut pm = ProjectManager::default();

        // 1. project_new
        let m = pm
            .project_new("Adora Test Alpha", &ws, "adora_nano", sample_studio_state(), false)
            .expect("project_new must succeed");
        assert_eq!(m.schema_version, "1.2");
        assert!(!m.dirty);
        assert_eq!(count_manifest_stages(&m.manifest_entries).total, 4);

        // 2. fs_import_asset & fs_write -> sets dirty=true & delivery_stale=true
        let imp = pm
            .fs_import_asset(&ext_asset, "brief", "copy", None, None, None)
            .expect("fs_import_asset must succeed");
        assert_eq!(imp.stage, "brief");
        assert_eq!(imp.path, "01_brief/external_sample.md");

        let wr = pm
            .fs_write("03_tune/mold_notes.md", "G1 4-pt hot runner 285T", Some("tune"))
            .expect("fs_write must succeed");
        assert_eq!(wr.stage, "tune");
        let st = pm.project_status();
        assert!(st.dirty);
        assert!(st.delivery_stale);

        // 3. project_close rejected with dirty_guard_required!
        let close_err = pm.project_close(false, false).unwrap_err();
        assert_eq!(close_err.error_code(), "dirty_guard_required");

        // 4. project_save with named snapshot
        let saved = pm.project_save(Some("v1.2_checkpoint")).unwrap();
        assert!(!saved.dirty);
        assert!(pm.project_status().recent_snapshots.iter().any(|s| s.starts_with("v1_2_checkpoint")));

        // 5. project_save_as -> independent fork with fresh project_id
        let fork_dir = ws.join("Adora_Fork_5k.solidproj");
        let forked = pm.project_save_as(&fork_dir, "Adora Fork 5k").unwrap();
        assert_ne!(forked.project_id, saved.project_id);
        assert!(!forked.dirty);
        assert!(fork_dir.join("03_tune/mold_notes.md").is_file());

        // 6. fs_move_or_copy (copy + move)
        let copied = pm
            .fs_move_or_copy("03_tune/mold_notes.md", "03_tune/mold_notes_copy.md", "copy")
            .unwrap();
        assert_eq!(copied.path, "03_tune/mold_notes_copy.md");
        let moved = pm
            .fs_move_or_copy("03_tune/mold_notes_copy.md", "02_explore/moved_notes.md", "move")
            .unwrap();
        assert_eq!(moved.stage, "explore");
        assert!(!fork_dir.join("03_tune/mold_notes_copy.md").exists());

        // 7. fs_read text & binary metadata
        let rd = pm.fs_read("02_explore/moved_notes.md", Some(1024)).unwrap();
        assert!(!rd.is_binary);
        assert!(rd.content.unwrap().contains("285T"));

        // 8. fs_delete -> .trash/ (NEVER hard delete!) + restore_from_trash
        let del = pm.fs_delete("02_explore/moved_notes.md", false).unwrap();
        assert!(del.recoverable);
        assert!(fork_dir.join(&del.trash_rel_path).is_file());
        assert!(!fork_dir.join("02_explore/moved_notes.md").exists());

        let rest = pm.fs_delete(&del.trash_id, true).unwrap();
        assert_eq!(rest.op, "restored_from_trash");
        assert!(fork_dir.join("02_explore/moved_notes.md").is_file());

        // 9. project_close(save_before_close=true) -> project_load verifies all SHA-256
        let closed = pm.project_close(true, false).unwrap();
        assert_eq!(closed.status, "closed");
        assert!(!pm.is_open());

        let (reloaded, integrity) = pm.project_load(&fork_dir, false).unwrap();
        assert_eq!(reloaded.name, "Adora Fork 5k");
        assert!(integrity.all_verified);
        assert_eq!(integrity.missing, 0);
        assert_eq!(integrity.modified, 0);

        // 10. Audit log recorded all operations
        let audit_text = fs::read_to_string(fork_dir.join("agent_log/audit.jsonl")).unwrap();
        assert!(audit_text.contains("project_save_as"));
        assert!(audit_text.contains("fs_delete_to_trash"));
        assert!(audit_text.contains("fs_restore_from_trash"));
        assert!(audit_text.contains("project_load"));

        let _ = fs::remove_dir_all(&ws);
    }

    #[test]
    fn sandbox_security_rejects_traversal_abs_path_symlink_escape_and_no_active_project() {
        let ws = std::env::temp_dir().join(format!("solid_proj_sec_{}", std::process::id()));
        let _ = fs::remove_dir_all(&ws);
        fs::create_dir_all(&ws).unwrap();

        let mut pm = ProjectManager::default();

        // 1. No open project -> must fail with no_active_project
        let no_proj_err = pm.fs_write("03_tune/x.txt", "abc", Some("tune")).unwrap_err();
        assert_eq!(no_proj_err.error_code(), "no_active_project");
        assert_eq!(pm.fs_read("01_brief/a.json", None).unwrap_err().error_code(), "no_active_project");

        // Open a project
        pm.project_new("SecTest", &ws, "blank", sample_studio_state(), false)
            .unwrap();
        let proj_root = pm.active_root().unwrap().to_path_buf();

        // 2. Reject path traversal (`../etc/passwd`, `03_tune/../../etc/passwd`)
        for bad in ["../etc/passwd", "03_tune/../../etc/passwd", "..\\..\\secret.txt"] {
            assert_eq!(
                pm.fs_read(bad, None).unwrap_err().error_code(),
                "sandbox_violation",
                "Expected sandbox_violation for read '{}'",
                bad
            );
            assert_eq!(
                pm.fs_write(bad, "pwn", None).unwrap_err().error_code(),
                "sandbox_violation",
                "Expected sandbox_violation for write '{}'",
                bad
            );
        }

        // 3. Reject absolute paths (`/etc/hosts`)
        assert_eq!(
            pm.fs_read("/etc/hosts", None).unwrap_err().error_code(),
            "sandbox_violation"
        );
        assert_eq!(
            pm.fs_write("/etc/hosts", "pwn", None).unwrap_err().error_code(),
            "sandbox_violation"
        );

        // 4. Reject direct mutation of internal control files (`project.json`, `agent_log/audit.jsonl`)
        assert_eq!(
            pm.fs_write("project.json", "{}", None).unwrap_err().error_code(),
            "sandbox_violation"
        );
        assert_eq!(
            pm.fs_delete("agent_log/audit.jsonl", false).unwrap_err().error_code(),
            "sandbox_violation"
        );

        // 5. Reject symlink pointing outside .solidproj/
        #[cfg(unix)]
        {
            let outside_secret = ws.join("outside_secret.txt");
            fs::write(&outside_secret, "TOP_SECRET_OUTSIDE_SANDBOX").unwrap();
            let escape_link = proj_root.join("03_tune/evil_link.txt");
            std::os::unix::fs::symlink(&outside_secret, &escape_link).unwrap();

            assert_eq!(
                pm.fs_read("03_tune/evil_link.txt", None).unwrap_err().error_code(),
                "sandbox_violation"
            );
            assert_eq!(
                pm.fs_write("03_tune/evil_link.txt", "overwrite", None).unwrap_err().error_code(),
                "sandbox_violation"
            );
            assert_eq!(
                pm.fs_delete("03_tune/evil_link.txt", false).unwrap_err().error_code(),
                "sandbox_violation"
            );
        }

        let _ = fs::remove_dir_all(&ws);
    }
}

#[cfg(test)]
mod recovery_tests;
