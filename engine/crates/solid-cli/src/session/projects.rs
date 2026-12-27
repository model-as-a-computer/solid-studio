use crate::EngineSession;
use solid_dfm_tco::adora_reference::DfmTcoModel;
use solid_domain::{
    DesignBrief, ManufacturingProcess, ProjectLifecycleOpReport, ProposalSnapshot, ProposalStatus,
    ZoomLevel,
};
use solid_project::lifecycle_op::{project_lifecycle_op, ProjectLifecycleOpRequest};
use solid_project::{
    FsDeleteResult, FsListEntry, FsReadResult, ManifestEntry, ProjectCloseReport, ProjectError,
    ProjectIntegritySummary, ProjectManifest, ProjectStatusReport,
};
use std::path::Path;

impl EngineSession {
    /// Restore in-memory engine session faithfully from a loaded `.solidproj/` manifest.
    pub fn sync_session_from_manifest(&mut self, manifest: &ProjectManifest) {
        let st = &manifest.studio_state;
        self.is_blank_project = !solid_project::is_reference_template(&manifest.template)
            || manifest.assembly_graph_relpath.is_some()
            || manifest.ui_compat.contains_key("workspace_revision");
        if self.is_blank_project {
            self.adora_dir.clear();
            self.so102_dir.clear();
            self.viewport = Default::default();
        } else {
            (self.adora_dir, self.so102_dir) = solid_ingest::default_refs_dirs();
            self.viewport = manifest
                .ui_compat
                .get("reference_viewport")
                .and_then(|v| serde_json::from_value(v.clone()).ok())
                .unwrap_or_else(solid_domain::adora_reference::viewport);
        }
        self.active_stage = manifest.active_stage;
        self.viewport_mode = st.viewport_mode;
        self.selected_plan_id = st.selected_plan_id.clone();
        self.zoom_level = manifest.zoom_level;
        self.zoom_target_id = manifest.zoom_target_id.clone();
        self.zoom_fullscreen = manifest.fullscreen;
        self.zoom_selected_variant = if st.zoom.selected_variant_id.is_empty() {
            None
        } else {
            Some(st.zoom.selected_variant_id.clone())
        };
        self.brief = st.brief.clone();
        self.zones = st.zones.clone();
        self.proposal = st.active_proposal.clone();
        self.last_delivery = st.last_delivery.clone();

        if self.is_blank_project {
            // Older releases could persist the sample brief alongside a real
            // assembly. Preserve user-defined briefs and zones, never the
            // sample's proposal, selected runner, cost model or approvals.
            if !st.candidates.is_empty() || st.brief.ingest_report.is_some() {
                self.brief = DesignBrief::blank(&manifest.name);
                self.zones.clear();
                self.zoom_level = ZoomLevel::L0System;
                self.zoom_target_id = manifest.name.clone();
                self.zoom_selected_variant = None;
            }
            self.selected_plan_id.clear();
            self.proposal = Self::empty_proposal_snapshot();
            self.last_delivery = None;
            self.model = DfmTcoModel::inactive(self.brief.constraints.clone(), st.batch_volume);
            return;
        }
        let mut model = DfmTcoModel {
            constraints: st.brief.constraints.clone(),
            ..Default::default()
        };
        let _ = model.set_batch_volume(st.batch_volume);

        // Restore per-line process overrides & M02 decision from BOM
        for grp in &st.bom.groups {
            for item in &grp.items {
                model
                    .process_overrides
                    .insert(item.id.clone(), item.process);
                if item.id == "m02_bottom_shell" {
                    model.m02_decision = if item.process == ManufacturingProcess::SteelMold718H {
                        "steel_718h".to_string()
                    } else {
                        "alu_steel_insert".to_string()
                    };
                }
            }
        }

        model.m02_confirmed =
            st.approved_option("m02_sliders") == Some(model.m02_decision.as_str());
        model.m04_draft_fixed = st.approved_option("m04_draft") == Some("auto_draft_2deg");

        // A reference budget can be selected before G7 signoff. Older
        // manifests only recorded the runner name in the signed G7 text.
        if let Some(id) = manifest
            .ui_compat
            .get("m02_runner_budget")
            .and_then(|v| v.as_str())
        {
            let _ = model.apply_moldflow_gate_decision(id);
        } else if let Some(g7) = st.gates.iter().find(|g| g.id == "G7") {
            for gid in ["G1", "G2", "G3", "G0"] {
                if g7.detail.contains(&format!("模流浇口 {}", gid)) {
                    let prev_confirmed = model.m02_confirmed;
                    let _ = model.apply_moldflow_gate_decision(gid);
                    model.m02_confirmed = prev_confirmed;
                    break;
                }
            }
        }

        self.model = model;
    }

