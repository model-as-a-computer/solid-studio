//! Convert shared CAD data into Studio parts, orientation, quotes and initial units.

use crate::model::{
    AssemblyGraph, ColorCodeMode, DecisionState, ManufacturingUnit, PartGeometryMetrics, PartNode,
    PeelViewMode, ProcessKind, ProcessOptionQuote,
};
use crate::paths;
use sha2::{Digest, Sha256};
use solid_ingest::assembly::RawPartMesh;

pub fn digest_bytes(bytes: &[u8]) -> String {
    format!("{:x}", Sha256::digest(bytes))
}

pub fn file_digest(path: &Path) -> Result<String, String> {
    solid_domain::storage::sha256_file(path)
        .map(|(_, digest)| digest)
        .map_err(|e| format!("{}: {e}", path.display()))
}

/// The order of import, file name, timestamp and byte length are not geometry identities.
pub fn geometry_digest(g: &AssemblyGraph) -> Result<String, String> {
    let mut digest = Sha256::new();
    for p in &g.parts {
        digest.update(p.part_id.as_bytes());
        digest.update(file_digest(Path::new(&p.meshbin_path))?.as_bytes());
    }
    Ok(format!("{:x}", digest.finalize()))
}
use std::collections::HashMap;
use std::path::{Path, PathBuf};

/// Raw indexed triangle mesh in millimeters (CAD Z-up right-handed coordinates).
#[derive(Clone, Debug, Default)]
pub struct TriMesh {
    pub positions: Vec<[f32; 3]>,
    pub normals: Vec<[f32; 3]>,
    pub indices: Vec<u32>,
}

impl TriMesh {
    pub fn tri_count(&self) -> usize {
        self.indices.len() / 3
    }

    pub fn bbox(&self) -> ([f32; 3], [f32; 3]) {
        let mut lo = [f32::INFINITY; 3];
        let mut hi = [f32::NEG_INFINITY; 3];
        for p in &self.positions {
            for a in 0..3 {
                lo[a] = lo[a].min(p[a]);
                hi[a] = hi[a].max(p[a]);
            }
        }
        if !lo[0].is_finite() {
            return ([0.0; 3], [0.0; 3]);
        }
        (lo, hi)
    }

    /// Write compact `MSH1` binary mesh (`[4:MSH1][4:n_verts][4:n_idx][verts:6*f32][idx:u32]`).
    pub fn write_meshbin(&self, path: &Path) -> std::io::Result<()> {
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)?;
        }
        let n_verts = self.positions.len();
        let n_idx = self.indices.len();
        let mut out = Vec::with_capacity(12 + n_verts * 24 + n_idx * 4);
        out.extend_from_slice(b"MSH1");
        out.extend_from_slice(&(n_verts as u32).to_le_bytes());
        out.extend_from_slice(&(n_idx as u32).to_le_bytes());
        for i in 0..n_verts {
            let p = self.positions[i];
            let n = self.normals.get(i).copied().unwrap_or([0.0, 0.0, 1.0]);
            for v in [p[0], p[1], p[2], n[0], n[1], n[2]] {
                out.extend_from_slice(&v.to_le_bytes());
            }
        }
        for &idx in &self.indices {
            out.extend_from_slice(&idx.to_le_bytes());
        }
        solid_domain::storage::atomic_write(path, &out)
    }

    /// Read `MSH1`, `SM2B`, or `SM3D` binary mesh cleanly into `TriMesh`.
    pub fn read_meshbin(path: &Path) -> Option<Self> {
        Self::decode_meshbin(&std::fs::read(path).ok()?)
    }

    /// The digest must identify the same bytes that feed the slicer. A
    /// second read could observe a replacement made by another edit.
    pub fn read_hashed_meshbin(path: &Path) -> Option<(Self, String)> {
        let bytes = std::fs::read(path).ok()?;
        Some((Self::decode_meshbin(&bytes)?, digest_bytes(&bytes)))
    }

    fn decode_meshbin(bytes: &[u8]) -> Option<Self> {
        if bytes.len() < 12 {
            return None;
        }
        let magic = &bytes[0..4];
        let rd_u32 = |o: usize| -> Option<u32> {
            Some(u32::from_le_bytes(bytes.get(o..o + 4)?.try_into().ok()?))
        };
        let rd_f32 = |o: usize| -> Option<f32> {
            Some(f32::from_le_bytes(bytes.get(o..o + 4)?.try_into().ok()?))
        };

        if magic == b"MSH1" || magic == b"SM2B" {
            let (n_verts, n_idx) = solid_ingest::indexed_mesh::indexed_layout(bytes).ok()?;
            let mut positions = Vec::with_capacity(n_verts);
            let mut normals = Vec::with_capacity(n_verts);
            let mut off = 12;
            for _ in 0..n_verts {
                positions.push([rd_f32(off)?, rd_f32(off + 4)?, rd_f32(off + 8)?]);
                normals.push([rd_f32(off + 12)?, rd_f32(off + 16)?, rd_f32(off + 20)?]);
                off += 24;
            }
            let mut indices = Vec::with_capacity(n_idx);
            for _ in 0..n_idx {
                let index=rd_u32(off)?;
                if index as usize>=n_verts{return None;}
                indices.push(index);
                off += 4;
            }
            if positions.iter().chain(&normals).flatten().any(|v| !v.is_finite()) {
                return None;
            }
            return Some(Self {
                positions,
                normals,
                indices,
            });
        }
        if magic == b"SM3D" {
            // [4:SM3D][4:ver (1=meters, 2=mm)][4:tri_count][tri_count * (3*pos3 + 3*norm3 = 72 bytes)]
            let (n_tris, scale) = solid_ingest::indexed_mesh::sm3d_layout(bytes).ok()?;
            let pos_to_mm = scale as f32;
            let mut positions = Vec::with_capacity(n_tris * 3);
            let mut normals = Vec::with_capacity(n_tris * 3);
            let mut indices = Vec::with_capacity(n_tris * 3);
            let mut off = 12;
            for t in 0..n_tris {
                for k in 0..3 {
                    let p = [
                        rd_f32(off)? * pos_to_mm,
                        rd_f32(off + 4)? * pos_to_mm,
                        rd_f32(off + 8)? * pos_to_mm,
                    ];
                    let n = [rd_f32(off + 12)?, rd_f32(off + 16)?, rd_f32(off + 20)?];
                    off += 24;
                    if p.iter().chain(&n).any(|v| !v.is_finite()) {
                        return None;
                    }
                    positions.push(p);
                    normals.push(n);
                    indices.push((t * 3 + k) as u32);
                }
            }
            return Some(Self {
                positions,
                normals,
                indices,
            });
        }
        None
    }
}

