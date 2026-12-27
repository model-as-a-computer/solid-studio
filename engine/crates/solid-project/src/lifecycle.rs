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

        let stem = sanitize_project_stem(name);
        let folder_name = if stem.ends_with(".solidproj") {
            stem.clone()
        } else {
            format!("{}.solidproj", stem)
        };
        let proj_root = root_dir.join(&folder_name);
        if proj_root.is_symlink() {
            return Err(ProjectError::SandboxViolation(
                "Linked project directory".into(),
            ));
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
            fs::create_dir_all(proj_root.join(sub)).map_err(|e| ProjectError::Io(e.to_string()))?;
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

        self.workspace_base = None;
        self.incompatible_changes = false;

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
            resolve_sandboxed_path(&canonical_root, &entry.path)
                .map_err(ProjectError::SandboxViolation)?;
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
        let desktop = manifest.ui_compat.contains_key("workspace_revision");
        let mut restored_asm: Option<solid_domain::AssemblyGraph> = (!desktop)
            .then(|| {
                manifest
                    .assembly_graph_relpath
                    .as_deref()
                    .unwrap_or("01_brief/assembly_graph.json")
            })
            .and_then(|rel| {
                let p = resolve_sandboxed_path(&canonical_root, rel).ok()?.abs_path;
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
        self.workspace_base = Some(sha256_bytes(raw.as_bytes()));
        self.incompatible_changes = false;
        if !log {
            return Ok((manifest, integrity));
        }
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
        if self.has_workspace() {
            return self.checkpoint_current(None, snapshot_label);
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
            let asm_bytes =
                serde_json::to_vec_pretty(asm).map_err(|e| ProjectError::Io(e.to_string()))?;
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
        if final_dest.symlink_metadata().is_ok() {
            return Err(ProjectError::DestExists(final_dest.display().to_string()));
        }
        if let Some(parent) = final_dest.parent() {
            fs::create_dir_all(parent).map_err(|e| ProjectError::Io(e.to_string()))?;
        }
        fs::create_dir(&final_dest).map_err(|e| ProjectError::Io(e.to_string()))?;
        let publish = || -> Result<(ProjectManager, ProjectManifest)> {
            workspace::copy_branch(&src_root, &final_dest, Path::new(""), false)
                .map_err(ProjectError::Io)?;
            for sub in [
                "01_brief",
                "02_explore",
                "03_tune",
                "04_ship",
                "snapshots",
                "agent_log",
                ".trash",
            ] {
                fs::create_dir_all(final_dest.join(sub))
                    .map_err(|e| ProjectError::Io(e.to_string()))?;
            }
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
            branch.active_root =
                Some(fs::canonicalize(&final_dest).map_err(|e| ProjectError::Io(e.to_string()))?);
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
            Ok((branch, saved))
        };
        match publish() {
            Ok((manager, saved)) => {
                *self = manager;
                Ok(saved)
            }
            Err(e) => {
                let _ = fs::remove_dir_all(&final_dest);
                Err(e)
            }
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
            let x =
                f32::from_le_bytes([data[off], data[off + 1], data[off + 2], data[off + 3]]) as f64;
            let y = f32::from_le_bytes([data[off + 4], data[off + 5], data[off + 6], data[off + 7]])
                as f64;
            let z =
                f32::from_le_bytes([data[off + 8], data[off + 9], data[off + 10], data[off + 11]])
                    as f64;
            *v = [x * scale, y * scale, z * scale];
            off += 24;
        }
        tris.push(tri);
    }
    Ok(solid_ingest::assembly::compute_tris_geometry_sha256(&tris))
}
