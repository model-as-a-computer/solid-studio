//! Standalone projects keep their geometry relative to the enclosing bundle.
//! Resolve references identically for project load, manufacturing and MCP checks.
use solid_domain::{storage::checked_child, AssemblyGraph};
use std::path::{Path, PathBuf};

pub const PROJECT_GRAPH: &str = "01_brief/assembly_graph.json";

pub fn project_graph_root(file: &Path) -> Option<&Path> {
    let root = file.parent()?.parent()?;
    (file.ends_with(PROJECT_GRAPH) && root.join("project.json").is_file()).then_some(root)
}

/// The archive for a new record is content addressed. A pre-archive record
/// can still reference its external source, subject to the caller's access policy.
pub fn resolve_project_source(project: &Path, graph: &AssemblyGraph) -> Result<PathBuf, String> {
    let source = Path::new(&graph.source_path);
    if source.is_absolute() {
        return Ok(source.to_owned());
    }
    let digest = &graph.loaded_source_sha256;
    if digest.len() != 64
        || !digest.bytes().all(|b| b.is_ascii_hexdigit())
        || !source.starts_with(Path::new("01_brief").join(digest))
    {
        return Err("Expected source inside the recorded project archive".into());
    }
    checked_child(project, source)
}

/// Only relative paths in the dedicated mesh directory are portable. An
/// absolute filename in a raw export is checked by the caller as external.
pub fn resolve_graph_paths(project: &Path, graph: &mut AssemblyGraph) -> Result<(), String> {
    graph.source_path = resolve_project_source(project, graph)?
        .display()
        .to_string();
    for p in &mut graph.parts {
        let rel = Path::new(&p.meshbin_path);
        if !rel.is_absolute() {
            if rel.parent() != Some(Path::new("01_brief/meshes"))
                || !rel
                    .extension()
                    .is_some_and(|s| s.eq_ignore_ascii_case("meshbin"))
            {
                return Err("Expected an embedded component mesh".into());
            }
            p.meshbin_path = checked_child(project, rel)?.display().to_string();
            p.source_mesh_path.clone_from(&p.meshbin_path);
        }
    }
    Ok(())
}

pub fn read_graph(file: &Path) -> Result<AssemblyGraph, String> {
    let bytes = std::fs::read(file).map_err(|e| format!("{}: {e}", file.display()))?;
    let mut graph: AssemblyGraph = serde_json::from_slice(&bytes)
        .map_err(|e| format!("Failed to parse AssemblyGraph {}: {e}", file.display()))?;
    if let Some(root) = project_graph_root(file) {
        resolve_graph_paths(root, &mut graph)?;
    }
    Ok(graph)
}
