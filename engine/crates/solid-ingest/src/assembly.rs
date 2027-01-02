//! Read CAD geometry and build a graph of individually priced, placed members.
//! Public import, quote and export entry points stay under assembly.

mod geometry;
mod options;
mod transforms;
mod urdf;

mod project_graph;
pub use project_graph::{project_graph_root, read_graph, resolve_graph_paths, resolve_project_source, PROJECT_GRAPH};
pub use geometry::{compute_part_metrics, compute_tris_geometry_sha256, export_sm3d_v2_mm};
pub use options::{
    base_options, default_unit_id, default_unit_name, is_hardware, outer_cover, quote_part_options,
    quote_for_unit, quote_tooling,
};
use transforms::Mat4;
pub(crate) use urdf::archived_absolute;
use urdf::load_urdf_assembly;
pub use urdf::{
    criteria, guide, has_local_visuals, make_box_triangles, make_cylinder_triangles, motion_joints,
    recovery, referenced_files, resolve_urdf_mesh_local, urdf_package, visual_files,
};

use crate::{IngestError, Result};
use solid_domain::{
    AssemblyGraph, AssemblyRollup, ColorCodeMode, DecisionState, ManufacturingUnit,
    PartGeometryMetrics, PartNode, PeelViewMode, ProcessKind,
};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

pub const SM3D_MAGIC: &[u8; 4] = b"SM3D";
pub const SM3D_VERSION_MM: u32 = 2;

/// Raw unindexed triangle list in millimeter world coordinates for a single extracted CAD part.
#[derive(Debug, Clone)]
pub struct RawPartMesh {
    pub part_id: String,
    pub display_name: String,
    pub parent_id: Option<String>,
    pub source_mesh_path: String,
    pub rgba_material: [f32; 4],
    pub triangles_mm: Vec<[[f64; 3]; 3]>,
}

impl RawPartMesh {
    /// Measure transformed vertices before packing them into MSH1 / SM3D.
    /// Rounding can hide an open seam or introduce one on the 0.0001 mm grid.
    /// A part may enter fabrication only when both representations are solid.
    pub fn import_metrics(&self) -> PartGeometryMetrics {
        let mut m = compute_part_metrics(&self.triangles_mm, &self.part_id, &self.source_mesh_path);
        if m.is_watertight
            && m.volume_cm3 > 0.
            && self
                .triangles_mm
                .iter()
                .flatten()
                .flatten()
                .any(|&x| (x as f32) as f64 != x)
        {
            let stored: Vec<_> = self
                .triangles_mm
                .iter()
                .map(|tri| tri.map(|p| p.map(|x| (x as f32) as f64)))
                .collect();
            let packed = compute_part_metrics(&stored, &self.part_id, &self.source_mesh_path);
            if !packed.is_watertight || packed.volume_cm3 <= 0. {
                m.is_watertight = false;
                m.volume_cm3 = 0.;
                m.boundary_edges = packed.boundary_edges;
            }
        }
        m
    }
}

/// Output of `load_universal_assembly`.
#[derive(Debug, Clone)]
pub struct LoadedAssemblyOutput {
    pub assembly: AssemblyGraph,
    pub assembly_json_path: PathBuf,
    pub meshes_dir: PathBuf,
}

/// Load ANY `.urdf`, `.stl` (single file, multi-shell STL, or directory of `.stl` files),
/// or `.stp`/`.step` file into a universal `AssemblyGraph` and bake per-part `SM3D` v2 `.meshbin` files.
pub fn load_universal_assembly(
    source_path: &Path,
    batch_qty: u32,
    out_dir: &Path,
    assembly_name_override: Option<&str>,
) -> Result<LoadedAssemblyOutput> {
    load_assembly_with_units(source_path, batch_qty, out_dir, assembly_name_override, 1.)
}

pub fn load_assembly_with_units(
    source_path: &Path,
    batch_qty: u32,
    out_dir: &Path,
    assembly_name_override: Option<&str>,
    stl_unit_mm: f64,
) -> Result<LoadedAssemblyOutput> {
    let before = source_sha256(source_path)?;
    let (format, name, parts) = read_geometry_with_units(source_path, out_dir, stl_unit_mm)?;
    let result = build_graph(
        source_path,
        batch_qty,
        out_dir,
        assembly_name_override,
        format,
        name,
        parts,
    )?;
    if result.assembly.loaded_source_sha256 != before {
        return Err(IngestError::MissingAsset(
            "Source changed during import. Reload the assembly.".into(),
        ));
    }
    Ok(result)
}

