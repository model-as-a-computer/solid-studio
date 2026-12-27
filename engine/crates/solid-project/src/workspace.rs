//! Desktop checkpoints have one commit point. Preserve imported/legacy metadata and
//! publish the revision in project.json only after validating its source and base.
use super::*;
use serde_json::{json, Value};

#[derive(Debug, Deserialize)]
pub struct WorkspaceSave {
    pub path: PathBuf,
    pub operation: String,
    pub base_sha256: String,
    pub project_id: String,
    pub design: Value,
    pub snapshot_label: Option<String>,
}

struct WriteLock(PathBuf);
impl Drop for WriteLock {
    fn drop(&mut self) {
        let _ = fs::remove_file(&self.0);
    }
}

fn lock_project(root: &Path) -> std::result::Result<WriteLock, String> {
    let lock = root.join(".studio-saving");
    fs::OpenOptions::new()
        .create_new(true)
        .write(true)
        .open(&lock)
        .map_err(|e| format!("Cannot reserve project {}: {e}", root.display()))?;
    Ok(WriteLock(lock))
}

fn managed_attachment(path: &Path) -> bool {
    let digest = |s: &str| {
        s.len() == 64
            && s.bytes()
                .all(|b| b.is_ascii_hexdigit() && !b.is_ascii_uppercase())
    };
    if let Ok(tail) = path.strip_prefix("01_brief/references") {
        return tail.iter().next().and_then(|s| s.to_str()).is_some_and(digest);
    }
    if let Ok(tail) = path.strip_prefix("01_brief/linked") {
        return tail
            .to_str()
            .and_then(|s| s.strip_suffix(".step"))
            .is_some_and(digest);
    }
    false
}

// Keep customer documents, even nested files named project.json. Releases
// belong to the issuing project. Content-addressed attachments are installed
// separately from the active design and its indexed checkpoints.
fn copy_branch(src: &Path, dst: &Path, relative: &Path) -> std::result::Result<(), String> {
    for item in fs::read_dir(src.join(relative)).map_err(|e| e.to_string())? {
        let entry = item.map_err(|e| e.to_string())?;
        let name = entry.file_name();
        if relative.as_os_str().is_empty()
            && (matches!(
                name.to_str(),
                Some(".trash" | ".studio-saving" | "project.json" | "studio_ui.json" | "04_ship")
            ) || name.to_string_lossy().starts_with(".stage-"))
        {
            continue;
        }
        let path = relative.join(&name);
        if managed_attachment(&path) {
            continue;
        }
        let dest = dst.join(&path);
        let kind = entry.file_type().map_err(|e| e.to_string())?;
        if kind.is_dir() {
            fs::create_dir(&dest).map_err(|e| e.to_string())?;
            copy_branch(src, dst, &path)?;
        } else if kind.is_file() {
            fs::copy(entry.path(), dest).map_err(|e| e.to_string())?;
        } else {
            return Err(format!(
                "Cannot branch linked or special file {}",
                entry.path().display()
            ));
        }
    }
    Ok(())
}

fn inputs(
    state: &Value,
) -> std::result::Result<
    (
        Vec<solid_ingest::references::Reference>,
        solid_ingest::linked_step::Links,
    ),
    String,
> {
    let inputs: Vec<solid_ingest::references::Reference> = state["intent"]
        .get("references")
        .map(|v| serde_json::from_value(v.clone()))
        .transpose()
        .map_err(|e| e.to_string())?
        .unwrap_or_default();
    solid_ingest::references::validate_set(&inputs)?;
    let links: solid_ingest::linked_step::Links = state
        .get("step_links")
        .map(|v| serde_json::from_value(v.clone()))
        .transpose()
        .map_err(|e| e.to_string())?
        .unwrap_or_default();
    Ok((inputs, links))
}

