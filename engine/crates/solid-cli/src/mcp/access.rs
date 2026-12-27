//! MCP file authority comes from the launcher, never a JSON-RPC argument.
//! Paths are checked before the dispatcher reads a header, hashes an input,
//! opens a project or starts an exporter.
use serde_json::Value;
use solid_domain::storage::{check_tree, checked_child, DocumentScope};
use std::path::{Component, Path, PathBuf};

struct Access {
    roots: Vec<PathBuf>,
    document: DocumentScope,
}

#[derive(Clone, Copy, PartialEq)]
enum Use {
    Read,
    Output,
    Project,
}

impl Access {
    fn configured() -> Result<Self, String> {
        let home = solid_domain::resolve_solidworks_home();
        let mut roots = Vec::new();
        if let Some(workspace) =
            std::env::var_os("SOLID_WORKSPACE").or_else(|| std::env::var_os("SOLIDWORKS_HOME"))
        {
            roots.push(PathBuf::from(workspace));
        } else {
            // Do not grant access to a source checkout or a host home directory.
            for name in ["out", "projects", "refs"] {
                roots.push(home.join(name));
            }
        }
        if let Some(extra) = std::env::var_os("SOLID_MCP_ROOTS") {
            roots.extend(std::env::split_paths(&extra));
        }
        roots.retain(|root| root.is_absolute() && root.parent().is_some());
        let document = if let Some(file) = std::env::var_os("SOLID_MCP_DOCUMENT") {
            let bytes = std::fs::read(file).map_err(|e| e.to_string())?;
            serde_json::from_slice(&bytes).map_err(|e| e.to_string())?
        } else {
            DocumentScope::default()
        };
        Ok(Self { roots, document })
    }

    fn check(&self, path: &Path, usage: Use) -> Result<(), String> {
        if !path.is_absolute() || path.components().any(|p| matches!(p, Component::ParentDir)) {
            return Err("Use an absolute path within the configured workspace".into());
        }
        if usage == Use::Read && self.document.source.as_deref() == Some(path) {
            let parent = path.parent().ok_or("Missing model directory")?;
            checked_child(
                parent,
                path.strip_prefix(parent).map_err(|e| e.to_string())?,
            )?;
            return Ok(());
        }
        if usage == Use::Project
            && self.document.destination.as_deref() == Some(path)
            && path
                .extension()
                .is_some_and(|s| s.eq_ignore_ascii_case("solidproj"))
            && !path.exists()
        {
            return Ok(());
        }
        if let Some(project) = self.document.project.as_deref() {
            if path == project && usage == Use::Project {
                return check_tree(project);
            }
            if let Ok(rel) = path.strip_prefix(project) {
                if usage == Use::Read || (usage == Use::Output && rel.starts_with("04_ship")) {
                    checked_child(project, rel)?;
                    return Ok(());
                }
            }
        }
        for root in &self.roots {
            let Ok(rel) = path.strip_prefix(root) else {
                continue;
            };
            if rel.as_os_str().is_empty() && usage == Use::Output {
                return Err("Use a dedicated output inside the workspace".into());
            }
            checked_child(root, rel)?;
            // Generated files cannot be used to mutate a project's controls.
            // Studio exports only into the project's release area.
            if usage != Use::Read {
                let mut dir = root.to_owned();
                for child in rel.iter() {
                    if dir
                        .extension()
                        .is_some_and(|s| s.eq_ignore_ascii_case("solidproj"))
                        || dir.join("project.json").is_file()
                    {
                        if usage == Use::Output && child == "04_ship" {
                            break;
                        }
                        return Err("Use project tools for files inside a project".into());
                    }
                    dir.push(child);
                }
            }
            if usage == Use::Output && path.is_dir() {
                check_tree(path)?;
            }
            return Ok(());
        }
        Err("Path is outside the configured workspace".into())
    }

    fn model(&self, path: &Path) -> Result<(), String> {
        self.check(path, Use::Read)?;
        if path.is_dir() {
            for file in solid_ingest::assembly::stl_files(path).map_err(|e| e.to_string())? {
                checked_child(path, file.strip_prefix(path).map_err(|e| e.to_string())?)?;
            }
        } else if path
            .extension()
            .is_some_and(|s| s.eq_ignore_ascii_case("urdf"))
            && path.is_file()
        {
            for (_, asset) in
                solid_ingest::assembly::referenced_files(path).map_err(|e| e.to_string())?
            {
                let asset = asset.canonicalize().map_err(|e| e.to_string())?;
                if self.document.source.as_deref() == Some(path)
                    && path.parent().is_some_and(|d| asset.starts_with(d))
                {
                    continue;
                }
                self.check(&asset, Use::Read)?;
            }
        }
        Ok(())
    }