/// Materialize the source once in assembly millimetres, without baking a
/// renderer-specific cache or starting a second project.
pub fn read_cad_geometry(
    source_path: &Path,
    out_dir: &Path,
) -> Result<(String, String, Vec<RawPartMesh>)> {
    read_geometry_with_units(source_path, out_dir, 1.)
}

pub fn read_geometry_with_units(
    source_path: &Path,
    out_dir: &Path,
    stl_unit_mm: f64,
) -> Result<(String, String, Vec<RawPartMesh>)> {
    if !source_path.exists() {
        return Err(IngestError::MissingAsset(format!(
            "CAD source path does not exist: {}",
            source_path.display()
        )));
    }
    let (source_format, default_name, mut raw_parts) = if source_path.is_dir() {
        let name = source_path
            .file_name()
            .map(|s| s.to_string_lossy().to_string())
            .unwrap_or_else(|| "stl_assembly".to_string());
        let parts = load_stl_directory(source_path)?;
        ("stl_dir".to_string(), name, parts)
    } else {
        let ext = source_path
            .extension()
            .map(|e| e.to_string_lossy().to_ascii_lowercase())
            .unwrap_or_default();
        let stem = source_path
            .file_stem()
            .map(|s| s.to_string_lossy().to_string())
            .unwrap_or_else(|| "assembly".to_string());
        match ext.as_str() {
            "urdf" | "xml" => {
                let (rname, parts) = load_urdf_assembly(source_path)?;
                (
                    "urdf".to_string(),
                    if rname.is_empty() { stem } else { rname },
                    parts,
                )
            }
            "stl" => {
                let parts = load_stl_file_parts(source_path, &stem)?;
                ("stl".to_string(), stem, parts)
            }
            "stp" | "step" => {
                let parts = load_step_assembly(source_path, out_dir)?;
                ("step".to_string(), stem, parts)
            }
            "3mf" => {
                let parts = load_3mf_assembly(source_path, &stem)?;
                ("3mf".to_string(), stem, parts)
            }
            other => {
                return Err(IngestError::MissingAsset(format!(
                    "Unsupported CAD extension '.{}' for {} (supported: .urdf, .stl, .stp, .step, .3mf, or STL directory)",
                    other,
                    source_path.display()
                )));
            }
        }
    };

    if stl_unit_mm != 1.0 {
        if !matches!(source_format.as_str(), "stl" | "stl_dir")
            || ![10., 25.4, 1000.].contains(&stl_unit_mm)
        {
            return Err(IngestError::MissingAsset(
                "STL scale requires explicit mm, cm, inch or metre units".into(),
            ));
        }
        for p in &mut raw_parts {
            for n in p.triangles_mm.iter_mut().flatten().flatten() {
                *n *= stl_unit_mm;
            }
        }
    }
    let mut ids = std::collections::HashSet::new();
    for (i, p) in raw_parts.iter_mut().enumerate() {
        if p.triangles_mm.is_empty()
            || p.triangles_mm
                .iter()
                .flatten()
                .flatten()
                .any(|x| !(*x as f32).is_finite())
        {
            return Err(IngestError::MissingAsset(format!(
                "Invalid geometry for {}",
                p.part_id
            )));
        }
        if source_format != "step" {
            crate::winding::orient_single_shell(&mut p.triangles_mm);
        }
        p.part_id = member_id(&p.part_id, i + 1, &mut ids);
    }
    Ok((source_format, default_name, raw_parts))
}

pub fn load_tessellated_assembly(
    step: &Path,
    batch: u32,
    out_dir: &Path,
    name: &str,
    manifest: &solid_geometry::step::Manifest,
) -> Result<LoadedAssemblyOutput> {
    let result = build_graph(
        step,
        batch,
        out_dir,
        None,
        "step".into(),
        name.into(),
        step_parts(manifest)?,
    )?;
    if result.assembly.loaded_source_sha256 != manifest.input_sha256 {
        return Err(IngestError::MissingAsset(
            "STEP changed during tessellation. Reload the file.".into(),
        ));
    }
    Ok(result)
}