fn checkpoint_inputs(src: &Path, dst: &Path, record: &Value) -> std::result::Result<(), String> {
    let keep = |relative: &Path, sha: &str| {
        let path = relative.to_str().ok_or("Invalid checkpoint attachment name")?;
        let from = resolve_sandboxed_path(src, path)
            .map_err(|e| e.to_string())?
            .abs_path;
        let to = resolve_sandboxed_path(dst, path)
            .map_err(|e| e.to_string())?
            .abs_path;
        solid_ingest::references::export_file(&from, &to, sha)
    };
    for row in record["snapshots"].as_array().into_iter().flatten() {
        let file = row["file_name"].as_str().ok_or("Missing snapshot name")?;
        let mut components = Path::new(file).components();
        if !matches!(components.next(), Some(std::path::Component::Normal(_))) || components.next().is_some()
        {
            return Err("Invalid snapshot name".into());
        }
        let bytes = fs::read(dst.join("snapshots").join(file)).map_err(|e| e.to_string())?;
        if row["sha256"] != sha256_bytes(&bytes) {
            return Err(format!("Checkpoint changed: {file}"));
        }
        let document: Value = serde_json::from_slice(&bytes).map_err(|e| e.to_string())?;
        let design = &document["workspace_revision"];
        if design["revision"] != row["revision"] || !design["engineering"].is_object() {
            return Err(format!("Invalid checkpoint revision: {file}"));
        }
        let state = &design["engineering"];
        let (inputs, links) = inputs(state)?;
        for item in inputs {
            for (path, sha) in &item.files {
                keep(&item.relative().join(path), sha)?;
            }
        }
        for link in links.values() {
            keep(&link.relative()?, &link.step_sha256)?;
        }
    }
    Ok(())
}

/// Retain the source, visuals, collision meshes and textures. Avoid a recursive copy of
/// the source directory. Relative package paths survive project relocation.
fn archive_sources(
    set: &solid_ingest::references::SourceSet,
    root: &Path,
    hash: &str,
) -> std::result::Result<(), String> {
    for (rel, (file, sha)) in &set.files {
        let target = resolve_sandboxed_path(root, &rel.to_string_lossy())
            .map_err(|e| e.to_string())?
            .abs_path;
        if !target.exists() {
            fs::create_dir_all(target.parent().ok_or("Invalid archive location")?)
                .map_err(|e| e.to_string())?;
            let mut out = fs::File::create_new(&target).map_err(|e| e.to_string())?;
            std::io::copy(&mut fs::File::open(file).map_err(|e| e.to_string())?, &mut out)
                .map_err(|e| e.to_string())?;
            out.sync_all().map_err(|e| e.to_string())?;
        }
        if &solid_ingest::sha256_file(&target).map_err(|e| e.to_string())?.1 != sha {
            return Err(format!("Archived visual differs from source {}", rel.display()));
        }
    }
    if solid_ingest::assembly::source_sha256(&root.join(&set.source)).map_err(|e| e.to_string())? != hash {
        return Err("Source archive did not restore the design".into());
    }
    Ok(())
}

/// A readable external model does not prove that its portable project copy
/// is intact. Check every recorded dependency before advancing the receipt.
fn verify_archive(root: &Path, archive: &Value, expected: &str) -> std::result::Result<(), String> {
    let prefix = Path::new("01_brief").join(expected);
    let resolve = |row: &Value| -> std::result::Result<PathBuf, String> {
        let rel = row["path"].as_str().ok_or("Missing archived path")?;
        if !Path::new(rel).starts_with(&prefix) {
            return Err(format!("Invalid source archive path: {rel}"));
        }
        Ok(resolve_sandboxed_path(root, rel)
            .map_err(|e| e.to_string())?
            .abs_path)
    };
    let source = resolve(archive)?;
    let files = archive["files"].as_array().ok_or("Invalid archived file list")?;
    if files.is_empty() || archive["source_sha256"] != expected || !archive["portable"].is_boolean() {
        return Err("Source archive identity changed".into());
    }
    let mut seen = std::collections::BTreeSet::new();
    for row in files {
        let path = resolve(row)?;
        if row["sha256"] != solid_ingest::sha256_file(&path).map_err(|e| e.to_string())?.1
            || !seen.insert(path)
        {
            return Err(format!("Archived input changed: {}", row["path"]));
        }
    }
    if archive["portable"] == true {
        if solid_ingest::assembly::source_sha256(&source).map_err(|e| e.to_string())? != expected {
            return Err("Archived model or dependencies changed".into());
        }
    } else if !seen.contains(&source) {
        return Err("Missing nonportable source in project archive".into());
    }
    Ok(())
}