/// Parse binary OR ASCII STL into a triangle soup (`Vec<[[f32; 3]; 3]>`).
pub fn parse_stl_triangles(path:&Path) -> Result<Vec<[[f32;3];3]>,String>{
    let bytes=std::fs::read(path).map_err(|e|format!("{}: {e}",path.display()))?;
    let raw=solid_ingest::assembly::parse_stl_triangles(&bytes).map_err(|e|e.to_string())?;
    Ok(raw.into_iter().map(|tri|tri.map(|p|p.map(|x|x as f32))).collect())
}

/// Convert raw triangle soup into a crease-aware (`52°` threshold) `TriMesh`:
/// curved CAD surfaces shade butter-smooth while sharp `90°` machined edges stay razor-crisp!
pub fn triangles_to_trimesh(tris: &[[[f32; 3]; 3]]) -> TriMesh {
    const CREASE_COS: f32 = 0.61566; // cos(52 deg)
    type NormalBuckets = HashMap<(i32, i32, i32), Vec<[f32; 3]>>;
    let mut face_normals: Vec<[f32; 3]> = Vec::with_capacity(tris.len());
    let mut pos_buckets: NormalBuckets = HashMap::with_capacity(tris.len());

    for tri in tris {
        let e1 = [
            tri[1][0] - tri[0][0],
            tri[1][1] - tri[0][1],
            tri[1][2] - tri[0][2],
        ];
        let e2 = [
            tri[2][0] - tri[0][0],
            tri[2][1] - tri[0][1],
            tri[2][2] - tri[0][2],
        ];
        let cr = [
            e1[1] * e2[2] - e1[2] * e2[1],
            e1[2] * e2[0] - e1[0] * e2[2],
            e1[0] * e2[1] - e1[1] * e2[0],
        ];
        let len = (cr[0] * cr[0] + cr[1] * cr[1] + cr[2] * cr[2]).sqrt();
        let fnrm = if len > 1e-8 {
            [cr[0] / len, cr[1] / len, cr[2] / len]
        } else {
            [0.0, 0.0, 1.0]
        };
        face_normals.push(fnrm);
        for p in tri {
            let key = (
                (p[0] * 20.0).round() as i32,
                (p[1] * 20.0).round() as i32,
                (p[2] * 20.0).round() as i32,
            );
            pos_buckets.entry(key).or_default().push(fnrm);
        }
    }

    let mut positions: Vec<[f32; 3]> = Vec::with_capacity(tris.len() * 3);
    let mut normals: Vec<[f32; 3]> = Vec::with_capacity(tris.len() * 3);
    let mut indices: Vec<u32> = Vec::with_capacity(tris.len() * 3);

    for (ti, tri) in tris.iter().enumerate() {
        let fnrm = face_normals[ti];
        for p in tri {
            let key = (
                (p[0] * 20.0).round() as i32,
                (p[1] * 20.0).round() as i32,
                (p[2] * 20.0).round() as i32,
            );
            let mut sum = [0.0f32; 3];
            if let Some(adj) = pos_buckets.get(&key) {
                for &on in adj {
                    let d = fnrm[0] * on[0] + fnrm[1] * on[1] + fnrm[2] * on[2];
                    if d >= CREASE_COS {
                        sum[0] += on[0];
                        sum[1] += on[1];
                        sum[2] += on[2];
                    }
                }
            }
            let slen = (sum[0] * sum[0] + sum[1] * sum[1] + sum[2] * sum[2]).sqrt();
            let n = if slen > 1e-8 {
                [sum[0] / slen, sum[1] / slen, sum[2] / slen]
            } else {
                fnrm
            };
            let vid = positions.len() as u32;
            positions.push(*p);
            normals.push(n);
            indices.push(vid);
        }
    }

    TriMesh {
        positions,
        normals,
        indices,
    }
}

/// Compute exact geometry metrics (volume via signed tetrahedra, surface area, overhang ratio,
/// outer-cover / thin-shell / tiny-hardware flags) purely from triangle geometry.
pub fn compute_part_metrics(
    tris: &[[[f32; 3]; 3]],
    name_hint: &str,
    assembly_bbox: Option<([f32; 3], [f32; 3])>,
) -> PartGeometryMetrics {
    let raw=tris.iter().map(|t|t.map(|p|p.map(f64::from))).collect::<Vec<_>>();
    let m=solid_ingest::assembly::compute_part_metrics(&raw,name_hint,"");
    studio_metrics(m, assembly_bbox, tris)
}

fn studio_metrics(
    m: solid_domain::PartGeometryMetrics,
    assembly_bbox: Option<([f32; 3], [f32; 3])>,
    triangles: &[[[f32; 3]; 3]],
) -> PartGeometryMetrics {
    let bmin=m.bbox_min_mm;
    let bmax=m.bbox_max_mm;
    let size=m.bbox_size_mm;
    let is_outer_cover=solid_ingest::assembly::outer_cover(&m,assembly_bbox);
    // The display mesh may have a different precision from the design. Use
    // the exact f32 positions provided to the slicer, including after edits.
    let sla_fits = (m.is_watertight && m.volume_cm3 > 0. && !triangles.is_empty()).then(|| {
        let center = std::array::from_fn(|i| (f64::from(bmin[i]) + f64::from(bmax[i])) * 0.5);
        solid_moldflow::sla_slicer::supported_poses(
            triangles.iter().flatten().map(|point| point.map(f64::from)), center,
        )
    });

    PartGeometryMetrics {
        bbox_min_mm: bmin,
        bbox_max_mm: bmax,
        bbox_size_mm: size,
        centroid_mm:m.centroid_mm,
        volume_cm3:m.volume_cm3,
        is_watertight:m.is_watertight && m.volume_cm3>0.,
        boundary_edges:Some(m.boundary_edges),
        sla_fits,
        surface_area_cm2:m.surface_area_cm2,
        tri_count:m.tri_count,
        overhang_ratio:m.overhang_ratio,
        is_thin_shell:m.is_thin_shell,
        is_outer_cover,
        is_tiny_hardware:m.is_tiny_hardware,
    }
}

