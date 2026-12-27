use crate::EngineSession;
use solid_dfm_tco::adora_reference::{default_proposal_snapshot, DfmTcoModel};
use solid_domain::{
    default_spatial_zones, DesignBrief, ManufacturingProcess, ProjectLifecycleOpReport,
    ProposalSnapshot, ProposalStatus, Stage, ViewportControlState, ViewportMode, ZoomLevel,
};
use solid_project::lifecycle_op::{project_lifecycle_op, ProjectLifecycleOpRequest};
use solid_project::{
    FsDeleteResult, FsListEntry, FsReadResult, ManifestEntry, ProjectCloseReport,
    ProjectIntegritySummary, ProjectManifest, ProjectStatusReport,
};
use std::path::Path;

impl EngineSession {
    /// Restore in-memory engine session faithfully from a loaded `.solidproj/` manifest.
    pub fn sync_session_from_manifest(&mut self, manifest: &ProjectManifest) {
        let st = &manifest.studio_state;
        self.viewport = manifest
            .ui_compat
            .get("reference_viewport")
            .and_then(|v| serde_json::from_value(v.clone()).ok())
            .unwrap_or_default();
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

        let mut model = DfmTcoModel {
            constraints: st.brief.constraints.clone(),
            ..Default::default()
        };
        if manifest.ui_compat.contains_key("workspace_revision") {
            // The original template model only accepts 20–10k. This is a
            // loaded workspace, whose independently validated range is wider.
            model.batch_volume = st.batch_volume;
        } else {
            let _ = model.set_batch_volume(st.batch_volume);
        }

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

        // An absent report does not certify any decision.
        let approved = |id: &str| {
            !st.dfm.action_required.iter().any(|f| f.id == id)
                && st.dfm.passed.iter().any(|f| {
                    f.id == id
                        && f.resolved
                        && !f.action_required
                        && f.selected_option.as_deref().is_some_and(|s| !s.is_empty())
                })
        };
        model.m02_confirmed = approved("m02_sliders");
        model.m04_draft_fixed = approved("m04_draft");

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

    fn is_blank_template(template: &str) -> bool {
        matches!(
            template.trim().to_ascii_lowercase().as_str(),
            "empty" | "blank" | "universal" | "v3"
        )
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

    /// Reset all in-memory session state cleanly (prevents cross-project leakage across close/new).
    fn reset_session_state(&mut self, blank: bool, project_name: &str) {
        self.active_stage = Stage::Brief;
        self.viewport = ViewportControlState::default();
        self.viewport_mode = ViewportMode::Model;
        self.selected_plan_id = if blank {
            String::new()
        } else {
            "plan_b".to_string()
        };
        self.zoom_level = ZoomLevel::L0System;
        self.zoom_fullscreen = false;
        self.zoom_selected_variant = None;
        self.model = DfmTcoModel::default();
        self.last_delivery = None;
        self.assembly = None;
        self.assembly_out_dir = None;
        self.issued_edits.clear();
        self.is_blank_project = blank;
        if blank {
            self.brief = DesignBrief::blank(project_name);
            self.zoom_target_id = project_name.to_string();
            self.zones = Vec::new();
            self.proposal = Self::empty_proposal_snapshot();
        } else {
            self.brief = DesignBrief::default();
            self.zoom_target_id = "adora_nano_robot".to_string();
            self.zones = default_spatial_zones();
            self.proposal = default_proposal_snapshot();
        }
    }

    pub fn project_new(
        &mut self,
        name: &str,
        root_dir: &Path,
        template: &str,
        force_discard_dirty: bool,
    ) -> solid_project::Result<ProjectManifest> {
        // P1-09 & P1-17: Blank/universal templates ALWAYS start from clean domain-neutral state
        // (zero legacy product strings); never mutate `self` unless `self.projects.project_new` succeeds!
        let blank = Self::is_blank_template(template);
        let switching = self.projects.is_open();
        let initial = if blank {
            solid_project::blank_studio_state(name)
        } else if switching {
            Self::default().snapshot_state()
        } else {
            self.snapshot_state()
        };
        let manifest =
            self.projects
                .project_new(name, root_dir, template, initial, force_discard_dirty)?;
        if blank || switching {
            self.reset_session_state(blank, name);
        } else {
            self.is_blank_project = false;
            self.assembly = None;
            self.assembly_out_dir = None;
            self.issued_edits.clear();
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
        self.is_blank_project = Self::is_blank_template(&manifest.template);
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
        self.reset_session_state(false, "");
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
