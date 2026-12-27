use super::*;

use solid_project::workspace::WorkspaceSave;

#[derive(Deserialize)]
struct Create<'a> {
    name: &'a str,
    root_dir: Option<PathBuf>,
    template: Option<&'a str>,
    #[serde(default)]
    force_discard_dirty: bool,
}
#[derive(Deserialize)]
struct Load {
    project_path: PathBuf,
    #[serde(default)]
    force_discard_dirty: bool,
}
#[derive(Deserialize)]
struct Save<'a> {
    workspace: Option<WorkspaceSave>,
    snapshot_label: Option<&'a str>,
}
#[derive(Deserialize)]
struct Branch<'a> {
    dest_path: PathBuf,
    new_name: &'a str,
}
#[derive(Deserialize, Default)]
#[serde(default)]
struct Close {
    save_before_close: bool,
    force_discard: bool,
}
#[derive(Deserialize, Default)]
#[serde(default)]
struct Status {
    include_workspace_list: bool,
    projects_root: Option<PathBuf>,
}
#[derive(Deserialize)]
struct List<'a> {
    stage: Option<&'a str>,
    rel_dir: Option<&'a str>,
}
#[derive(Deserialize)]
struct Read<'a> {
    rel_path: &'a str,
    max_bytes: Option<usize>,
}
#[derive(Deserialize)]
struct Write<'a> {
    rel_path: &'a str,
    content: &'a str,
    stage: Option<&'a str>,
}
#[derive(Deserialize)]
struct ImportAsset<'a> {
    source_abs_path: PathBuf,
    stage: &'a str,
    copy_mode: Option<&'a str>,
    rel_subpath: Option<&'a str>,
}
#[derive(Deserialize)]
struct MoveOrCopy<'a> {
    src_rel_path: &'a str,
    dst_rel_path: &'a str,
    mode: Option<&'a str>,
}
#[derive(Deserialize)]
struct Delete<'a> {
    rel_path: &'a str,
    #[serde(default)]
    restore_from_trash: bool,
}

impl McpServer {
    pub(super) fn project_new(&mut self, args: &Value) -> Result<Value, ToolError> {
        let req: Create = input(args)?;
        let root = req.root_dir.unwrap_or_else(default_projects_root);
        let manifest = self.session.project_new(
            req.name,
            &root,
            req.template.unwrap_or("adora_nano"),
            req.force_discard_dirty,
        )?;
        Ok(json!({
            "project": manifest,
            "status": self.session.project_status(),
        }))
    }

    pub(super) fn project_load(&mut self, args: &Value) -> Result<Value, ToolError> {
        let req: Load = input(args)?;
        let (manifest, integrity) = self
            .session
            .project_load(&req.project_path, req.force_discard_dirty)?;
        Ok(json!({
            "project": manifest,
            "integrity": integrity,
            "status": self.session.project_status(),
        }))
    }

    pub(super) fn project_save(&mut self, args: &Value) -> Result<Value, ToolError> {
        let req: Save = input(args)?;
        if let Some(request) = req.workspace {
            if req.snapshot_label.is_some() {
                return Err("Supply either a workspace or a snapshot label".into());
            }
            let mut receipt = self.session.projects.save_workspace(request)?;
            if let Some(manifest) = self.session.projects.manifest.clone() {
                self.session.sync_session_from_manifest(&manifest);
                self.session.is_blank_project = true;
            }
            receipt["active_project_id"] = json!(self.session.project_status().project_id);
            return Ok(receipt);
        }
        if args.get("workspace").is_some() {
            return Err("Invalid workspace".into());
        }
        let manifest = self.session.project_save(req.snapshot_label)?;
        Ok(json!({
            "project": manifest,
            "status": self.session.project_status(),
        }))
    }

    pub(super) fn project_save_as(&mut self, args: &Value) -> Result<Value, ToolError> {
        let req: Branch = input(args)?;
        let manifest = self.session.project_save_as(&req.dest_path, req.new_name)?;
        Ok(json!({
            "project": manifest,
            "status": self.session.project_status(),
        }))
    }

    pub(super) fn project_close(&mut self, args: &Value) -> Result<Value, ToolError> {
        let req: Close = input(args)?;
        let report = self
            .session
            .project_close(req.save_before_close, req.force_discard)?;
        Ok(json!({
            "closed": report,
        }))
    }

    pub(super) fn project_status(&mut self, args: &Value) -> Result<Value, ToolError> {
        let st = self.session.project_status();
        let req: Status = input(args)?;
        if req.include_workspace_list {
            let root = req.projects_root.unwrap_or_else(default_projects_root);
            let cards = list_projects_in_workspace(&root);
            Ok(json!({
                "status": st,
                "workspace_projects": cards,
            }))
        } else {
            Ok(json!({
                "status": st,
            }))
        }
    }

    pub(super) fn fs_list(&mut self, args: &Value) -> Result<Value, ToolError> {
        let List { stage, rel_dir } = input(args)?;
        let stage = stage.unwrap_or("all");
        let entries = self.session.fs_list(stage, rel_dir)?;
        Ok(json!({
            "stage": stage,
            "count": entries.len(),
            "entries": entries,
        }))
    }

    pub(super) fn fs_read(&mut self, args: &Value) -> Result<Value, ToolError> {
        let Read {
            rel_path,
            max_bytes,
        } = input(args)?;
        if max_bytes.is_some_and(|v| v < 64) {
            return Err("Expected max_bytes of at least 64".into());
        }
        let res = self.session.fs_read(rel_path, max_bytes)?;
        Ok(json!({
            "file": res,
        }))
    }

    pub(super) fn fs_write(&mut self, args: &Value) -> Result<Value, ToolError> {
        let Write {
            rel_path,
            content,
            stage,
        } = input(args)?;
        let entry = self.session.fs_write(rel_path, content, stage)?;
        Ok(json!({
            "entry": entry,
            "status": self.session.project_status(),
        }))
    }

    pub(super) fn fs_import_asset(&mut self, args: &Value) -> Result<Value, ToolError> {
        let ImportAsset {
            source_abs_path,
            stage,
            copy_mode,
            rel_subpath,
        } = input(args)?;
        let copy_mode = copy_mode.unwrap_or("copy");
        if !matches!(copy_mode, "copy" | "link") {
            return Err("Expected import mode copy or link".into());
        }
        let entry = self.session.fs_import_asset(
            &source_abs_path,
            stage,
            copy_mode,
            rel_subpath,
            None,
            None,
        )?;
        Ok(json!({
            "entry": entry,
            "status": self.session.project_status(),
        }))
    }

    pub(super) fn fs_move_or_copy(&mut self, args: &Value) -> Result<Value, ToolError> {
        let req: MoveOrCopy = input(args)?;
        let mode = req.mode.unwrap_or("copy");
        if !matches!(mode, "copy" | "move") {
            return Err("Expected move or copy".into());
        }
        let entry = self
            .session
            .fs_move_or_copy(req.src_rel_path, req.dst_rel_path, mode)?;
        Ok(json!({
            "entry": entry,
            "status": self.session.project_status(),
        }))
    }

    pub(super) fn fs_delete(&mut self, args: &Value) -> Result<Value, ToolError> {
        let req: Delete = input(args)?;
        let res = self
            .session
            .fs_delete(req.rel_path, req.restore_from_trash)?;
        Ok(json!({
            "result": res,
            "status": self.session.project_status(),
        }))
    }
}