/// Convert the shared estimator result to the UI wire type. Base rates
/// remain undiscounted so that changes of quantity do not compound.
pub fn compute_process_options(
    m: &PartGeometryMetrics,
    _name_hint: &str,
    batch_qty: u32,
) -> (ProcessKind, Vec<ProcessOptionQuote>) {
    let metrics=solid_domain::PartGeometryMetrics{
        bbox_min_mm:m.bbox_min_mm,bbox_max_mm:m.bbox_max_mm,bbox_size_mm:m.bbox_size_mm,
        centroid_mm:m.centroid_mm,volume_cm3:m.volume_cm3,surface_area_cm2:m.surface_area_cm2,
        tri_count:m.tri_count,overhang_ratio:m.overhang_ratio,is_thin_shell:m.is_thin_shell,
        is_watertight:m.is_watertight,is_outer_cover:m.is_outer_cover,is_tiny_hardware:m.is_tiny_hardware,
        boundary_edges:m.boundary_edges.unwrap_or_default(),geometry_sha256:None,mesh_sha256:None,
    };
    let (recommended,options)=solid_ingest::assembly::base_options(&metrics,batch_qty,None);
    let convert=ProcessKind::from;
    let rows=options.into_iter().filter(|q|
        m.is_tiny_hardware || q.process!=solid_domain::ProcessKind::StandardHardware)
        .map(|q|ProcessOptionQuote{
            process:convert(q.process),label:q.label,recommended:q.recommended,
            unit_cost_cny:q.unit_cost_cny,tooling_cost_cny:q.tooling_cost_cny,
            lead_time_label:q.lead_time_label,print_time_min:q.print_time_min,mass_g:q.mass_g,rationale:q.rationale,
        }).collect();
    (convert(recommended),rows)
}

/// Truncation can expose an internal space at the end of a filename.
pub(crate) fn group_label(number: usize, member: &str) -> String {
    let name = member.split_whitespace().collect::<Vec<_>>().join(" ");
    let short = name.chars().filter(|c| !c.is_control()).take(13).collect::<String>();
    if short.trim().is_empty() {format!("组 {number}")} else {format!("组 {number} · {}",short.trim())}
}

/// Use the same source units, component IDs, assembly order and world
/// transforms as the MCP. Only the final GPU mesh format is desktop-specific.
pub fn load_assembly_local(source_path: &Path, batch_qty: u32) -> Result<AssemblyGraph, String> {
    load_assembly_scaled(source_path,batch_qty,1.)
}
pub fn load_assembly_scaled(source_path:&Path,batch_qty:u32,stl_unit_mm:f64)->Result<AssemblyGraph,String>{
    if is_step_path(source_path){return load_step_via_occt_blocking(source_path,batch_qty);}
    let source_sha256=source_digest(source_path)?;
    let (format,_,parts)=solid_ingest::assembly::read_geometry_with_units(source_path,&paths::step_cache_dir(),stl_unit_mm)
        .map_err(|e|e.to_string())?;
    let name=source_path.file_name().unwrap_or_default().to_string_lossy().into_owned();
    build_graph(source_path,batch_qty.max(1),name,format,source_sha256,parts)
}