fn build_graph(
    source_path: &Path,
    batch_qty: u32,
    out_dir: &Path,
    assembly_name_override: Option<&str>,
    source_format: String,
    default_name: String,
    raw_parts: Vec<RawPartMesh>,
) -> Result<LoadedAssemblyOutput> {
    let batch = batch_qty.clamp(1, 1_000_000);
    let meshes_dir = out_dir.join("meshes");
    std::fs::create_dir_all(&meshes_dir).map_err(|e| IngestError::Io {
        path: meshes_dir.display().to_string(),
        source: e,
    })?;
    if raw_parts.is_empty() {
        return Err(IngestError::MissingAsset(format!(
            "No valid 3D mesh geometry found in {}",
            source_path.display()
        )));
    }

    let assembly_name = assembly_name_override
        .map(|s| s.trim())
        .filter(|s| !s.is_empty())
        .unwrap_or(&default_name)
        .to_string();

    // Pass 1: Compute assembly-wide bounding box & per-part raw geometric stats.
    let mut asm_min = [f64::MAX; 3];
    let mut asm_max = [f64::MIN; 3];
    let mut preliminary_metrics: Vec<PartGeometryMetrics> = Vec::with_capacity(raw_parts.len());

    for rp in &raw_parts {
        let m = rp.import_metrics();
        for k in 0..3 {
            asm_min[k] = asm_min[k].min(m.bbox_min_mm[k] as f64);
            asm_max[k] = asm_max[k].max(m.bbox_max_mm[k] as f64);
        }
        preliminary_metrics.push(m);
    }

    let asm_center = [
        (asm_min[0] + asm_max[0]) * 0.5,
        (asm_min[1] + asm_max[1]) * 0.5,
        (asm_min[2] + asm_max[2]) * 0.5,
    ];
    let asm_span = [
        (asm_max[0] - asm_min[0]).max(1.0),
        (asm_max[1] - asm_min[1]).max(1.0),
        (asm_max[2] - asm_min[2]).max(1.0),
    ];
    let asm_diag = (asm_span[0].powi(2) + asm_span[1].powi(2) + asm_span[2].powi(2)).sqrt();

    // Pass 2: Finalize `is_outer_cover`, compute peel vectors, bake SM3D v2 `.meshbin`,
    // derive mathematical multi-process quotes, and assign initial ManufacturingUnits.
    let mut parts: Vec<PartNode> = Vec::with_capacity(raw_parts.len());
    let mut unit_buckets: BTreeMap<ProcessKind, Vec<String>> = BTreeMap::new();

    let one_body = raw_parts.len() == 1;
    for (rp, mut metrics) in raw_parts.into_iter().zip(preliminary_metrics) {
        let part_id = rp.part_id.clone();

        let dx = metrics.centroid_mm[0] as f64 - asm_center[0];
        let dy = metrics.centroid_mm[1] as f64 - asm_center[1];
        let dz = metrics.centroid_mm[2] as f64 - asm_center[2];
        let radial = (dx * dx + dy * dy + dz * dz).sqrt();
        metrics.is_outer_cover = outer_cover(
            &metrics,
            Some((asm_min.map(|x| x as f32), asm_max.map(|x| x as f32))),
        );

        // Geometrical peel vector: radial away from assembly center + upward Z lift for covers.
        let peel_scale = if one_body {
            0.0
        } else if metrics.is_outer_cover {
            (asm_diag * 0.32).clamp(28.0, 260.0)
        } else if metrics.is_tiny_hardware {
            (asm_diag * 0.12).clamp(10.0, 90.0)
        } else {
            (asm_diag * 0.20).clamp(18.0, 160.0)
        };
        let (ux, uy, uz) = if radial > 1e-3 {
            let lift = if metrics.is_outer_cover { 0.45 } else { 0.18 };
            let nx = dx / radial;
            let ny = dy / radial;
            let nz = (dz / radial) + lift;
            let nl = (nx * nx + ny * ny + nz * nz).sqrt().max(1e-6);
            (nx / nl, ny / nl, nz / nl)
        } else {
            // Centered top/bottom shell: lift cleanly upward along +Z.
            (0.0, 0.0, 1.0)
        };
        let peel_vector_mm = [
            ((ux * peel_scale) * 100.0).round() as f32 / 100.0,
            ((uy * peel_scale) * 100.0).round() as f32 / 100.0,
            ((uz * peel_scale) * 100.0).round() as f32 / 100.0,
        ];

        // Bake world-space millimeter SM3D v2 `.meshbin` for GPU viewport.
        let meshbin_path = meshes_dir.join(format!("{}.meshbin", part_id));
        export_sm3d_v2_mm(&rp.triangles_mm, &meshbin_path)?;

        let mut basis = metrics.clone();
        // A lone small solid is normally a design to manufacture. Keep
        // its measured catalogue eligibility available for explicit review.
        if one_body {
            basis.is_tiny_hardware = false;
        }
        let (recommended_process, options) = quote_part_options(&basis, batch);
        let unit_id = default_unit_id(recommended_process);
        unit_buckets
            .entry(recommended_process)
            .or_default()
            .push(part_id.clone());

        let mut node = PartNode {
            part_id,
            display_name: rp.display_name,
            parent_id: rp.parent_id,
            source_mesh_path: rp.source_mesh_path,
            meshbin_path: meshbin_path.display().to_string(),
            unit_id,
            metrics,
            peel_vector_mm,
            peeled: false,
            recommended_process,
            assigned_process: recommended_process,
            decision_state: DecisionState::Pending,
            options,
            rgba_process: recommended_process.rgba(),
            rgba_progress: DecisionState::Pending.rgba(),
            rgba_material: rp.rgba_material,
        };
        node.refresh_colors();
        parts.push(node);
    }

    let mut units: Vec<ManufacturingUnit> = Vec::new();
    for (proc_kind, pids) in unit_buckets {
        units.push(ManufacturingUnit {
            unit_id: default_unit_id(proc_kind),
            display_name: default_unit_name(proc_kind).to_string(),
            locked_indivisible: false,
            process: proc_kind,
            part_ids: pids,
            committed_count: 0,
            total_count: 0,
            unit_cost_cny: 0.0,
            tooling_cost_cny: 0.0,
            deliverable_label: proc_kind.deliverable_label().to_string(),
            deliverable_ready: false,
        });
    }

    let mut assembly = AssemblyGraph {
        schema_version: "2.0".to_string(),
        source_path: source_path.display().to_string(),
        loaded_source_sha256: source_sha256(source_path)?,
        source_format,
        assembly_name,
        batch_qty: batch,
        bbox_min_mm: [asm_min[0] as f32, asm_min[1] as f32, asm_min[2] as f32],
        bbox_max_mm: [asm_max[0] as f32, asm_max[1] as f32, asm_max[2] as f32],
        color_mode: ColorCodeMode::Process,
        view_mode: PeelViewMode::Full,
        peel_factor: 0.0,
        parts,
        units,
        rollup: AssemblyRollup {
            total_parts: 0,
            committed_parts: 0,
            exploring_parts: 0,
            pending_parts: 0,
            progress_pct: 0,
            unit_count: 0,
            locked_atomic_count: 0,
            remaining_by_process: BTreeMap::new(),
            unpriced_part_ids: Vec::new(),
            total_unit_cost_cny: 0.0,
            total_tooling_cny: 0.0,
        },
    };
    assembly.recompute_rollup();

    let assembly_json_path = out_dir.join("assembly_graph.json");
    let json_bytes = serde_json::to_vec_pretty(&assembly).map_err(|e| IngestError::Io {
        path: assembly_json_path.display().to_string(),
        source: std::io::Error::other(e.to_string()),
    })?;
    atomic_write(&assembly_json_path, &json_bytes)?;

    Ok(LoadedAssemblyOutput {
        assembly,
        assembly_json_path,
        meshes_dir,
    })
}

