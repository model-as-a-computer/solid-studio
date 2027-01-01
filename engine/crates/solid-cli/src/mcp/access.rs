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
    Release,
    Project,
}

fn release_target(rel: &Path) -> bool {
    // A publication gets a new directory. Never grant generic writes to
    // project metadata, an issued package or the release root itself.
    let Ok(tail) = rel.strip_prefix("04_ship") else {
        return false;
    };
    let names = tail.iter().filter_map(|p| p.to_str()).collect::<Vec<_>>();
    matches!(&names[..], [stage, "files"] if stage.starts_with(".stage-"))
}

fn read_json<T: serde::de::DeserializeOwned>(file: &Path) -> Result<T, String> {
    use std::io::Read;
    const LIMIT: u64 = 64 * 1024 * 1024;
    let mut contents = Vec::new();
    std::fs::File::open(file)
        .map_err(|e| e.to_string())?
        .take(LIMIT + 1)
        .read_to_end(&mut contents)
        .map_err(|e| e.to_string())?;
    if contents.len() as u64 > LIMIT {
        return Err("Project metadata exceeds 64 MiB".into());
    }
    serde_json::from_slice(&contents).map_err(|e| format!("Invalid project metadata: {e}"))
}

impl Access {
    fn configured() -> Result<Self, String> {
        let home = solid_domain::resolve_solidworks_home();
        let mut roots = Vec::new();
        if let Some(workspace) =
            std::env::var_os("SOLID_WORKSPACE").or_else(|| std::env::var_os("SOLIDWORKS_HOME"))
        {
            let root = PathBuf::from(workspace);
            if !root.is_absolute() || root.parent().is_none() || root != home {
                return Err("Configure an existing, absolute workspace directory".into());
            }
            solid_domain::storage::check_directory(&root)?;
            roots.push(root);
        } else {
            // Do not grant access to a source checkout or a host home directory.
            for name in ["out", "projects", "refs"] {
                roots.push(home.join(name));
            }
        }
        if let Some(extra) = std::env::var_os("SOLID_MCP_ROOTS") {
            roots.extend(std::env::split_paths(&extra));
        }
        if roots.iter().any(|root| {
            !root.is_absolute()
                || root.parent().is_none()
                || root.components().any(|c| matches!(c, Component::ParentDir))
        }) {
            return Err("Invalid MCP root".into());
        }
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
            let parent = path.parent().ok_or("Missing project directory")?;
            checked_child(
                parent,
                path.strip_prefix(parent).map_err(|e| e.to_string())?,
            )?;
            return Ok(());
        }
        if let Some(project) = self.document.project.as_deref() {
            if path == project && usage == Use::Project {
                return check_tree(project);
            }
            if let Ok(rel) = path.strip_prefix(project) {
                if usage == Use::Read || (usage == Use::Release && release_target(rel)) {
                    checked_child(project, rel)?;
                    if usage == Use::Release && path.is_dir() {
                        check_tree(path)?;
                    }
                    return Ok(());
                }
            }
        }
        for root in &self.roots {
            let Ok(rel) = path.strip_prefix(root) else {
                continue;
            };
            if rel.as_os_str().is_empty() && matches!(usage, Use::Output | Use::Release) {
                return Err("Use a dedicated output inside the workspace".into());
            }
            if !root.exists()
                && root
                    .parent()
                    .is_some_and(|p| p == solid_domain::resolve_solidworks_home())
            {
                let parent = root.parent().ok_or("Missing parent directory")?;
                checked_child(
                    parent,
                    path.strip_prefix(parent).map_err(|e| e.to_string())?,
                )?;
            } else {
                checked_child(root, rel)?;
            }
            if usage != Use::Read {
                for dir in path.ancestors().take_while(|d| d.starts_with(root)) {
                    if dir
                        .extension()
                        .is_some_and(|s| s.eq_ignore_ascii_case("solidproj"))
                        || dir.join("project.json").is_file()
                    {
                        if (dir == path && usage == Use::Project)
                            || (usage == Use::Release
                                && path.strip_prefix(dir).is_ok_and(release_target))
                        {
                            continue;
                        }
                        return Err("Use project tools for files inside a project".into());
                    }
                }
            }
            if matches!(usage, Use::Output | Use::Release) && path.is_dir() {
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
            .is_some_and(|s| s.eq_ignore_ascii_case("urdf") || s.eq_ignore_ascii_case("xml"))
            && path.is_file()
        {
            for (_, asset) in
                solid_ingest::assembly::referenced_files(path).map_err(|e| e.to_string())?
            {
                // Check the resolved filename before canonicalization too so a
                // symlink cannot silently change which grant owns the read.
                if self.document.source.as_deref() == Some(path) {
                    if let Some(dir) = path.parent() {
                        if let Ok(rel) = asset.strip_prefix(dir) {
                            checked_child(dir, rel)?;
                            continue;
                        }
                        // Standard ROS package layout: `<pkg>/urdf/robot.urdf` referencing
                        // sibling `<pkg>/meshes/...` or `<pkg>/assets/...`.
                        let is_urdf_subdir = dir.file_name().is_some_and(|n| {
                            n.eq_ignore_ascii_case("urdf") || n.eq_ignore_ascii_case("xacro")
                        });
                        if is_urdf_subdir {
                            if let Some(pkg) = dir.parent() {
                                if let Ok(rel) = asset.strip_prefix(pkg) {
                                    let first = rel.components().next();
                                    let in_asset_dir = matches!(
                                        first,
                                        Some(Component::Normal(name))
                                            if name.eq_ignore_ascii_case("meshes")
                                                || name.eq_ignore_ascii_case("assets")
                                    );
                                    if in_asset_dir {
                                        checked_child(pkg, rel)?;
                                        continue;
                                    }
                                }
                            }
                        }
                    }
                }
                self.check(&asset, Use::Read)?;
            }
        }
        Ok(())
    }

    fn graph(&self, path: &Path, embedded: Option<&Path>) -> Result<(), String> {
        if embedded.is_none() {
            self.check(path, Use::Read)?;
        }
        let mut graph: solid_domain::AssemblyGraph = read_json(path)?;
        if let Some(project) = embedded {
            // ProjectManager supplies the embedded mesh paths itself.
            self.model(&solid_ingest::assembly::resolve_project_source(project, &graph)?)?;
        } else {
            if let Some(project) = solid_ingest::assembly::project_graph_root(path) {
                solid_ingest::assembly::resolve_graph_paths(project, &mut graph)?;
            }
            self.model(Path::new(&graph.source_path))?;
        }
        let mut parts = std::collections::HashSet::new();
        let mut units = std::collections::HashSet::new();
        let valid = |id: &str| {
            !id.trim().is_empty()
                && !matches!(id, "." | "..")
                && !id.contains(['/', '\\', ':'])
                && !id.chars().any(char::is_control)
        };
        for u in graph.units {
            if !valid(&u.unit_id) || !units.insert(u.unit_id) {
                return Err("Invalid or duplicate manufacturing unit".into());
            }
        }
        for p in graph.parts {
            if !valid(&p.part_id) || !parts.insert(p.part_id) || !units.contains(&p.unit_id) {
                return Err("Invalid part or manufacturing unit".into());
            }
            if embedded.is_none() {
                self.check(Path::new(&p.meshbin_path), Use::Read)?;
                self.check(Path::new(&p.source_mesh_path), Use::Read)?;
            }
        }
        Ok(())
    }

    fn restored_project(&self, dir: &Path) -> Result<(), String> {
        check_tree(dir)?;
        let record: Value = read_json(&dir.join("project.json"))?;
        if record.get("workspace_revision").is_none() {
            let rel = record["assembly_graph_relpath"]
                .as_str()
                .unwrap_or("01_brief/assembly_graph.json");
            let graph = solid_project::sandbox::resolve_sandboxed_path(dir, rel)?.abs_path;
            // ProjectManager replaces all mesh filenames with local embedded
            // paths. The original assembly source can still be read on export.
            if graph.is_file() {
                self.graph(&graph, Some(dir))?;
            }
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
        if name == "project_lifecycle_op"
            && args["action"]
                .as_str()
                .is_some_and(|v| v.trim().eq_ignore_ascii_case("save_as"))
        {
            let source = path(args.get("source_path").unwrap_or(&args["project_dir"]))?;
            if args["project_dir"]
                .as_str()
                .is_none_or(|p| Path::new(p) == source)
            {
                let parent = source.parent().ok_or("Missing destination directory")?;
                let slug = solid_project::lifecycle_op::sanitize_project_slug(
                    args["project_name"].as_str().ok_or("Missing branch name")?,
                );
                self.check(&parent.join(format!("{slug}.solidproj")), Use::Project)?;
            }
        }
        let obj = args
            .as_object()
            .ok_or("Expected an object of tool arguments")?;
        for (key, value) in obj {
            if value.is_null() {
                continue;
            }
            match key.as_str() {
                "output_dir" if name == "deliver_export_pack" => {
                    let dir = path(value)?;
                    self.check(&dir, Use::Output)?;
                    self.check(&dir.with_extension("zip"), Use::Output)?;
                    self.check(&dir.with_extension("zip.sha256"), Use::Output)?;
                }
                "out_dir" if name == "export_process_deliverables" => {
                    self.check(&path(value)?, Use::Release)?;
                }
                "out_dir" | "output_dir" | "openfoam_out_dir" | "output_step_path"
                | "output_stl" | "sync_urdf_path" | "out_pdf_path" | "out_sld_path"
                | "jobs_db_path" => self.check(&path(value)?, Use::Output)?,
                "project_path" | "root_dir" | "dest_path" | "projects_root" | "project_dir" => {
                    let p = path(value)?;
                    self.check(&p, Use::Project)?;
                    if key == "project_path" && name == "project_load" {
                        self.restored_project(&p)?;
                    } else if key == "project_dir" && name != "project_lifecycle_op" && p.is_dir() {
                        check_tree(&p)?;
                        let graph = p.join("01_brief/assembly_graph.json");
                        if graph.is_file() {
                            self.graph(&graph, None)?;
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
                        self.restored_project(&p)?;
                    } else {
                        self.model(&p)?;
                    }
                }
                "reference_paths" => {
                    for item in value.as_array().ok_or("Expected reference paths")? {
                        self.model(&path(item)?)?;
                    }
                }
                "assembly_json_path" => self.graph(&path(value)?, None)?,
                "file_path" | "manifest_path" | "endpoint_path" | "plate_job_path" | "mesh_path" | "stl_path"
                | "step_path" | "source_abs_path" | "recording_path" | "factory_pptx"
                | "tool_step" | "adora_dir" | "so102_dir" => {
                    let p = path(value)?;
                    self.check(&p, Use::Read)?;
                    if p.is_dir() {
                        check_tree(&p)?;
                    }
                }
                "studio_mesh_overrides" => {
                    for v in value
                        .as_object()
                        .ok_or("Expected studio_mesh_overrides object")?
                        .values()
                    {
                        self.check(&path(v)?, Use::Read)?;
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
    let policy = Access::configured()?;
    policy.validate(name, args)?;
    let home = solid_domain::resolve_solidworks_home();
    if (name == "project_new" && args["root_dir"].is_null())
        || (name == "project_status"
            && args["include_workspace_list"].as_bool() == Some(true)
            && args["projects_root"].is_null())
        || (name == "project_lifecycle_op"
            && args["project_dir"].is_null()
            && args["action"].as_str().is_some_and(|s| {
                matches!(s.trim().to_ascii_lowercase().as_str(), "create" | "list")
            }))
    {
        policy.check(&home.join("projects"), Use::Project)?;
    }
    // Validate caches and default paths too. A caller omitting a directory
    // receives the same protection as one supplying it explicitly.
    let default = match name {
        "brief_ingest" => Some(("brief_cache", "")),
        "cad_import_step" | "moldflow_verify_3d_batch" => Some(("step_cache", "out_dir")),
        "cad_load_assembly" => Some(("assembly_v2", "out_dir")),
        "occt_apply_dfm_edit" => Some(("dfm_exports", "output_step_path")),
        "mold_simulate_dfm_morph" | "cad_apply_dfm_brep" => Some(("dfm_exports", "out_dir")),
        "mold_simulate_warpage_fea"
        | "mold_simulate_packing_cooling"
        | "moldflow_solve_native_3d" => Some(("moldflow_3d", "out_dir")),
        "fea_analyze_load" => Some(("fea_3d", "out_dir")),
        "fab_slice_beads" => Some(("fab_beads", "out_dir")),
        "printer_slice_plate" => Some(("print_bay", "out_dir")),
        "printer_dispatch_job" => Some(("print_bay", "jobs_db_path")),
        "deliver_by_atomic_units" => Some(("units", "out_dir")),
        "export_process_deliverables" => Some(("deliverables", "out_dir")),
        "drawing_export_iso_2d_pdf" => Some(("drawings", "out_pdf_path")),
        "drawing_gdt_and_interop_export" => Some(("kernels", "out_dir")),
        _ => None,
    };
    if let Some((dir, key)) = default {
        if key.is_empty() || args[key].is_null() {
            policy.check(&home.join("out").join(dir), Use::Output)?;
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    #[test]
    fn assembly_dependencies_and_restored_graphs_use_the_same_grant() {
        let scratch = crate::study_files::StudyFiles::new().unwrap();
        let root = scratch.path().join("selected");
        std::fs::create_dir(&root).unwrap();
        let policy = Access {
            roots: vec![root.clone()],
            document: DocumentScope::default(),
        };
        let asset = scratch.path().join("other.stl");
        std::fs::write(&asset, "dummy").unwrap();
        let model = root.join("model.XML");
        std::fs::write(
            &model,
            format!(
                r#"<robot name="r"><link name="A"><visual><geometry>
            <mesh filename="{}"/></geometry></visual></link></robot>"#,
                asset.display()
            ),
        )
        .unwrap();
        assert!(policy.model(&model).is_err());
        std::fs::write(
            &model,
            r#"<robot name="r"><link name="A"><visual><geometry>
            <box size="0.01 0.02 0.03"/></geometry></visual></link></robot>"#,
        )
        .unwrap();
        policy.model(&model).unwrap();
        let mut asm =
            solid_ingest::assembly::load_universal_assembly(&model, 1, &root.join("cache"), None)
                .unwrap();
        policy.graph(&asm.assembly_json_path, None).unwrap();
        let project = root.join("saved.solidproj");
        std::fs::create_dir(&project).unwrap();
        std::fs::write(
            project.join("project.json"),
            r#"{"assembly_graph_relpath":"persisted.json"}"#,
        )
        .unwrap();
        let graph = project.join("persisted.json");
        std::fs::copy(&asm.assembly_json_path, &graph).unwrap();
        let call = || policy.validate("project_load", &json!({"project_path":project}));
        call().unwrap();
        asm.assembly.source_path = asset.to_string_lossy().into_owned();
        std::fs::write(&graph, serde_json::to_vec(&asm.assembly).unwrap()).unwrap();
        assert!(call().is_err());

        // ROS standard `<pkg>/urdf/robot.urdf` -> `../meshes/base.stl` is allowed for an opened
        // document source, while `../secrets/base.stl` remains blocked!
        let pkg = scratch.path().join("ros_pkg");
        std::fs::create_dir_all(pkg.join("urdf")).unwrap();
        std::fs::create_dir_all(pkg.join("meshes")).unwrap();
        std::fs::create_dir_all(pkg.join("secrets")).unwrap();
        std::fs::write(pkg.join("meshes/base.stl"), "dummy").unwrap();
        std::fs::write(pkg.join("secrets/leak.stl"), "dummy").unwrap();
        let ros_urdf = pkg.join("urdf/bot.urdf");
        std::fs::write(
            &ros_urdf,
            r#"<robot name="r"><link name="A"><visual><geometry><mesh filename="../meshes/base.stl"/></geometry></visual></link></robot>"#,
        )
        .unwrap();
        let doc_policy = Access {
            roots: vec![root.clone()],
            document: DocumentScope {
                source: Some(ros_urdf.clone()),
                ..DocumentScope::default()
            },
        };
        doc_policy.model(&ros_urdf).unwrap();
        std::fs::write(
            &ros_urdf,
            r#"<robot name="r"><link name="A"><visual><geometry><mesh filename="../secrets/leak.stl"/></geometry></visual></link></robot>"#,
        )
        .unwrap();
        assert!(doc_policy.model(&ros_urdf).is_err());
    }

    #[test]
    fn only_release_staging_can_enter_a_project_output_tree() {
        let scratch = crate::study_files::StudyFiles::new().unwrap();
        let root = scratch.path();
        let dir = root.join("model.solidproj");
        std::fs::create_dir(&dir).unwrap();
        let policy = Access {
            roots: vec![root.to_path_buf()],
            document: DocumentScope::default(),
        };
        let stage = dir.join("04_ship/.stage-100/files");
        policy
            .validate("export_process_deliverables", &json!({"out_dir":stage}))
            .unwrap();
        assert!(policy
            .validate("cad_load_assembly", &json!({"out_dir":stage}))
            .is_err());
        for target in [
            dir.clone(),
            dir.join("04_ship"),
            dir.join("04_ship/issued/files"),
        ] {
            assert!(policy
                .validate("export_process_deliverables", &json!({"out_dir":target}))
                .is_err());
        }
        #[cfg(unix)]
        {
            std::os::unix::fs::symlink("missing", root.join("example.zip.sha256")).unwrap();
            assert!(policy
                .validate(
                    "deliver_export_pack",
                    &json!({"output_dir":root.join("example")})
                )
                .is_err());
        }
    }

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