fn build_graph(source_path:&Path, batch:u32, assembly_name:String, source_format:String,
               loaded_source_sha256: String, raw_parts: Vec<RawPartMesh>) -> Result<AssemblyGraph,String> {
    if raw_parts.is_empty() {
        return Err(format!("模型中未解析到任何有效三角网格: {}", source_path.display()));
    }

    let mut part_ids = std::collections::HashSet::new();
    if raw_parts.iter().any(|p| !part_ids.insert(&p.part_id)
        || p.triangles_mm.is_empty() || !p.triangles_mm.iter().flatten().flatten().all(|&x| (x as f32).is_finite())) {
        return Err("零件标识重复、网格为空或含无效坐标，请检查源模型".into());
    }

    // 1. Compute global assembly bounding box in mm
    let mut ab_min = [f32::INFINITY; 3];
    let mut ab_max = [f32::NEG_INFINITY; 3];
    for rp in &raw_parts {
        for tri in &rp.triangles_mm {
            for p in tri {
                for a in 0..3 {
                    ab_min[a] = ab_min[a].min(p[a] as f32);
                    ab_max[a] = ab_max[a].max(p[a] as f32);
                }
            }
        }
    }
    let ab_center = [
        0.5 * (ab_min[0] + ab_max[0]),
        0.5 * (ab_min[1] + ab_max[1]),
        0.5 * (ab_min[2] + ab_max[2]),
    ];
    let ab_span = (ab_max[0] - ab_min[0])
        .max(ab_max[1] - ab_min[1])
        .max(ab_max[2] - ab_min[2])
        .max(20.0);

    // 2. Bake per-part world-space .meshbin into portable cache dir
    let mut fingerprint = Sha256::new();
    fingerprint.update(b"mesh-v3");
    fingerprint.update(source_path.to_string_lossy().as_bytes());
    for rp in &raw_parts {
        fingerprint.update(rp.part_id.as_bytes());
        fingerprint.update((rp.triangles_mm.len() as u64).to_le_bytes());
        for &x in rp.triangles_mm.iter().flatten().flatten() {
            fingerprint.update((x as f32).to_le_bytes());
        }
    }
    let cache_dir = paths::v2_cache_dir()
        .join(format!("{:x}",fingerprint.finalize()))
        .join("meshes");
    let _ = std::fs::create_dir_all(&cache_dir);

    let part_count = raw_parts.len();
    let mut parts = Vec::with_capacity(part_count);
    for rp in raw_parts {
        let imported = rp.import_metrics();
        let triangles: Vec<_> = rp.triangles_mm.into_iter()
            .map(|tri| tri.map(|p| p.map(|x| x as f32)))
            .collect();
        let metrics = studio_metrics(imported, Some((ab_min, ab_max)), &triangles);
        let mesh = triangles_to_trimesh(&triangles);
        let meshbin_path = cache_dir.join(format!("{}.meshbin", rp.part_id));
        mesh.write_meshbin(&meshbin_path).map_err(|e| format!("无法写入网格 {}：{e}",meshbin_path.display()))?;

        let (mut rec_proc, mut options) = compute_process_options(&metrics, &rp.part_id, batch);
        if part_count==1 && metrics.is_tiny_hardware {
            let mut basis=metrics.clone();
            basis.is_tiny_hardware=false;
            rec_proc=compute_process_options(&basis,&rp.part_id,batch).0;
            for q in &mut options {q.recommended=q.process==rec_proc;}
        }

        // Compute geometric peel vector purely from part centroid vs assembly centroid:
        // Top covers lift strongly along +Z; side outer covers peel outward + slightly upward;
        // internal parts stay anchored (or slight gentle separation).
        let dx = metrics.centroid_mm[0] - ab_center[0];
        let dy = metrics.centroid_mm[1] - ab_center[1];
        let dz = metrics.centroid_mm[2] - ab_center[2];
        let r_xy = (dx * dx + dy * dy).sqrt().max(1.0);
        let is_top_cover = (ab_max[2] - metrics.bbox_max_mm[2]) < (ab_max[2] - ab_min[2]) * 0.22;

        let peel_vector_mm = if part_count == 1 || metrics.is_tiny_hardware {
            [0.0, 0.0, 0.0]
        } else if is_top_cover {
            [dx * 0.12, dy * 0.12, ab_span * 0.36]
        } else if metrics.is_outer_cover {
            [
                (dx / r_xy) * ab_span * 0.22,
                (dy / r_xy) * ab_span * 0.22,
                (dz.max(0.0) * 0.25) + ab_span * 0.14,
            ]
        } else {
            // Subtle radial breathing when exploded so interior parts remain crisp & clickable
            [(dx / r_xy) * ab_span * 0.05, (dy / r_xy) * ab_span * 0.05, dz * 0.04]
        };

        // A recommendation is never an operator's signature.
        let decision_state = DecisionState::Pending;

        let mat_tint = match rec_proc {
            ProcessKind::Cnc => [0.68, 0.72, 0.78, 1.0],
            ProcessKind::Mold => [0.76, 0.78, 0.82, 1.0],
            ProcessKind::SlsMjf => [0.42, 0.45, 0.50, 1.0],
            ProcessKind::Sla => [0.62, 0.64, 0.70, 1.0],
            ProcessKind::StandardHardware => [0.56, 0.59, 0.64, 1.0],
            ProcessKind::Fdm => [0.46, 0.49, 0.54, 1.0],
        };

        let mut node = PartNode {
            part_id: rp.part_id,
            display_name: rp.display_name,
            parent_id: rp.parent_id,
            source_mesh_path: rp.source_mesh_path,
            meshbin_path: meshbin_path.display().to_string(),
            fill_quote:None,
            mold_capacity:solid_domain::mold_inputs::ToolMetal::Alu7075.capacity(1),
            current_price:None,
            unit_id: String::new(),
            metrics,
            peel_vector_mm,
            peeled: is_top_cover,
            recommended_process: rec_proc,
            assigned_process: rec_proc,
            decision_state,
            options,
            rgba_process: rec_proc.rgba(),
            rgba_progress: decision_state.rgba(),
            rgba_material: mat_tint,
        };
        node.refresh_colors();
        parts.push(node);
    }

    // These rows group candidates for display. A shared process alone
    // does not mean separate parts must be manufactured together.
    let unit_specs = [
        (ProcessKind::Mold, "unit_mold"),
        (ProcessKind::Cnc, "unit_cnc"),
        (ProcessKind::SlsMjf, "unit_sls"),
        (ProcessKind::Fdm, "unit_fdm"),
        (ProcessKind::Sla, "unit_sla"),
        (ProcessKind::StandardHardware, "unit_std"),
    ];

    let mut units = Vec::new();
    for (proc, uid) in unit_specs {
        let member_ids: Vec<String> = parts
            .iter()
            .filter(|p| p.assigned_process == proc)
            .map(|p| p.part_id.clone())
            .collect();
        if member_ids.is_empty() {
            continue;
        }
        for p in &mut parts {
            if p.assigned_process == proc {
                p.unit_id = uid.to_string();
            }
        }
        // A name survives process changes, mixed assignments, and splits.
        // Use a neutral identifier and a real member instead of a guess
        // about function, stock material, or manufacturing process.
        let first=parts.iter().find(|p|p.part_id==member_ids[0]).unwrap();
        let label=if proc==ProcessKind::StandardHardware { "外购件".into() }
            else { group_label(units.len()+1, &first.display_name) };
        units.push(ManufacturingUnit {
            unit_id: uid.to_string(),
            display_name: label,
            locked_indivisible: false,
            process: proc,
            part_ids: member_ids,
            ..Default::default()
        });
    }

    let mut graph = AssemblyGraph {
        schema_version: "2.0".to_string(),
        source_path: source_path.display().to_string(),
        loaded_source_sha256,
        source_format,
        assembly_name,
        batch_qty: batch,
        bbox_min_mm: ab_min,
        bbox_max_mm: ab_max,
        color_mode: ColorCodeMode::Process,
        view_mode: if parts.len() == 1 { PeelViewMode::Full } else { PeelViewMode::Peel },
        peel_factor: if parts.len() == 1 { 0.0 } else { 0.45 },
        parts,
        units,
        rollup: Default::default(),
    };
    graph.recompute_rollup();
    Ok(graph)
}