/// Older clients still read the stage summary in the MCP response. Derive
/// it from the same revision that the desktop restores. The old template
/// process enum cannot represent a v3 mixed plan, so a template quote and
/// precomputed demo results would be misleading here.
pub(super) fn with_revision(mut m: ProjectManifest) -> Result<ProjectManifest> {
    let Some(design) = m.ui_compat.get("workspace_revision") else {
        return Ok(m);
    };
    let engineering = &design["engineering"];
    let invalid = || ProjectError::InvalidProject("Incomplete Studio revision".into());
    let batch = engineering["batch_qty"]
        .as_u64()
        .filter(|n| (1..=50_000).contains(n))
        .ok_or_else(invalid)? as u32;
    if design["schema"] != 1
        || !engineering["part_states"]
            .as_array()
            .is_some_and(|r| !r.is_empty())
    {
        return Err(invalid());
    }
    m.active_stage = match design["stage"].as_str() {
        Some("Import") => Stage::Brief,
        Some("Allocate") => Stage::Explore,
        Some("Adapt") => Stage::Tune,
        Some("Ship") => Stage::Ship,
        _ => return Err(invalid()),
    };
    m.zoom_level = match design["view"]["level"].as_u64().unwrap_or(0) {
        0 => ZoomLevel::L0System,
        1 => ZoomLevel::L1Module,
        2 => ZoomLevel::L2SubAssembly,
        3 => ZoomLevel::L3Part,
        _ => return Err(invalid()),
    };
    m.zoom_target_id = design["selected_part"].as_str().unwrap_or_default().to_string();
    m.assembly_graph_relpath = None;
    let mut st = blank_studio_state(&m.name);
    st.zoom.current_level = m.zoom_level;
    st.zoom.target_id = m.zoom_target_id.clone();
    st.zoom.target_label = m.zoom_target_id.clone();
    st.active_stage = m.active_stage;
    st.batch_volume = batch;
    st.bom.batch_volume = batch;
    st.dfm.batch_volume = batch;
    st.dfm.all_resolved = false;
    st.baseline_physics.deflection_pass = false;
    st.baseline_physics.gimbal_clear = false;
    st.baseline_physics.fracture_risk = "unverified".into();
    st.brief.intent_text = engineering["intent"]["purpose"]
        .as_str()
        .unwrap_or_default()
        .to_string();
    let constraints = &mut st.brief.constraints;
    constraints.initial_batch = batch;
    let forecast = engineering["goal"]["scale_batch"]
        .as_u64()
        .filter(|n| (1..=50_000).contains(n))
        .unwrap_or(batch as u64);
    constraints.scale_batch_min = forecast as u32;
    constraints.scale_batch_max = forecast as u32;
    let extension = &engineering["criteria"]["full_extension"];
    constraints.min_payload_g = extension["min_payload_g"].as_f64().unwrap_or_default();
    constraints.max_deflection_mm = extension["max_deflection_um"].as_f64().unwrap_or_default() / 1000.;
    m.studio_state = st;
    Ok(m)
}

impl ProjectManager {
    pub fn has_workspace(&self) -> bool {
        self.manifest
            .as_ref()
            .is_some_and(|m| m.ui_compat.contains_key("workspace_revision"))
    }