pub fn source_sha256(path: &Path) -> Result<String> {
    use sha2::{Digest, Sha256};
    let mut h = Sha256::new();
    let files: Vec<(String, PathBuf)> = if path.is_dir() {
        h.update(b"solid-stl-dir-v1");
        let f = stl_files(path)?;
        if f.is_empty() {
            return Err(IngestError::MissingAsset("No STL files".into()));
        }
        f.into_iter()
            .map(|p| {
                (
                    p.file_name()
                        .unwrap_or_default()
                        .to_string_lossy()
                        .into_owned(),
                    p,
                )
            })
            .collect()
    } else if path
        .extension()
        .is_some_and(|e| e.eq_ignore_ascii_case("urdf") || e.eq_ignore_ascii_case("xml"))
    {
        h.update(b"solid-urdf-visuals-v1");
        h.update(crate::sha256_file(path)?.1);
        referenced_files(path)?
    } else {
        return Ok(crate::sha256_file(path)?.1);
    };
    for (name, file) in files {
        h.update((name.len() as u64).to_le_bytes());
        h.update(name.as_bytes());
        h.update(crate::sha256_file(&file)?.1);
    }
    Ok(crate::hex_encode(&h.finalize()))
}

#[path = "stl.rs"]
mod stl;
use stl::{load_stl_directory, load_stl_file_parts};
pub use stl::{parse_stl_triangles, stl_files};
pub(crate) use stl::split_connected_components;

