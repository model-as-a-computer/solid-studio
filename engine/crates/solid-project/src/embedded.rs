//! Checked, portable standalone AssemblyGraph records. Desktop workspaces
//! rebuild the graph from the archived CAD and their design revision.
use super::*;
use solid_domain::{AssemblyGraph, PartNode};
use solid_ingest::{assembly, indexed_mesh};
use std::collections::BTreeSet;

fn component_name(part: &PartNode, used: &mut BTreeSet<String>) -> Result<String> {
    let stem = sanitize_project_stem(&part.part_id);
    let key = if stem.len() <= 180 && used.insert(stem.to_ascii_lowercase()) {
        stem
    } else {
        let unique = format!("part-{}", sha256_bytes(part.part_id.as_bytes()));
        if !used.insert(unique.clone()) {
            return Err(ProjectError::InvalidProject(
                "Duplicate component ID".into(),
            ));
        }
        unique
    };
    Ok(format!("01_brief/meshes/{key}.meshbin"))
}

fn verify(part: &PartNode, bytes: &[u8]) -> Result<(String, String)> {
    indexed_mesh::sm3d_layout(bytes).map_err(ProjectError::InvalidProject)?;
    let tris = indexed_mesh::decode_mm(bytes).map_err(ProjectError::InvalidProject)?;
    let digest = indexed_mesh::mesh_digest(&tris);
    let geometry = assembly::compute_tris_geometry_sha256(&tris);
    // Before portable archives, geometry_sha256 could be measured on f64
    // coordinates upstream of the f32 writer. Prefer exact ordered mesh
    // identity when present, then record both values from the stored bytes.
    let matches = match &part.metrics.mesh_sha256 {
        Some(expected) => &digest == expected,
        None => part
            .metrics
            .geometry_sha256
            .as_ref()
            .is_some_and(|s| s == &geometry),
    };
    if !matches || tris.len() != part.metrics.tri_count {
        return Err(ProjectError::InvalidProject(format!(
            "Mesh changed for {}",
            part.part_id
        )));
    }
    Ok((digest, geometry))
}

fn unique_ids(graph: &AssemblyGraph) -> Result<()> {
    let mut seen = BTreeSet::new();
    if graph.parts.is_empty()
        || !graph
            .parts
            .iter()
            .all(|part| !part.part_id.trim().is_empty() && seen.insert(&part.part_id))
    {
        return Err(ProjectError::InvalidProject(
            "Empty graph or duplicate component ID".into(),
        ));
    }
    Ok(())
}

pub(super) fn restore(root: &Path, manifest: &ProjectManifest) -> Result<Option<AssemblyGraph>> {
    if manifest.ui_compat.contains_key("workspace_revision") {
        return Ok(None);
    }
    let rel = manifest
        .assembly_graph_relpath
        .as_deref()
        .unwrap_or(assembly::PROJECT_GRAPH);
    let path = resolve_sandboxed_path(root, rel)
        .map_err(ProjectError::SandboxViolation)?
        .abs_path;
    if !path.exists() && manifest.assembly_graph_relpath.is_none() && !manifest.schema_v2 {
        return Ok(None);
    }
    let read = |p: &Path| {
        fs::read(p).map_err(|e| ProjectError::InvalidProject(format!("{}: {e}", p.display())))
    };
    let mut graph: AssemblyGraph = serde_json::from_slice(&read(&path)?)
        .map_err(|e| ProjectError::InvalidProject(format!("Corrupt assembly graph: {e}")))?;
    unique_ids(&graph)?;
    let source =
        assembly::resolve_project_source(root, &graph).map_err(ProjectError::SandboxViolation)?;
    if !Path::new(&graph.source_path).is_absolute() {
        let archive = manifest
            .ui_compat
            .get("source_archive")
            .ok_or_else(|| ProjectError::InvalidProject("Missing source archive".into()))?;
        if archive["path"] != graph.source_path || archive["portable"] != true {
            return Err(ProjectError::InvalidProject(
                "Inconsistent assembly source archive".into(),
            ));
        }
        workspace::verify_archive(root, archive, &graph.loaded_source_sha256)
            .map_err(ProjectError::InvalidProject)?;
    }
    graph.source_path = source.display().to_string();
    let mut names = BTreeSet::new();
    for part in &mut graph.parts {
        // A serialized mesh path never grants permission to read a host file.
        let embedded = root.join(component_name(part, &mut names)?);
        let (digest, geometry) = verify(part, &read(&embedded)?)?;
        part.metrics.mesh_sha256 = Some(digest);
        part.metrics.geometry_sha256 = Some(geometry);
        part.meshbin_path = embedded.display().to_string();
        part.source_mesh_path.clone_from(&part.meshbin_path);
    }
    Ok(Some(graph))
}