/// Normalize a user-supplied path from CLI, pasted text input, or Finder:
/// trims whitespace/newlines, strips matching surrounding quotes, expands leading `~`/`~/`,
/// and unescapes shell `\ ` spaces when appropriate.
pub fn normalize_user_path(raw: &str) -> PathBuf {
    let mut s = raw.trim();
    if s.len() >= 2
        && ((s.starts_with('"') && s.ends_with('"')) || (s.starts_with('\'') && s.ends_with('\'')))
    {
        s = s[1..s.len() - 1].trim();
    }

    let expanded = if let Some(path) = paths::workspace_input(s) {
        path
    } else if s == "~" {
        paths::input_home().unwrap_or_else(|| PathBuf::from(s))
    } else if let Some(tail) = s.strip_prefix("~/") {
        if let Some(home) = paths::input_home() {
            home.join(tail)
        } else {
            PathBuf::from(s)
        }
    } else {
        PathBuf::from(s)
    };

    if expanded.exists() {
        return expanded;
    }
    let exp_str = expanded.to_string_lossy();
    if exp_str.contains("\\ ") {
        let unescaped = PathBuf::from(exp_str.replace("\\ ", " "));
        if unescaped.exists() {
            return unescaped;
        }
    }
    expanded
}

pub use solid_ingest::assembly::resolve_urdf_mesh_local as resolve_urdf_mesh_path;
pub use solid_ingest::assembly::has_local_visuals as urdf_has_local_meshes;
pub use solid_ingest::assembly::has_local_visuals as urdf_is_loadable;

pub fn source_digest(path:&Path)->Result<String,String>{
    solid_ingest::assembly::source_sha256(path).map_err(|e|e.to_string())
}

pub fn sanitize_id(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len());
    for ch in raw.chars() {
        if ch.is_ascii_alphanumeric() || ch == '_' || ch == '-' {
            out.push(ch.to_ascii_lowercase());
        } else if ch == ' ' || ch == '.' {
            out.push('_');
        }
    }
    if out.is_empty() {
        "part".to_string()
    } else {
        out
    }
}

pub fn prettify_name(raw: &str) -> String {
    let cleaned = raw.trim().replace('_', " ");
    if cleaned.is_empty() {
        "Part".to_string()
    } else {
        cleaned
    }
}

/// Generate a sleek 3-part mechanical STL (beveled upper gimbal hood cover + connected L-shaped
/// overhang motor mount bracket + round cylindrical M3 washer with a real center bore hole)
/// purely for zero-hardcoding tests and Hub sample generation.
pub fn write_synthetic_test_assembly_stl(path: &Path) -> std::io::Result<()> {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    std::fs::write(path, gimbal_sample())
}

/// Do not overwrite a changed sample (or a symlink to another document).
pub(super) fn create_gimbal_sample(dir:&Path)->std::io::Result<std::path::PathBuf>{
    use std::{fs,io::Write};
    fs::create_dir_all(dir)?;
    let bytes=gimbal_sample();
    for i in 0u64.. {
        let suffix=if i==0{String::new()}else{format!("_{i}")};
        let path=dir.join(format!("universal_gimbal_3part{suffix}.stl"));
        match fs::File::create_new(&path) {
            Ok(mut file)=>{file.write_all(&bytes)?;file.sync_all()?;return Ok(path)},
            Err(err) if err.kind()==std::io::ErrorKind::AlreadyExists=>{
                if fs::symlink_metadata(&path).is_ok_and(|m|m.is_file() && m.len()==bytes.len() as u64)
                    && fs::read(&path).is_ok_and(|b|b==bytes){return Ok(path)}
            }
            Err(err)=>return Err(err)
        }
    }
    unreachable!()
}

fn gimbal_sample()->Vec<u8>{
    let mut tris: Vec<[[f32; 3]; 3]> = Vec::new();
    // 1. Beveled upper gimbal hood cover (206 x 154 x 42 mm -> auto-classified emerald Mold!)
    push_beveled_hood_tris(&mut tris);
    // 2. Single connected L-shaped motor mount bracket with a horizontal overhang arm (74 x 48 x 28 mm -> FDM!)
    push_l_bracket_tris(&mut tris);
    // 3. Cylindrical round M3 washer with real center bore hole (OD=11 mm, ID=4 mm, H=1.4 mm -> StandardHardware!)
    push_round_washer_tris(&mut tris, [58.0, 32.0], 5.5, 2.0, 0.0, 1.4, 24);

    let mut buf = Vec::with_capacity(84 + tris.len() * 50);
    let mut header = [0u8; 80];
    let tag = b"solid-studio universal 3-part gimbal assembly (mm)";
    header[..tag.len()].copy_from_slice(tag);
    buf.extend_from_slice(&header);
    buf.extend_from_slice(&(tris.len() as u32).to_le_bytes());
    for tri in tris {
        buf.extend_from_slice(&[0u8; 12]);
        for p in tri {
            for c in p {
                buf.extend_from_slice(&c.to_le_bytes());
            }
        }
        buf.extend_from_slice(&0u16.to_le_bytes());
    }
    buf
}