    pub(crate) fn sync_active_project_dirty(&mut self, summary_note: &str, affects_delivery: bool) {
        if self.projects.is_open() {
            let state = self.snapshot_state();
            self.projects
                .mark_state_mutated(summary_note, affects_delivery, state);
        }
    }

    pub(crate) fn empty_proposal_snapshot() -> ProposalSnapshot {
        ProposalSnapshot {
            proposal_id: String::new(),
            version: 0,
            title: String::new(),
            status: ProposalStatus::Pending,
            ghost_enabled: false,
            temp_tab_active: false,
            camera_follow_anchor: String::new(),
            deltas: Vec::new(),
        }
    }

    /// Construct the complete next session before creating anything on disk.
    /// A failed switch must leave the current assembly, selections and proofs intact.
    pub fn from_template(
        template: &str,
        name: &str,
        batch: Option<u32>,
    ) -> solid_project::Result<Self> {
        let template = solid_project::canonical_template(template)?;
        if solid_project::is_reference_template(template) {
            let mut example = Self::adora_reference();
            if let Some(qty) = batch {
                example
                    .model
                    .set_batch_volume(qty)
                    .map_err(|e| ProjectError::InvalidProject(e.to_string()))?;
            }
            return Ok(example);
        }
        let mut session = Self::default();
        session.brief.project_name = name.to_owned();
        session.zoom_target_id = name.to_owned();
        if let Some(qty) = batch {
            if !(1..=1_000_000).contains(&qty) {
                return Err(ProjectError::InvalidProject(
                    "Batch must be 1–1000000".into(),
                ));
            }
            session.model.batch_volume = qty;
            session.model.constraints.initial_batch = qty;
            session.brief.constraints.initial_batch = qty;
        }
        Ok(session)
    }

    pub fn project_new(
        &mut self,
        name: &str,
        root_dir: &Path,
        template: &str,
        force_discard_dirty: bool,
    ) -> solid_project::Result<ProjectManifest> {
        self.project_new_with_batch(name, root_dir, template, force_discard_dirty, None)
    }

    pub fn project_new_with_batch(
        &mut self,
        name: &str,
        root_dir: &Path,
        template: &str,
        force_discard_dirty: bool,
        batch: Option<u32>,
    ) -> solid_project::Result<ProjectManifest> {
        let template = solid_project::canonical_template(template)?;
        // The sample generator explicitly prepares a reference session before
        // creating its bundle. No open project can seed a subsequent project.
        let seeded = solid_project::is_reference_template(template)
            && !self.projects.is_open()
            && self.require_reference().is_ok()
            && batch.is_none();
        let mut next = if seeded {
            None
        } else {
            Some(Self::from_template(template, name, batch)?)
        };
        let initial = next.as_ref().unwrap_or(self).snapshot_state();
        let manifest =
            self.projects
                .project_new(name, root_dir, template, initial, force_discard_dirty)?;
        if let Some(mut fresh) = next.take() {
            fresh.projects = std::mem::take(&mut self.projects);
            *self = fresh;
        }
        Ok(manifest)
    }

    pub fn project_load(
        &mut self,
        project_path: &Path,
        force_discard_dirty: bool,
    ) -> solid_project::Result<(ProjectManifest, ProjectIntegritySummary)> {
        let (manifest, integrity) = self
            .projects
            .project_load(project_path, force_discard_dirty)?;
        self.sync_session_from_manifest(&manifest);
        self.print_bay = Default::default();
        // P1-09: Always mirror loaded project's assembly (clearing any stale previous assembly!).
        self.assembly = self.projects.active_assembly.clone();
        self.assembly_out_dir = self
            .projects
            .active_root
            .as_ref()
            .map(|r| r.join("01_brief/assembly_cache"));
        self.issued_edits.clear();
        Ok((manifest, integrity))
    }