    // Standalone MCP and the desktop share the commit point, identity
    // checks, attachment validation, snapshot format and branch semantics.
    pub(super) fn checkpoint_current(
        &mut self,
        dest: Option<(PathBuf, &str)>,
        label: Option<&str>,
    ) -> Result<ProjectManifest> {
        if self.incompatible_changes {
            return Err(ProjectError::InvalidProject(
                "Unsaved engine changes require a complete Studio workspace revision".into(),
            ));
        }
        let root = self.active_root()?;
        let current = self.manifest.as_ref().ok_or(ProjectError::NoActiveProject)?;
        let mut design = current
            .ui_compat
            .get("workspace_revision")
            .cloned()
            .ok_or(ProjectError::NoActiveProject)?;
        if let Some(archive) = current
            .ui_compat
            .get("source_archive")
            .filter(|a| a["portable"] == true)
        {
            let rel = archive["path"]
                .as_str()
                .ok_or_else(|| ProjectError::InvalidProject("Missing source archive".into()))?;
            let path = resolve_sandboxed_path(root, rel)
                .map_err(ProjectError::SandboxViolation)?
                .abs_path;
            design["source_path"] = json!(path);
        }
        let engineering = &design["engineering"];
        let (references, links) = inputs(engineering).map_err(ProjectError::InvalidProject)?;
        for item in &references {
            item.restore(root).map_err(ProjectError::InvalidProject)?;
        }
        for link in links.values() {
            link.restore(root).map_err(ProjectError::InvalidProject)?;
        }
        let (op, path, name) = match dest {
            Some((path, name)) => ("branch", path, Some(name)),
            None => ("save", root.to_owned(), None),
        };
        let req = WorkspaceSave {
            path,
            operation: op.into(),
            base_sha256: self
                .workspace_base
                .clone()
                .ok_or_else(|| ProjectError::InvalidProject("Missing workspace base".into()))?,
            project_id: current.project_id.clone(),
            design,
            snapshot_label: label.map(str::to_owned),
        };
        self.publish_workspace(req, name)
            .map_err(ProjectError::InvalidProject)?;
        self.manifest.clone().ok_or(ProjectError::NoActiveProject)
    }

    pub fn save_workspace(&mut self, req: WorkspaceSave) -> std::result::Result<Value, String> {
        self.publish_workspace(req, None)
    }