fn push_beveled_hood_tris(out: &mut Vec<[[f32; 3]; 3]>) {
    let (x0, x1, y0, y1) = (-103.0f32, 103.0f32, -77.0f32, 77.0f32);
    let (tx0, tx1, ty0, ty1) = (-88.0f32, 88.0f32, -64.0f32, 64.0f32);
    let (z0, z1, z2) = (36.0f32, 62.0f32, 78.0f32);
    let mut quad = |a: [f32; 3], b: [f32; 3], c: [f32; 3], d: [f32; 3]| {
        out.push([a, b, c]);
        out.push([a, c, d]);
    };
    quad([x0, y1, z0], [x1, y1, z0], [x1, y0, z0], [x0, y0, z0]);
    quad([tx0, ty0, z2], [tx1, ty0, z2], [tx1, ty1, z2], [tx0, ty1, z2]);
    quad([x0, y0, z0], [x1, y0, z0], [x1, y0, z1], [x0, y0, z1]);
    quad([x1, y1, z0], [x0, y1, z0], [x0, y1, z1], [x1, y1, z1]);
    quad([x0, y1, z0], [x0, y0, z0], [x0, y0, z1], [x0, y1, z1]);
    quad([x1, y0, z0], [x1, y1, z0], [x1, y1, z1], [x1, y0, z1]);
    quad([x0, y0, z1], [x1, y0, z1], [tx1, ty0, z2], [tx0, ty0, z2]);
    quad([x1, y1, z1], [x0, y1, z1], [tx0, ty1, z2], [tx1, ty1, z2]);
    quad([x0, y1, z1], [x0, y0, z1], [tx0, ty0, z2], [tx0, ty1, z2]);
    quad([x1, y0, z1], [x1, y1, z1], [tx1, ty1, z2], [tx1, ty0, z2]);
}

/// Watertight cylindrical washer ring with a real center bore hole.
fn push_round_washer_tris(
    out: &mut Vec<[[f32; 3]; 3]>,
    center: [f32; 2],
    ro: f32,
    ri: f32,
    z0: f32,
    z1: f32,
    sides: usize,
) {
    let mut quad = |a: [f32; 3], b: [f32; 3], c: [f32; 3], d: [f32; 3]| {
        out.push([a, b, c]);
        out.push([a, c, d]);
    };
    for i in 0..sides {
        let a0 = std::f32::consts::TAU * i as f32 / sides as f32;
        let a1 = std::f32::consts::TAU * ((i + 1) % sides) as f32 / sides as f32;
        let (s0, c0) = a0.sin_cos();
        let (s1, c1) = a1.sin_cos();
        let po0b = [center[0] + ro * c0, center[1] + ro * s0, z0];
        let po1b = [center[0] + ro * c1, center[1] + ro * s1, z0];
        let po0t = [center[0] + ro * c0, center[1] + ro * s0, z1];
        let po1t = [center[0] + ro * c1, center[1] + ro * s1, z1];
        let pi0b = [center[0] + ri * c0, center[1] + ri * s0, z0];
        let pi1b = [center[0] + ri * c1, center[1] + ri * s1, z0];
        let pi0t = [center[0] + ri * c0, center[1] + ri * s0, z1];
        let pi1t = [center[0] + ri * c1, center[1] + ri * s1, z1];
        quad(po0b, po1b, po1t, po0t);
        quad(pi1b, pi0b, pi0t, pi1t);
        quad(pi0t, po0t, po1t, pi1t);
        quad(po0b, pi0b, pi1b, po1b);
    }
}

/// Watertight manifold L-bracket with a genuine horizontal overhang arm (74 x 48 x 28 mm).
fn push_l_bracket_tris(out: &mut Vec<[[f32; 3]; 3]>) {
    let x0 = -34.0f32;
    let x1 = 16.0f32;
    let x2 = 42.0f32;
    let y0 = -24.0f32;
    let y1 = 24.0f32;
    let z0 = 0.0f32;
    let z1 = 16.0f32;
    let z2 = 28.0f32;

    let mut quad = |a: [f32; 3], b: [f32; 3], c: [f32; 3], d: [f32; 3]| {
        out.push([a, b, c]);
        out.push([a, c, d]);
    };
    quad([x0, y0, z2], [x2, y0, z2], [x2, y1, z2], [x0, y1, z2]);
    quad([x0, y1, z0], [x1, y1, z0], [x1, y0, z0], [x0, y0, z0]);
    quad([x1, y1, z1], [x2, y1, z1], [x2, y0, z1], [x1, y0, z1]);
    quad([x0, y1, z0], [x0, y0, z0], [x0, y0, z2], [x0, y1, z2]);
    quad([x1, y0, z0], [x1, y1, z0], [x1, y1, z1], [x1, y0, z1]);
    quad([x2, y0, z1], [x2, y1, z1], [x2, y1, z2], [x2, y0, z2]);
    // Split the side faces along the diagonal ending at the re-entrant
    // corner. An unsplit long edge along z1 leaves two open T-junctions.
    quad([x0,y0,z0], [x1,y0,z0], [x1,y0,z1], [x0,y0,z2]);
    quad([x0,y0,z2], [x1,y0,z1], [x2,y0,z1], [x2,y0,z2]);
    quad([x0,y1,z2], [x1,y1,z1], [x1,y1,z0], [x0,y1,z0]);
    quad([x2,y1,z2], [x2,y1,z1], [x1,y1,z1], [x0,y1,z2]);
}

// =========================================================================
// v2.3 Native `.stp / .step` OCCT Importer, Cache & Real DFM B-Rep Exporter
// =========================================================================

pub fn is_step_path(p: &Path) -> bool {
    p.extension()
        .and_then(|e| e.to_str())
        .is_some_and(|e| e.eq_ignore_ascii_case("stp") || e.eq_ignore_ascii_case("step"))
}

fn step_graph(path:&Path, batch:u32, result:solid_geometry::step::Tessellation) -> Result<AssemblyGraph,String>{
    let raw = solid_ingest::assembly::step_parts(&result.manifest).map_err(|e| e.to_string())?;
    build_graph(path,batch.max(1),path.file_name().unwrap_or_default().to_string_lossy().into_owned(),"step".into(),result.manifest.input_sha256,raw)
}

/// Reuse only the files covered by this source and converter's verified manifest.
pub fn try_load_cached_step_assembly(path:&Path,batch:u32)->Option<Result<AssemblyGraph,String>>{
    let tess=solid_geometry::step::cached(&paths::resolve_occt_cli_bin()?,path,
        &paths::step_cache_dir(),solid_geometry::step::DEFAULT_DEFLECTION)?;
    Some(step_graph(path,batch,tess))
}