/// Locate native solid-occt-cli (env override, out/bin, bin, or build tree).
pub(crate) fn find_occt_cli() -> Option<PathBuf> {
    let sw_home = solid_domain::resolve_solidworks_home();
    std::env::var("SOLID_OCCT_CLI")
        .ok()
        .map(PathBuf::from)
        .filter(|p| p.is_file())
        .or_else(|| {
            [
                sw_home.join("out/bin/solid-occt-cli"),
                sw_home.join("bin/solid-occt-cli"),
                sw_home.join("engine/tools/solid-occt-cli/build/solid-occt-cli"),
            ]
            .into_iter()
            .find(|p| p.is_file())
        })
}

fn load_step_assembly(step_path: &Path, out_dir: &Path) -> Result<Vec<RawPartMesh>> {
    let occt_bin = find_occt_cli();

    let Some(bin) = occt_bin else {
        // P0-03: NEVER fabricate an 800x800x800 mm 12-triangle dummy cube!
        return Err(IngestError::MissingAsset(format!(
            "E_CAD_IMPORT_FAILED: STEP tessellation for {} requires solid-occt-cli / OCCT runtime (helper binary not found; refusing to synthesize dummy cube geometry)",
            step_path.display()
        )));
    };

    let result = solid_geometry::step::tessellate(
        &bin,
        step_path,
        &out_dir.join("step_tess"),
        solid_geometry::step::DEFAULT_DEFLECTION,
    )
    .map_err(|e| IngestError::MissingAsset(format!("E_CAD_IMPORT_FAILED: {e}")))?;
    step_parts(&result.manifest)
}

/// Decode the same verified tessellation for desktop and engine import.
pub fn step_parts(manifest: &solid_geometry::step::Manifest) -> Result<Vec<RawPartMesh>> {
    manifest
        .parts
        .iter()
        .map(|part| {
            let bytes = std::fs::read(&part.stl_path).map_err(|source| IngestError::Io {
                path: part.stl_path.clone(),
                source,
            })?;
            let triangles_mm = parse_stl_triangles(&bytes)?;
            if triangles_mm.len() != part.triangle_count {
                return Err(IngestError::MissingAsset(format!(
                    "Incomplete STEP mesh: {}",
                    part.part_id
                )));
            }
            Ok(RawPartMesh {
                part_id: part.part_id.clone(),
                display_name: part.name.clone(),
                parent_id: None,
                source_mesh_path: part.source().to_owned(),
                rgba_material: [0.76, 0.79, 0.84, 1.0],
                triangles_mm,
            })
        })
        .collect()
}

fn get_attr(e: &[xml::attribute::OwnedAttribute], name: &str) -> Option<String> {
    e.iter()
        .find(|a| a.name.local_name == name)
        .map(|a| a.value.clone())
}

#[path = "three_mf.rs"]
mod three_mf;
use three_mf::load_3mf_assembly;
pub use three_mf::{read_powder_objects, PowderObject};

fn member_id(label: &str, index: usize, ids: &mut std::collections::HashSet<String>) -> String {
    let base = sanitize_id(label, index);
    let mut id = base.clone();
    let mut n = 2;
    while !ids.insert(id.clone()) {
        id = format!("{base}_{n}");
        n += 1;
    }
    id
}

fn sanitize_id(raw: &str, fallback_idx: usize) -> String {
    let mut out = String::with_capacity(raw.len());
    for ch in raw.chars() {
        if ch.is_ascii_alphanumeric() || ch == '_' || ch == '-' {
            out.push(ch);
        } else if ch.is_whitespace() || ch == '.' || ch == '/' {
            out.push('_');
        }
    }
    let trimmed = out.trim_matches('_').to_string();
    if trimmed.is_empty() {
        format!("part_{:02}", fallback_idx)
    } else {
        trimmed
    }
}