    fn publish_workspace(
        &mut self,
        req: WorkspaceSave,
        name: Option<&str>,
    ) -> std::result::Result<Value, String> {
        let create = req.operation == "create";
        let branch = req.operation == "branch";
        if !create && !branch && req.operation != "save" {
            return Err("Unknown workspace operation".into());
        }
        if req.path.extension().and_then(|e| e.to_str()) != Some("solidproj") {
            return Err("Expected a .solidproj directory".into());
        }
        let design = &req.design;
        let batch = design["engineering"]["batch_qty"]
            .as_u64()
            .filter(|n| (1..=50_000).contains(n))
            .ok_or("Invalid batch")?;
        let source = design["source_path"].as_str().ok_or("Missing source")?;
        let source_hash =
            solid_ingest::assembly::source_sha256(Path::new(source)).map_err(|e| e.to_string())?;
        if design["source_sha256"] != source_hash
            || design["schema"] != 1
            || design["engineering"]["part_states"]
                .as_array()
                .is_none_or(|p| p.is_empty())
        {
            return Err("Source changed or design is incomplete. Reopen the source.".into());
        }
        let fs_error = |e: std::io::Error| e.to_string();
        let parent = req.path.parent().ok_or("Missing project parent")?;
        fs::create_dir_all(parent).map_err(fs_error)?;
        let root = fs::canonicalize(parent)
            .map_err(fs_error)?
            .join(req.path.file_name().ok_or("Missing project file name")?);
        let stem = root
            .file_stem()
            .and_then(|s| s.to_str())
            .ok_or("Invalid project name")?;
        let mut base_lock = None;
        let mut record = if create {
            json!({"schema_version":"3.0", "template":"blank", "manifest_entries":[]})
        } else {
            let active = self.active_root.as_deref().ok_or("No active project")?;
            if (branch && root.starts_with(active)) || (!branch && active != root) {
                return Err("Project path does not match active session".into());
            }
            base_lock = Some(lock_project(active)?);
            let bytes = fs::read(active.join("project.json")).map_err(fs_error)?;
            if sha256_bytes(&bytes) != req.base_sha256 {
                return Err("The project changed on disk. Reopen before saving.".into());
            }
            let mut val: Value = serde_json::from_slice(&bytes).map_err(|e| e.to_string())?;
            let current = self.manifest.as_ref().ok_or("Missing project session")?;
            if req.project_id != current.project_id
                || val["project_id"].as_str().is_some_and(|id| id != req.project_id)
            {
                return Err("Project identity changed".into());
            }
            if let Some(old) = val.get("workspace_revision") {
                if old["source_sha256"] != source_hash || old["geometry"] != design["geometry"] {
                    return Err("Workspace belongs to a different source or geometry".into());
                }
                if self.workspace_base.as_deref() != Some(req.base_sha256.as_str()) {
                    return Err("The session refers to a different revision. Reopen before saving.".into());
                }
                val["manifest_entries"] = json!(current.manifest_entries);
            }
            val
        };
        if !record.is_object() {
            return Err("Invalid project manifest".into());
        }
        let history = if branch && record["workspace_revision"].is_null() {
            // Keep the old brief, quotes, process groups and sign-off in their
            // original bytes. No old snapshot can certify a v3 mesh revision.
            let file = self.active_root.as_ref().unwrap().join("project.json");
            let bytes = fs::read(file).map_err(fs_error)?;
            if sha256_bytes(&bytes) != req.base_sha256 {
                return Err("Parent changed during migration".into());
            }
            let name = format!("01_brief/history/{}.json", req.base_sha256);
            record = json!({"schema_version":"3.0","template":"blank","manifest_entries":[],
                "migration":{"manifest":name,"sha256":req.base_sha256,"signoff_imported":false}});
            Some((name, bytes))
        } else {
            None
        };
        if branch {
            if let Some(rows) = record["manifest_entries"].as_array_mut() {
                rows.retain(|r| {
                    !r["path"].as_str().is_some_and(|p| {
                        Path::new(p).starts_with("04_ship") || managed_attachment(Path::new(p))
                    })
                });
            }
        }
        let stamp = now_utc_iso();
        let project_id = if create || branch {
            if branch {
                record["parent_project_id"] = json!(req.project_id);
                record["parent_revision"] = json!(req.base_sha256);
            }
            record["display_name"] = json!(stem);
            record["dir_name"] = json!(root.file_name().unwrap().to_string_lossy());
            record["name"] = json!(name.map(str::trim).filter(|s| !s.is_empty()).unwrap_or(stem));
            record["created_at_utc"] = json!(stamp);
            fresh_project_id(stem)
        } else {
            req.project_id
        };
        let (references, links) = inputs(&design["engineering"])?;
        let mut attachments = Vec::new();
        for asset in &references {
            attachments.extend(asset.archive_files()?);
        }
        for (id, link) in &links {
            if !design["engineering"]["part_states"]
                .as_array()
                .is_some_and(|parts| parts.iter().any(|p| p[0] == *id))
            {
                return Err(format!("Linked STEP member not in project: {id}"));
            }
            link.cached()?;
        }
        let stage = match design["stage"].as_str() {
            Some("Import") => "brief",
            Some("Allocate") => "explore",
            Some("Adapt") => "tune",
            Some("Ship") => "ship",
            _ => return Err("Unknown workspace stage".into()),
        };
        record["project_id"] = json!(project_id);
        let archive = if create || branch || record["source_archive"].is_null() {
            let set = solid_ingest::references::SourceSet::collect(
                Path::new(source),
                &Path::new("01_brief").join(&source_hash),
            )?;
            record["source_archive"] = json!({"path":set.source,"portable":true,"source_sha256":source_hash,
                "files":set.files.iter().map(|(rel,(_,sha))|json!({"path":rel,"sha256":sha})).collect::<Vec<_>>()});
            Some(set)
        } else {
            verify_archive(&root, &record["source_archive"], &source_hash)?;
            None
        };
        record["active_stage"] = json!(stage);
        record["zoom_target_id"] = design["selected_part"].clone();
        record["updated_at_utc"] = json!(stamp);
        record["updated_epoch_secs"] = json!(epoch_secs());
        record["workspace_revision"] = req.design.clone();
        // Reopening a portable document, checkpointing via MCP, or branching
        // after a relink can supply the previous project's internal copy.
        // Restore that model from the *recipient's* archive. Keep explicit
        // external CAD references visible for change detection.
        let resolved = fs::canonicalize(source).map_err(fs_error)?;
        let embedded = resolved
            .ancestors()
            .skip(1)
            .any(|p| p.extension().is_some_and(|ext| ext == "solidproj") && p.join("project.json").is_file());
        let hint = if embedded && record["source_archive"]["portable"] == true {
            record["source_archive"]["path"].clone()
        } else {
            json!(source)
        };
        record["source_path"] = hint.clone();
        record["workspace_revision"]["source_path"] = hint;
        record["signed_off"] = json!(false);
        record["delivery_stale"] = json!(true);
        record["dirty"] = json!(false);
        record["unsaved_summary"] = json!([]);
        if record["studio_state"].is_object() {
            let st = &mut record["studio_state"];
            st["batch_volume"] = json!(batch);
            st["active_stage"] = json!(stage);
            st["last_delivery"] = Value::Null;
            st["gates"] = json!([]);
        }
        if record["snapshot"].is_object() {
            record["snapshot"]["batch_volume"] = json!(batch);
        }
        // A serialized assembly belongs to another revision. Rebuild it from the
        // verified source plus the assignments in workspace_revision on next load.
        record["assembly_graph_relpath"] = Value::Null;
        let label = req
            .snapshot_label
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty());
        let snapshot = label.map(|name| {
            format!(
                "{}_{}.json",
                sanitize_project_stem(name),
                fresh_project_id("checkpoint")
            )
        });
        let checkpoint = if snapshot.is_some() {
            Some(serde_json::to_vec_pretty(&record).map_err(|e| e.to_string())?)
        } else {
            None
        };
        if let (Some(name), Some(file)) = (label, &snapshot) {
            if record["snapshots"].is_null() {
                record["snapshots"] = json!([]);
            }
            record["snapshots"]
                .as_array_mut()
                .ok_or("Invalid snapshot index")?
                .push(
                    json!({"id":file, "label":name,"file_name":file,"created_at":stamp,
                    "sha256":sha256_bytes(checkpoint.as_ref().unwrap()),"revision":design["revision"]}),
                );
        }
        let json = serde_json::to_string_pretty(&record).map_err(|e| e.to_string())?;
        let manifest = parse_and_migrate_manifest(&json, &root).map_err(|e| e.to_string())?;
        // Keep .solidproj invisible until every linked file and the receipt
        // have been checked. Existing saves still publish the manifest last.
        let write = |root: &Path| -> std::result::Result<(), String> {
            if branch {
                let active = self.active_root.as_deref().ok_or("Missing parent")?;
                copy_branch(active, root, Path::new(""))?;
            }
            if create || branch {
                for sub in [
                    "01_brief",
                    "02_explore",
                    "03_tune",
                    "03_adapt",
                    "04_ship",
                    "snapshots",
                    "agent_log",
                    ".trash",
                ] {
                    fs::create_dir_all(root.join(sub)).map_err(fs_error)?;
                }
            }
            if let Some((name, bytes)) = &history {
                let file = resolve_sandboxed_path(root, name)
                    .map_err(|e| e.to_string())?
                    .abs_path;
                if file.exists() {
                    if fs::read(&file).map_err(fs_error)? != *bytes {
                        return Err("Migration history conflict".into());
                    }
                } else {
                    fs::create_dir_all(file.parent().unwrap()).map_err(fs_error)?;
                    atomic_write_bytes(&file, bytes)?;
                }
            }
            if let Some(set) = &archive {
                archive_sources(set, root, &source_hash)?;
            }
            for (input, rel, digest) in &attachments {
                let file = resolve_sandboxed_path(root, &rel.to_string_lossy()).map_err(|e| e.to_string())?;
                solid_ingest::references::export_file(input, &file.abs_path, digest)?;
            }
            for link in links.values() {
                let file = resolve_sandboxed_path(root, &link.relative()?.to_string_lossy())
                    .map_err(|e| e.to_string())?;
                link.archive(&file.abs_path)?;
            }
            // The manifest is authoritative. The conventional tuning file is
            // a view for other tools and must have the same revision or be ignored.
            let pins = resolve_sandboxed_path(&root, "03_tune/spatial_pins.json")
                .map_err(|e| e.to_string())?
                .abs_path;
            let old = if pins.exists() {
                Some(fs::read(&pins).map_err(fs_error)?)
            } else {
                None
            };
            let sidecar = json!({"revision":design["revision"],"units":"mm",
                "geometry":design["geometry"],"spatial_pins":design["engineering"]["pins"]});
            let payload = serde_json::to_vec_pretty(&sidecar).map_err(|e| e.to_string())?;
            let mut written_snapshot = None;
            if let (Some(file), Some(contents)) = (snapshot, checkpoint) {
                let target =
                    resolve_sandboxed_path(root, &format!("snapshots/{file}")).map_err(|e| e.to_string())?;
                if fs::symlink_metadata(&target.abs_path).is_ok() {
                    return Err("Snapshot already exists".into());
                }
                atomic_write_bytes(&target.abs_path, &contents)?;
                written_snapshot = Some(target.abs_path);
            }
            if branch {
                checkpoint_inputs(
                    self.active_root.as_deref().ok_or("Missing parent")?,
                    root,
                    &record,
                )?;
            }
            if let Err(e) = atomic_write_bytes(&pins, &payload) {
                if let Some(p) = written_snapshot {
                    let _ = fs::remove_file(p);
                }
                return Err(e);
            }
            if let Err(e) = atomic_write_bytes(&root.join("project.json"), json.as_bytes()) {
                if let Some(p) = written_snapshot {
                    let _ = fs::remove_file(p);
                }
                if let Some(data) = old {
                    atomic_write_bytes(&pins, &data)?;
                } else {
                    fs::remove_file(&pins).map_err(fs_error)?;
                }
                return Err(e);
            }
            Ok(())
        };
        if create || branch {
            let stage = root.with_file_name(format!(
                ".stage-{}-{}",
                std::process::id(),
                fresh_project_id("project")
            ));
            fs::create_dir(&stage).map_err(fs_error)?;
            let published = write(&stage).and_then(|()| {
                // Reserve the target exclusively. On Unix an atomic directory
                // rename can replace our own empty reservation. A nonempty
                // target or a competing reservation always wins.
                #[cfg(unix)]
                fs::create_dir(&root).map_err(fs_error)?;
                if let Err(error) = fs::rename(&stage, &root) {
                    #[cfg(unix)]
                    let _ = fs::remove_dir(&root);
                    return Err(error.to_string());
                }
                Ok(())
            });
            if let Err(error) = published {
                let _ = fs::remove_dir_all(&stage);
                return Err(error);
            }
        } else {
            write(&root)?;
        }
        drop(base_lock);
        self.active_root = Some(root.clone());
        self.manifest = Some(manifest);
        self.active_assembly = None;
        self.workspace_base = Some(sha256_bytes(json.as_bytes()));
        self.incompatible_changes = false;
        Ok(json!({"saved":true, "project_path":root, "project_id":project_id,
            "manifest_sha256":sha256_bytes(json.as_bytes()), "revision":design["revision"],
            "batch_qty":batch, "operation":req.operation}))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn data(path: &Path) -> Value {
        serde_json::from_slice(&fs::read(path).unwrap()).unwrap()
    }