    fn graph(&self, path: &Path) -> Result<(), String> {
        self.check(path, Use::Read)?;
        let file = std::fs::File::open(path).map_err(|e| e.to_string())?;
        use std::io::Read;
        let graph: solid_domain::AssemblyGraph =
            serde_json::from_reader(file.take(64 * 1024 * 1024))
                .map_err(|e| format!("Cannot read assembly graph: {e}"))?;
        self.model(Path::new(&graph.source_path))?;
        for p in graph.parts {
            self.check(Path::new(&p.meshbin_path), Use::Read)?;
            self.check(Path::new(&p.source_mesh_path), Use::Read)?;
        }
        Ok(())
    }

    fn validate(&self, name: &str, args: &Value) -> Result<(), String> {
        let path = |value: &Value| -> Result<PathBuf, String> {
            value
                .as_str()
                .filter(|s| !s.trim().is_empty())
                .map(PathBuf::from)
                .ok_or_else(|| "Missing or invalid path".to_string())
        };
        let obj = args
            .as_object()
            .ok_or("Expected an object of tool arguments")?;
        for (key, value) in obj {
            if value.is_null() {
                continue;
            }
            match key.as_str() {
                "out_dir" | "output_dir" | "openfoam_out_dir" | "output_step_path"
                | "output_stl" | "sync_urdf_path" | "out_pdf_path" | "out_sld_path"
                | "jobs_db_path" => self.check(&path(value)?, Use::Output)?,
                "project_path" | "root_dir" | "dest_path" | "projects_root" | "project_dir" => {
                    let p = path(value)?;
                    self.check(&p, Use::Project)?;
                    if key == "project_dir" && name != "project_lifecycle_op" && p.is_dir() {
                        check_tree(&p)?;
                        let graph = p.join("01_brief/assembly_graph.json");
                        if graph.is_file() {
                            self.graph(&graph)?;
                        }
                    }
                }
                "path" | "source_path" | "assembly_path" | "input_path" => {
                    let p = path(value)?;
                    if name == "project_lifecycle_op"
                        && args["action"]
                            .as_str()
                            .is_some_and(|s| s.trim().eq_ignore_ascii_case("save_as"))
                    {
                        self.check(&p, Use::Project)?;
                    } else {
                        self.model(&p)?;
                    }
                }
                "reference_paths" => {
                    for item in value.as_array().ok_or("Expected reference paths")? {
                        self.model(&path(item)?)?;
                    }
                }
                "assembly_json_path" => self.graph(&path(value)?)?,
                "file_path" | "manifest_path" | "plate_job_path" | "mesh_path" | "stl_path"
                | "step_path" | "source_abs_path" | "recording_path" | "factory_pptx"
                | "tool_step" | "adora_dir" | "so102_dir" => {
                    let p = path(value)?;
                    self.check(&p, Use::Read)?;
                    if p.is_dir() {
                        check_tree(&p)?;
                    }
                }
                "workspace" if name == "project_save" => {
                    self.check(&path(&value["path"])?, Use::Project)?;
                    self.model(&path(&value["design"]["source_path"])?)?;
                }
                "params" if value.get("output_stl").is_some() => {
                    self.check(&path(&value["output_stl"])?, Use::Output)?
                }
                // These go through ProjectManager's stricter relative resolver.
                "rel_dir" | "rel_path" | "rel_subpath" | "src_rel_path" | "dst_rel_path" => {}
                k if k.ends_with("_path") || k.ends_with("_dir") || k.ends_with("_root") => {
                    return Err(format!("Unrecognized path argument {k}"))
                }
                _ => {}
            }
        }
        Ok(())
    }
}

pub(super) fn validate(name: &str, args: &Value) -> Result<(), String> {
    Access::configured()?.validate(name, args)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    #[test]
    fn output_input_and_nested_arguments_share_one_workspace_policy() {
        let root = std::env::temp_dir().join(format!("access-{}", std::process::id()));
        std::fs::create_dir_all(&root).unwrap();
        let policy = Access {
            roots: vec![root.clone()],
            document: DocumentScope::default(),
        };
        let other = root.with_file_name("different-workspace");
        for key in [
            "output_dir",
            "out_dir",
            "sync_urdf_path",
            "jobs_db_path",
            "source_abs_path",
            "input_path",
            "project_dir",
            "root_dir",
            "out_pdf_path",
            "out_sld_path",
            "recording_path",
            "tool_step",
            "factory_pptx",
            "output_step_path",
            "project_path",
            "mesh_path",
            "dest_path",
        ] {
            assert!(
                policy.validate("test", &json!({(key):other})).is_err(),
                "{key}"
            );
        }
        assert!(policy.validate("project_save",&json!({"workspace":{"path":root.join("a.solidproj"),"design":{"source_path":other}}})).is_err());
        assert!(policy
            .validate("edit", &json!({"params":{"output_stl":other}}))
            .is_err());
        assert!(policy
            .validate("test", &json!({"out_dir":root.join("new/part")}))
            .is_ok());
        assert!(policy
            .validate(
                "test",
                &json!({"jobs_db_path":root.join("a.SOLIDPROJ/PROJECT.JSON")})
            )
            .is_err());
        assert!(policy
            .validate("test", &json!({"out_dir":root.join("../other")}))
            .is_err());
        std::fs::remove_dir_all(root).unwrap();
    }
}