fn atomic_write(target: &Path, bytes: &[u8]) -> Result<()> {
    solid_domain::storage::atomic_write(target, bytes).map_err(|source| IngestError::Io {
        path: target.display().to_string(),
        source,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn write_ascii_solid(out: &mut String, name: &str, tris: &[[[f64; 3]; 3]], shift: [f64; 3]) {
        out.push_str(&format!("solid {}\n", name));
        for &[a, b, c] in tris {
            let p0 = [a[0] + shift[0], a[1] + shift[1], a[2] + shift[2]];
            let p1 = [b[0] + shift[0], b[1] + shift[1], b[2] + shift[2]];
            let p2 = [c[0] + shift[0], c[1] + shift[1], c[2] + shift[2]];
            out.push_str("  facet normal 0 0 1\n    outer loop\n");
            out.push_str(&format!(
                "      vertex {:.4} {:.4} {:.4}\n",
                p0[0], p0[1], p0[2]
            ));
            out.push_str(&format!(
                "      vertex {:.4} {:.4} {:.4}\n",
                p1[0], p1[1], p1[2]
            ));
            out.push_str(&format!(
                "      vertex {:.4} {:.4} {:.4}\n",
                p2[0], p2[1], p2[2]
            ));
            out.push_str("    endloop\n  endfacet\n");
        }
        out.push_str(&format!("endsolid {}\n", name));
    }

    #[test]
    fn universal_loader_auto_detects_tiny_washer_and_quotes_synthetic_non_adora_stl() {
        let tmp =
            std::env::temp_dir().join(format!("solid_v2_synth_stl_test_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&tmp);
        std::fs::create_dir_all(&tmp).unwrap();

        let stl_path = tmp.join("drone_gimbal.stl");
        let mut ascii = String::new();
        // 1. Housing cover (140 x 90 x 45 mm)
        write_ascii_solid(
            &mut ascii,
            "gimbal_housing",
            &make_box_triangles([140.0, 90.0, 45.0]),
            [0.0, 0.0, 22.5],
        );
        // 2. Motor mount bracket (44 x 36 x 18 mm)
        write_ascii_solid(
            &mut ascii,
            "motor_mount",
            &make_box_triangles([44.0, 36.0, 18.0]),
            [0.0, 0.0, 62.0],
        );
        // 3. Tiny M3 washer (10 mm diameter x 1.5 mm thick -> ~0.12 cm^3!)
        write_ascii_solid(
            &mut ascii,
            "m3_washer",
            &make_cylinder_triangles(5.0, 1.5, 16),
            [18.0, 0.0, 72.0],
        );
        std::fs::write(&stl_path, ascii).unwrap();

        let loaded = load_universal_assembly(&stl_path, 200, &tmp.join("out"), None).unwrap();
        assert_eq!(loaded.assembly.parts.len(), 3);
        assert_eq!(loaded.assembly.source_format, "stl");

        let washer = loaded
            .assembly
            .parts
            .iter()
            .find(|p| p.part_id == "m3_washer")
            .expect("washer part must exist");
        assert!(washer.metrics.is_tiny_hardware);
        assert_eq!(washer.recommended_process, ProcessKind::StandardHardware);
        assert!(washer.metrics.volume_cm3 < 0.8);

        for p in &loaded.assembly.parts {
            let mb = std::fs::read(&p.meshbin_path).unwrap();
            assert_eq!(&mb[0..4], b"SM3D");
            assert_eq!(u32::from_le_bytes(mb[4..8].try_into().unwrap()), 2);
            let ntris = u32::from_le_bytes(mb[8..12].try_into().unwrap()) as usize;
            assert_eq!(mb.len(), 12 + ntris * 72);
            assert_eq!(p.options.len(), 6);
        }

        let _ = std::fs::remove_dir_all(&tmp);
    }

    #[test]
    fn universal_loader_parses_real_adora_nano_urdf_when_present() {
        let urdf = solid_domain::resolve_solidworks_home()
            .join("refs/adora-nano/adora_nano/adora_nano.urdf");
        if !urdf.is_file() {
            assert!(
                std::env::var_os("SOLID_STRICT").is_none(),
                "Missing Adora fixture"
            );
            return;
        }
        let tmp =
            std::env::temp_dir().join(format!("solid_v2_adora_urdf_test_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&tmp);
        let loaded = load_universal_assembly(&urdf, 200, &tmp, None).unwrap();
        assert_eq!(loaded.assembly.source_format, "urdf");
        assert!(
            loaded.assembly.parts.len() >= 20,
            "expected >= 20 URDF visual parts, got {}",
            loaded.assembly.parts.len()
        );
        assert!(loaded.assembly_json_path.is_file());
        let _ = std::fs::remove_dir_all(&tmp);
    }
}
