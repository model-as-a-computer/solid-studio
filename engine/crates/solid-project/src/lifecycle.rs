//! Open, checkpoint, branch and close a standalone project.
use super::*;

impl ProjectManager {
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

        let target = root_dir.join(format!("{}.solidproj", sanitize_project_stem(name)));
        self.create_at(name, &target, template, initial_state, None, SCHEMA_VERSION)
    }

    pub(super) fn create_at(
        &mut self,
        name: &str,
        target: &Path,
        template: &str,
        initial_state: StudioState,
        source: Option<&Path>,
        schema: &str,
    ) -> Result<ProjectManifest> {
        let stem = sanitize_project_stem(name);
        let ts = now_utc_iso();
        let pid = fresh_project_id(&stem);
        let tmpl = if template.trim().is_empty() {
            "adora_nano".to_string()
        } else {
            template.trim().to_string()
        };

        let manifest = ProjectManifest {
            schema_version: schema.to_owned(),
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

        let (manager, saved) = sandbox::publish_directory(target, |stage, dest| {
            sandbox::create_layout(stage).map_err(ProjectError::Io)?;
            let mut pending = ProjectManager {
                active_root: Some(stage.to_owned()),
                manifest: Some(manifest),
                ..ProjectManager::default()
            };
            let rel = if let Some(src) = source {
                if !src.symlink_metadata().is_ok_and(|m| m.is_file()) {
                    return Err(ProjectError::InvalidProject(
                        "Expected a regular source file".into(),
                    ));
                }
                Some(
                    pending
                        .fs_import_asset(src, "brief", "copy", None, None, None)?
                        .path,
                )
            } else {
                None
            };
            let meta = &mut pending
                .manifest
                .as_mut()
                .ok_or(ProjectError::NoActiveProject)?
                .ui_compat;
            meta.insert("source_cad_relpath".into(), serde_json::json!(rel));
            meta.insert("created_unix".into(), serde_json::json!(epoch_secs()));
            let saved = pending.project_save(None)?;
            pending.write_audit(
                "project_new",
                "project.json",
                None,
                &format!("Created project '{name}'"),
            )?;
            if schema == "3.0" {
                solid_domain::chat::append(stage, &[]).map_err(ProjectError::Io)?;
            }
            pending.active_root = Some(dest.to_owned());
            Ok((pending, saved))
        })?;
        *self = manager;
        Ok(saved)
    }

    /// 2. `project_load(project_path, force_discard_dirty)` — validate manifest & SHA-256 checksums.
    pub fn project_load(
        &mut self,
        project_path: &Path,
        force_discard_dirty: bool,
    ) -> Result<(ProjectManifest, ProjectIntegritySummary)> {
        self.load_project(project_path, force_discard_dirty, true)
    }

    pub(super) fn load_project(
        &mut self,
        project_path: &Path,
        force_discard_dirty: bool,
        log: bool,
    ) -> Result<(ProjectManifest, ProjectIntegritySummary)> {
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
        let raw =
            fs::read_to_string(&manifest_path).map_err(|e| ProjectError::Io(e.to_string()))?;
        let mut manifest = parse_and_migrate_manifest(&raw, project_path)?;

        let canonical_root =
            fs::canonicalize(project_path).map_err(|e| ProjectError::Io(e.to_string()))?;

        // Verify SHA-256 integrity of every tracked manifest entry
        let mut verified = 0usize;
        let mut modified = 0usize;
        let mut missing = 0usize;
        for entry in &mut manifest.manifest_entries {
            let checked = resolve_sandboxed_path(&canonical_root, &entry.path)
                .map_err(ProjectError::SandboxViolation)?;
            match checked {
                sp if sp.abs_path.is_file() => {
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

        let restored_asm = embedded::restore(&canonical_root, &manifest)?;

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

        let opened = ProjectManager {
            active_root: Some(canonical_root),
            manifest: Some(manifest.clone()),
            active_assembly: restored_asm,
            workspace_base: Some(sha256_bytes(raw.as_bytes())),
            incompatible_changes: false,
        };
        if log {
            opened.write_audit(
                "project_load",
                "project.json",
                None,
                &format!(
                    "Loaded '{}' (verified={}, modified={}, missing={})",
                    manifest.name, verified, modified, missing
                ),
            )?;
        }
        *self = opened;
        Ok((manifest, integrity))
    }

    /// 3. `project_save(snapshot_label)` — atomic write of stage states + `project.json` + optional named snapshot.
    pub fn project_save(&mut self, snapshot_label: Option<&str>) -> Result<ProjectManifest> {
        if self.has_workspace() {
            return self.checkpoint_current(None, snapshot_label);
        }
        let root = self.active_root()?.to_path_buf();
        let _lock = self.reserve_current(&root)?;
        let mut staged = sandbox::FileBatch::default();
        let mut next = self.manifest.clone().ok_or(ProjectError::NoActiveProject)?;
        let manifest = &mut next;
        if manifest
            .ui_compat
            .get("snapshots")
            .is_some_and(|v| !v.is_array() && !v.is_null())
        {
            return Err(ProjectError::InvalidProject(
                "Malformed snapshot index".into(),
            ));
        }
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
            "all_gates_passed": manifest.studio_state.has_current_delivery() && !manifest.delivery_stale,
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

        if let Some(asm) = assembly.as_mut() {
            embedded::save(&root, asm, manifest, &mut staged)?;
        }

        // Recalculate SHA-256 on all tracked files and mark clean
        for entry in &mut manifest.manifest_entries {
            let p = resolve_sandboxed_path(&root, &entry.path)
                .map_err(ProjectError::SandboxViolation)?
                .abs_path;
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
            let fname = format!(
                "{}_{}_{}_{}.json",
                safe_lbl,
                ts_compact,
                std::process::id(),
                ID_SEQ.fetch_add(1, Ordering::Relaxed)
            );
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
            let path = resolve_sandboxed_path(&root, &snap_rel)
                .map_err(ProjectError::SandboxViolation)?
                .abs_path;
            if path.exists() {
                return Err(ProjectError::DestExists(snap_rel));
            }
            staged
                .put(&path, &manifest_bytes)
                .map_err(ProjectError::Io)?;
            snap_note = format!(" + snapshot {}", snap_rel);
        }
        staged
            .put(&root.join("project.json"), &manifest_bytes)
            .map_err(ProjectError::Io)?;
        self.write_audit(
            "project_save",
            "project.json",
            Some(manifest_sha.clone()),
            &format!(
                "Saved '{}' ({} tracked files){}",
                manifest.name,
                manifest.manifest_entries.len(),
                snap_note
            ),
        )?;
        staged.commit();
        self.workspace_base = Some(manifest_sha);
        self.active_assembly = assembly;
        self.manifest = Some(next.clone());
        Ok(next)
    }

    /// Clone active `.solidproj/` recursively (`project_save_as`),
    /// excluding `.trash/`, into an independent project with a fresh `project_id`.
    pub fn project_save_as(&mut self, dest_path: &Path, new_name: &str) -> Result<ProjectManifest> {
        let src_root = self.active_root()?.to_path_buf();
        let src_manifest = self.manifest.clone().ok_or(ProjectError::NoActiveProject)?;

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

        if self.has_workspace() {
            return self.checkpoint_current(Some((final_dest, new_name)), None);
        }

        sandbox::separate_destination(&src_root, &final_dest)
            .map_err(ProjectError::InvalidProject)?;
        let _lock = self.reserve_current(&src_root)?;
        let (manager, saved) = sandbox::publish_directory(&final_dest, |stage, dest| {
            workspace::copy_branch(&src_root, stage, Path::new(""), false)
                .map_err(ProjectError::Io)?;
            sandbox::create_layout(stage).map_err(ProjectError::Io)?;
            let mut forked = src_manifest;
            forked.project_id = fresh_project_id(&sanitize_project_stem(new_name));
            forked.name = new_name.trim().to_string();
            forked.created_at_utc = now_utc_iso();
            forked.delivery_stale = true;
            forked.studio_state.last_delivery = None;
            forked.studio_state.gates.clear();
            forked.manifest_entries.retain(|e| {
                e.stage != "ship" && !Path::new(&e.path.to_ascii_lowercase()).starts_with("04_ship")
            });
            let mut branch = self.clone();
            branch.active_root = Some(stage.to_owned());
            branch.manifest = Some(forked);
            branch.workspace_base = None;
            let saved = branch.project_save(Some("branched_save_as"))?;
            branch.write_audit(
                "project_save_as",
                "project.json",
                None,
                &format!(
                    "Cloned from {} (new_id={})",
                    src_root.display(),
                    saved.project_id
                ),
            )?;
            if let Some(graph) = &mut branch.active_assembly {
                let rebase = |s: &mut String| -> Result<()> {
                    let rel = Path::new(s)
                        .strip_prefix(stage)
                        .map_err(|e| ProjectError::InvalidProject(e.to_string()))?;
                    *s = dest.join(rel).display().to_string();
                    Ok(())
                };
                rebase(&mut graph.source_path)?;
                for part in &mut graph.parts {
                    rebase(&mut part.meshbin_path)?;
                    rebase(&mut part.source_mesh_path)?;
                }
            }
            branch.active_root = Some(dest.to_owned());
            Ok((branch, saved))
        })?;
        *self = manager;
        Ok(saved)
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
        self.workspace_base = None;
        self.incompatible_changes = false;

        Ok(ProjectCloseReport {
            closed_project_path: root.display().to_string(),
            closed_project_name: name,
            saved_before_close: save_before_close,
            status: "closed".to_string(),
        })
    }
}