pub(super) fn save(
    root: &Path,
    graph: &mut AssemblyGraph,
    manifest: &mut ProjectManifest,
    staged: &mut sandbox::FileBatch,
) -> Result<()> {
    unique_ids(graph)?;
    let hash = &graph.loaded_source_sha256;
    if hash.is_empty() {
        return Err(ProjectError::InvalidProject(
            "Reload the original CAD to identify this legacy assembly".into(),
        ));
    }
    let (set, record) = workspace::source_set(Path::new(&graph.source_path), hash)
        .map_err(ProjectError::InvalidProject)?;
    workspace::archive_sources(staged, &set, root, hash).map_err(ProjectError::InvalidProject)?;
    manifest.ui_compat.insert("source_archive".into(), record);
    let mut portable = graph.clone();
    portable.source_path = set.source.display().to_string();
    graph.source_path = root.join(&set.source).display().to_string();
    let mut names = BTreeSet::new();
    for (part, saved) in graph.parts.iter_mut().zip(&mut portable.parts) {
        let rel = component_name(part, &mut names)?;
        let target = root.join(&rel);
        let source = Path::new(&part.meshbin_path);
        let bytes =
            fs::read(source).map_err(|e| ProjectError::Io(format!("{}: {e}", source.display())))?;
        let (digest, geometry) = verify(part, &bytes)?;
        if source != target {
            staged.put(&target, &bytes).map_err(ProjectError::Io)?;
        }
        part.metrics.mesh_sha256 = Some(digest);
        part.metrics.geometry_sha256 = Some(geometry);
        part.meshbin_path = target.display().to_string();
        part.source_mesh_path.clone_from(&part.meshbin_path);
        saved.metrics.clone_from(&part.metrics);
        saved.meshbin_path.clone_from(&rel);
        saved.source_mesh_path.clone_from(&rel);
        upsert_manifest_entry(
            &mut manifest.manifest_entries,
            ManifestEntry {
                path: rel,
                stage: "brief".into(),
                kind: "meshbin".into(),
                size_bytes: bytes.len() as u64,
                sha256: sha256_bytes(&bytes),
                status: "verified".into(),
                display_title: format!("嵌入式全精度网格 {} (.meshbin)", part.part_id),
                display_sub: format!(
                    "{} 三角面 · {:.2} cm³",
                    part.metrics.tri_count, part.metrics.volume_cm3
                ),
            },
        );
    }
    let bytes =
        serde_json::to_vec_pretty(&portable).map_err(|e| ProjectError::Io(e.to_string()))?;
    staged
        .put(&root.join(assembly::PROJECT_GRAPH), &bytes)
        .map_err(ProjectError::Io)?;
    manifest.assembly_graph_relpath = Some(assembly::PROJECT_GRAPH.into());
    manifest.schema_v2 = true;
    upsert_manifest_entry(
        &mut manifest.manifest_entries,
        ManifestEntry {
            path: assembly::PROJECT_GRAPH.into(),
            stage: "brief".into(),
            kind: "json".into(),
            size_bytes: bytes.len() as u64,
            sha256: sha256_bytes(&bytes),
            status: "verified".into(),
            display_title: "装配体图谱 v3.0 (.json)".into(),
            display_sub: format!(
                "{} · {} 件 · {} 制造单元 · 进度 {}%",
                graph.assembly_name,
                graph.rollup.total_parts,
                graph.rollup.unit_count,
                graph.rollup.progress_pct
            ),
        },
    );
    Ok(())
}