pub fn load_step_via_occt_blocking(path:&Path,batch:u32)->Result<AssemblyGraph,String>{
    let bin=paths::resolve_occt_cli_bin().ok_or("解析 STEP 需要可用的 solid-occt-cli 和 OCCT 运行库")?;
    let tess=solid_geometry::step::tessellate(&bin,path,&paths::step_cache_dir(),
        solid_geometry::step::DEFAULT_DEFLECTION)?;
    step_graph(path,batch,tess)
}

pub fn write_checked_stl(path:&Path,tris:&[solid_geometry::Triangle])->Result<(),String>{
    use std::io::{BufWriter,Write};
    let file=std::fs::File::create_new(path).map_err(|e|e.to_string())?;
    let mut out=BufWriter::new(file);
    let mut header=[0_u8;84];
    header[80..84].copy_from_slice(&u32::try_from(tris.len()).map_err(|e|e.to_string())?.to_le_bytes());
    out.write_all(&header).map_err(|e|e.to_string())?;
    for tri in tris{
        let mut bytes=[0_u8;50];
        for (i,p) in tri.iter().flatten().enumerate(){bytes[12+i*4..16+i*4].copy_from_slice(&p.to_le_bytes());}
        out.write_all(&bytes).map_err(|e|e.to_string())?;
    }
    out.flush().map_err(|e|e.to_string())?;
    if parse_stl_triangles(path)?!=tris{return Err("重读 STL 不匹配".into());}
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hashed_mesh_snapshot_matches_solver_units_and_rejects_bad_sm3d() {
        use solid_ingest::indexed_mesh::decode_mm;
        let file = std::env::temp_dir().join("studio-snapshot.meshbin");
        let mut bytes = vec![0u8; 84];
        bytes[..4].copy_from_slice(b"SM3D");
        bytes[8] = 1;
        bytes[12..16].copy_from_slice(&0.25f32.to_le_bytes());
        for version in [1, 2] {
            bytes[4] = version;
            std::fs::write(&file, &bytes).unwrap();
            let (mesh, digest) = TriMesh::read_hashed_meshbin(&file).unwrap();
            assert_eq!(digest, digest_bytes(&bytes));
            assert_eq!(mesh.positions[0][0] as f64, decode_mm(&bytes).unwrap()[0][0][0]);
            assert_eq!(mesh.positions[0][0], if version == 1 { 250. } else { 0.25 });
        }
        std::fs::remove_file(file).unwrap();
        let invalid = |data: &[u8]| {
            assert!(TriMesh::decode_meshbin(data).is_none() && decode_mm(data).is_err());
        };
        invalid(&bytes[..83]);
        bytes.push(0);
        invalid(&bytes);
        bytes.pop();
        bytes[4] = 3;
        invalid(&bytes);
        bytes[4] = 2;
        bytes[12..16].copy_from_slice(&f32::NAN.to_le_bytes());
        invalid(&bytes);
        bytes[8] = 0;
        invalid(&bytes[..12]);
    }

    #[test]
    fn import_rejects_seams_hidden_or_created_by_single_precision_storage() {
        let a = [200.000049, 0., 0.];
        let b = [210., 0., 0.];
        let c = [200., 10., 0.];
        let d = [200., 0., 10.];
        let mut raw = RawPartMesh {
            part_id: "seam".into(), display_name: "Seam".into(), parent_id: None,
            source_mesh_path: String::new(), rgba_material: [1.; 4],
            triangles_mm: vec![[a,c,b], [a,b,d], [a,d,c], [b,c,d]],
        };
        let source = |p: &RawPartMesh| {
            solid_ingest::assembly::compute_part_metrics(&p.triangles_mm, "seam", "")
        };
        let packed = |p: &RawPartMesh| {
            let tris: Vec<_> = p.triangles_mm.iter().map(|t| t.map(|v| v.map(|x| x as f32))).collect();
            compute_part_metrics(&tris, "seam", None)
        };
        let graph = |part| build_graph(Path::new("seam.stl"), 1, "seam".into(),
            "stl".into(), String::new(), vec![part]).unwrap().parts.remove(0).metrics;
        assert!(graph(raw.clone()).is_watertight);

        // These two points pack to the same float but lie on opposite sides of a grid line.
        raw.triangles_mm[0][0][0] = 200.000051;
        assert!(packed(&raw).is_watertight);
        let measured = graph(raw.clone());
        assert!(!measured.is_watertight);
        assert_eq!(measured.boundary_edges, Some(source(&raw).boundary_edges));
        assert_eq!(measured.volume_cm3, 0.);

        // On the far side, a point pair on the same grid cell splits after storage.
        raw.triangles_mm[1][0][0] = 200.000058;
        raw.triangles_mm[2][0][0] = 200.000058;
        assert!(source(&raw).is_watertight);
        let stored = packed(&raw);
        assert!(!stored.is_watertight);
        let measured = graph(raw);
        assert!(!measured.is_watertight);
        assert_eq!(measured.boundary_edges, stored.boundary_edges);
        assert_eq!(measured.volume_cm3, 0.);
    }

    #[test]
    fn normalize_user_path_handles_tilde_quotes_and_whitespace() {
        let selection = paths::solidworks_home().join("projects/试制 A/example.stl");
        let alias = "$SOLIDWORKS_HOME/projects/试制 A/example.stl";
        assert_eq!(normalize_user_path(alias), selection);
        assert_eq!(normalize_user_path(&paths::document_input(&selection)), selection);
        assert!(paths::workspace_input("$HOME/foo").is_none());
        assert!(paths::workspace_input("$SOLIDWORKS_HOME_OTHER/foo").is_none());
        assert!(paths::workspace_input("$SOLIDWORKS_HOME/../foo").is_none());
        if std::env::var_os("SOLID_ISOLATED_WORKSPACE").is_some() {
            assert_eq!(paths::document_input(&selection), alias);
            assert_eq!(paths::diagnostic(&format!("error: {}",selection.display())),format!("error: {alias}"));
        }
        if let Some(home) = paths::input_home() {
            assert_eq!(normalize_user_path("  ~/demo/part.stl \r\n"), home.join("demo/part.stl"));
            assert_eq!(normalize_user_path("'~/demo/part.stl'"), home.join("demo/part.stl"));
            assert_eq!(normalize_user_path("\"~/demo/part.stl\""), home.join("demo/part.stl"));
            assert_eq!(normalize_user_path("~"), home);
        }
        let dir = std::env::temp_dir().join("solid_studio_v211_space dir");
        let _ = std::fs::create_dir_all(&dir);
        let f = dir.join("bracket.stl");
        write_synthetic_test_assembly_stl(&f).unwrap();
        let escaped = f.display().to_string().replace(' ', "\\ ");
        assert_eq!(normalize_user_path(&format!("  \"{escaped}\"  ")), f);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn urdf_has_local_meshes_filters_orphans_and_supports_all_mesh_formats() {
        let base = std::env::temp_dir().join("solid_studio_v211_urdf_test");
        let _ = std::fs::remove_dir_all(&base);

        // 1. Orphan URDF without meshes/ -> must return false
        let orphan_dir = base.join("orphan_bot");
        std::fs::create_dir_all(&orphan_dir).unwrap();
        let orphan_urdf = orphan_dir.join("orphan.urdf");
        std::fs::write(
            &orphan_urdf,
            r#"<robot name="orphan"><link name="chassis"><visual><geometry><mesh filename="meshes/visual/chassis.stl"/></geometry></visual></link></robot>"#,
        )
        .unwrap();
        assert!(!urdf_has_local_meshes(&orphan_urdf));

        // 2. Valid URDF with XML comment + relative meshes/ + uppercase .STL + triple-slash package:///
        let good_dir = base.join("rover_bot");
        std::fs::create_dir_all(good_dir.join("meshes/visual")).unwrap();
        std::fs::create_dir_all(good_dir.join("assets")).unwrap();
        let stl_a = good_dir.join("meshes/visual/chassis_part.STL");
        let stl_b = good_dir.join("assets/front_cap.stl");
        write_synthetic_test_assembly_stl(&stl_a).unwrap();
        write_synthetic_test_assembly_stl(&stl_b).unwrap();

        let good_urdf = good_dir.join("rover.urdf");
        std::fs::write(
            &good_urdf,
            r#"<robot name="rover">
              <!-- <link name="ghost_link"><visual><geometry><mesh filename="meshes/nonexistent.stl"/></geometry></visual></link> -->
              <link name="chassis_link"><visual><geometry><mesh filename="meshes/visual/chassis_part.stl"/></geometry></visual></link>
              <link name="cap_link"><visual><geometry><mesh filename="package:///front_cap.stl"/></geometry></visual></link>
            </robot>"#,
        )
        .unwrap();
        source_digest(&good_urdf).expect("resolve references in rover.urdf");
        assert!(urdf_has_local_meshes(&good_urdf));
        assert!(urdf_is_loadable(&good_urdf));
        let graph = load_assembly_local(&good_urdf, 200).expect("load URDF with comments, .STL, and package:///");
        assert_eq!(graph.parts.len(), 2, "commented link ignored; both real links loaded");
        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn universal_loader_splits_synthetic_stl_and_detects_tiny_washer() {
        let tmp = std::env::temp_dir().join("solid_studio_v2_test_gimbal.stl");
        write_synthetic_test_assembly_stl(&tmp).unwrap();
        let graph = load_assembly_local(&tmp, 200).expect("should load arbitrary multi-part STL");
        assert_eq!(graph.parts.len(), 3, "housing + bracket + tiny M3 washer");
        assert!(
            graph.parts.iter().any(|p| p.metrics.is_tiny_hardware && p.assigned_process == ProcessKind::StandardHardware),
            "tiny M3 washer must be auto-classified as StandardHardware"
        );
        assert!(graph.rollup.total_parts == 3);
        let _ = std::fs::remove_file(&tmp);
    }

    #[test]
    fn incomplete_step_manifest_is_rejected_and_mesh_export_writes_valid_stl() {
        let base = std::env::temp_dir().join("solid_studio_v23_step_cache_test");
        let _ = std::fs::remove_dir_all(&base);
        std::fs::create_dir_all(&base).unwrap();

        let fake_stp = base.join("bracket_housing.stp");
        std::fs::write(&fake_stp, "ISO-10303-21;\nEND-ISO-10303-21;\n").unwrap();
        assert!(is_step_path(&fake_stp));

        // Populate deterministic step_cache subdir with a synthetic STL + step_assembly.json manifest
        let cache = base.join("old");
        std::fs::create_dir_all(&cache).unwrap();
        let cached_stl = cache.join("bracket_housing.stl");
        write_synthetic_test_assembly_stl(&cached_stl).unwrap();
        std::fs::write(
            cache.join("step_assembly.json"),
            format!(
                "{{\"parts\":[{{\"stl_path\":\"{}\"}}]}}",
                cached_stl.display()
            ),
        )
        .unwrap();

        assert!(try_load_cached_step_assembly(&fake_stp, 200).is_none());
        assert!(solid_geometry::step::cached(&fake_stp,&fake_stp,&cache,0.35).is_none());
        let graph = load_assembly_local(&cached_stl,200).unwrap();
        assert_eq!(graph.parts.len(), 3);

        let mesh=TriMesh::read_meshbin(Path::new(&graph.parts[0].meshbin_path)).unwrap();
        let tris=mesh.indices.chunks_exact(3).map(|t|[0,1,2].map(|i:usize|mesh.positions[t[i] as usize])).collect::<Vec<_>>();
        let exported=base.join("design.stl");
        write_checked_stl(&exported,&tris).unwrap();
        assert_eq!(parse_stl_triangles(&exported).unwrap(),tris);

        let _ = std::fs::remove_dir_all(&cache);
        let _ = std::fs::remove_dir_all(&base);
    }
}