    pub fn project_save(
        &mut self,
        snapshot_label: Option<&str>,
    ) -> solid_project::Result<ProjectManifest> {
        if self.projects.is_open() && !self.projects.has_workspace() {
            let st = self.snapshot_state();
            self.projects.sync_studio_state(st);
            self.projects.active_assembly = self.assembly.clone();
        }
        self.projects.project_save(snapshot_label)
    }

    pub fn project_save_as(
        &mut self,
        dest_path: &Path,
        new_name: &str,
    ) -> solid_project::Result<ProjectManifest> {
        if self.projects.is_open() && !self.projects.has_workspace() {
            let st = self.snapshot_state();
            self.projects.sync_studio_state(st);
            self.projects.active_assembly = self.assembly.clone();
        }
        let saved = self.projects.project_save_as(dest_path, new_name)?;
        self.last_delivery = None;
        self.issued_edits.clear();
        self.assembly = self.projects.active_assembly.clone();
        self.assembly_out_dir = self
            .projects
            .active_root
            .as_ref()
            .map(|r| r.join("01_brief/assembly_cache"));
        Ok(saved)
    }

    pub fn project_close(
        &mut self,
        save_before_close: bool,
        force_discard: bool,
    ) -> solid_project::Result<ProjectCloseReport> {
        if save_before_close && self.projects.is_open() && !self.projects.has_workspace() {
            let st = self.snapshot_state();
            self.projects.sync_studio_state(st);
            self.projects.active_assembly = self.assembly.clone();
        }
        let report = self
            .projects
            .project_close(save_before_close, force_discard)?;
        // P1-09: Clear all session state when project closes so nothing leaks into next project!
        *self = Self::default();
        Ok(report)
    }

    pub fn project_status(&self) -> ProjectStatusReport {
        self.projects.project_status()
    }

    pub fn fs_list(
        &self,
        stage_filter: &str,
        rel_dir: Option<&str>,
    ) -> solid_project::Result<Vec<FsListEntry>> {
        self.projects.fs_list(stage_filter, rel_dir)
    }

    pub fn fs_read(
        &self,
        rel_path: &str,
        max_bytes: Option<usize>,
    ) -> solid_project::Result<FsReadResult> {
        self.projects.fs_read(rel_path, max_bytes)
    }

    pub fn fs_write(
        &mut self,
        rel_path: &str,
        content: &str,
        stage_opt: Option<&str>,
    ) -> solid_project::Result<ManifestEntry> {
        self.projects.fs_write(rel_path, content, stage_opt)
    }

    pub fn fs_import_asset(
        &mut self,
        source_abs_path: &Path,
        stage: &str,
        copy_mode: &str,
        custom_rel_subpath: Option<&str>,
        display_title: Option<&str>,
        display_sub: Option<&str>,
    ) -> solid_project::Result<ManifestEntry> {
        self.projects.fs_import_asset(
            source_abs_path,
            stage,
            copy_mode,
            custom_rel_subpath,
            display_title,
            display_sub,
        )
    }

    pub fn fs_move_or_copy(
        &mut self,
        src_rel_path: &str,
        dst_rel_path: &str,
        mode: &str,
    ) -> solid_project::Result<ManifestEntry> {
        self.projects
            .fs_move_or_copy(src_rel_path, dst_rel_path, mode)
    }

    pub fn fs_delete(
        &mut self,
        rel_path: &str,
        restore_from_trash: bool,
    ) -> solid_project::Result<FsDeleteResult> {
        self.projects.fs_delete(rel_path, restore_from_trash)
    }

    /// Tool 57: `project_lifecycle_op` — create / save_as / list / append_chat / read_chat.
    pub fn project_lifecycle_op(
        &self,
        action: &str,
        project_name: Option<&str>,
        source_path: Option<&Path>,
        project_dir: Option<&Path>,
        role: Option<&str>,
        content: Option<&str>,
    ) -> Result<ProjectLifecycleOpReport, String> {
        project_lifecycle_op(&ProjectLifecycleOpRequest {
            action,
            project_name,
            source_path,
            project_dir,
            role,
            content,
        })
    }
}