    #[test]
    fn standalone_and_studio_share_checkpoints_and_never_publish_an_outdated_base() {
        let root = std::env::temp_dir().join(fresh_project_id("workspace-check"));
        fs::create_dir(&root).unwrap();
        let source = root.join("Enclosure");
        fs::create_dir(&source).unwrap();
        fs::write(source.join("tray.stl"), b"first body").unwrap();
        fs::write(source.join("cap.STL"), b"second body").unwrap();
        fs::write(source.join("private.txt"), b"excluded").unwrap();
        let digest = solid_ingest::assembly::source_sha256(&source).unwrap();
        let design = json!({"schema":1,"geometry":sha256_bytes(b"geometry"),"source_path":source,
            "source_sha256":digest,"stl_unit_mm":10.0,"revision":sha256_bytes(b"revision"),
            "selected_part":"tray","stage":"Adapt","view":{"level":3,"anchor":"tray"},
            "engineering":{"intent":{"purpose":"sealed housing"},"batch_qty":12500,
                "part_states":[["tray","SlsMjf","Approved"],["cap","Fdm","Pending"]]}});
        let folder = root.join("one.solidproj");
        let mut mgr = ProjectManager::default();
        mgr.save_workspace(WorkspaceSave {
            path: folder.clone(),
            operation: "create".into(),
            project_id: String::new(),
            base_sha256: String::new(),
            design: design.clone(),
            snapshot_label: None,
        })
        .unwrap();
        let path = root.join("moved.solidproj");
        fs::rename(folder, &path).unwrap();
        fs::remove_dir_all(source).unwrap();
        let mut other = ProjectManager::default();
        let (loaded, _) = mgr.project_load(&path, false).unwrap();
        other.project_load(&path, false).unwrap();
        let status = other.project_status();
        assert_eq!(status.batch_volume, Some(12500));
        assert_eq!(status.active_stage, Some(Stage::Tune));
        assert_eq!(status.zoom_level, Some(ZoomLevel::L3Part));
        assert_eq!(status.unit_tco_cny, None);
        assert_eq!(loaded.studio_state.brief.intent_text, "sealed housing");
        assert_eq!(loaded.studio_state.brief.constraints.servo_model, "");
        assert_eq!(loaded.studio_state.bom.batch_volume, 12500);
        assert!(!loaded.studio_state.baseline_physics.deflection_pass);
        let idx = path.join("project.json");
        let archive = path.join(data(&idx)["source_archive"]["path"].as_str().unwrap());
        assert_eq!(solid_ingest::assembly::source_sha256(&archive).unwrap(), digest);
        assert!(!archive.join("private.txt").exists());
        mgr.fs_write("01_brief/customer/project.json", "{}", None)
            .unwrap();
        mgr.project_save(Some("From MCP")).unwrap();
        let saved = data(&idx);
        assert_eq!(saved["workspace_revision"]["engineering"], design["engineering"]);
        assert_eq!(saved["source_path"], saved["source_archive"]["path"]);
        assert_eq!(saved["workspace_revision"]["source_path"], saved["source_path"]);
        assert_eq!(
            saved["manifest_entries"][0]["path"],
            "01_brief/customer/project.json"
        );
        let (owner, base) = (&saved["project_id"], sha256_bytes(&fs::read(&idx).unwrap()));
        assert!(other.project_save(Some("stale")).is_err());
        assert_eq!(saved, data(&idx));
        let branch = root.join("two.solidproj");
        fs::write(path.join("04_ship/previous.zip"), b"old order").unwrap();
        mgr.project_save_as(&branch, "Launch plan").unwrap();
        let doc = data(&branch.join("project.json"));
        assert_eq!(doc["name"], "Launch plan");
        assert_eq!(
            doc["workspace_revision"]["source_path"],
            doc["source_archive"]["path"]
        );
        assert!(!Path::new(doc["source_path"].as_str().unwrap()).is_absolute());
        assert_eq!(doc["parent_project_id"], *owner);
        assert_eq!(doc["parent_revision"], base);
        assert_ne!(doc["project_id"], *owner);
        assert!(branch.join("01_brief/customer/project.json").is_file());
        assert!(!branch.join("04_ship/previous.zip").exists());
        assert!(!branch.join("04_ship/signoff_8gates.json").exists());
        let row = &doc["snapshots"][0];
        let file = branch.join("snapshots").join(row["file_name"].as_str().unwrap());
        assert_eq!(row["sha256"], sha256_bytes(&fs::read(&file).unwrap()));
        assert_eq!(row["revision"], design["revision"]);
        let mut wrong = design.clone();
        wrong["source_path"] = json!(archive);
        wrong["geometry"] = json!(sha256_bytes(b"different"));
        assert!(mgr
            .save_workspace(WorkspaceSave {
                path: branch.clone(),
                operation: "save".into(),
                project_id: doc["project_id"].as_str().unwrap().into(),
                base_sha256: mgr.workspace_base.clone().unwrap(),
                design: wrong,
                snapshot_label: None
            })
            .is_err());
        assert_eq!(doc, data(&branch.join("project.json")));
        fs::write(file, b"incomplete").unwrap();
        let third = root.join("third.solidproj");
        assert!(mgr.project_save_as(&third, "Broken checkpoint").is_err());
        assert!(!third.exists());
        assert_eq!(mgr.active_root().unwrap(), branch.canonicalize().unwrap());
        fs::remove_dir_all(root).unwrap();
    }
}
