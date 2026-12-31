//! Pure-Rust Phase 1-5 CAD/CAM/DFM/Interop kernel endpoints exposed via `solid-mcp`
//! (Caller #4 parity with Makepad UI, Codex `dynamicTools`, and AGY/Octos `studio-action`).

use super::*;
use solid_domain::solid_geometry::{
    brep_step,
    cad_ops::{self, CadOp},
    cnc_cam::{self, CncCamRequest, CncMaterial, PostProcessor},
    drawing_2d::{self, Drawing2dRequest},
    interop::{self, InteropPart},
    kinematics, measure,
    mold_dfm::{self, MoldDfmRequest},
    repair::{self, RepairOptions, RepairStrategy},
    sheet_metal::{self, SheetMaterial, SheetMetalRequest},
    vacuum_casting::{self, VacuumCastRequest, VacuumResin},
    Triangle,
};

fn read_triangles_from_path(path: &Path) -> Result<Vec<Triangle>, String> {
    let ext = path
        .extension()
        .and_then(|e| e.to_str())
        .unwrap_or("")
        .to_ascii_lowercase();
    let tris64 = if ext == "meshbin" {
        solid_ingest::indexed_mesh::read_mm(path)?
    } else {
        let bytes =
            std::fs::read(path).map_err(|e| format!("Failed to read mesh {}: {e}", path.display()))?;
        solid_ingest::assembly::parse_stl_triangles(&bytes)
            .map_err(|e| format!("Failed to parse STL {}: {e}", path.display()))?
    };
    Ok(tris64
        .into_iter()
        .map(|t| t.map(|p| [p[0] as f32, p[1] as f32, p[2] as f32]))
        .collect())
}

fn kernel_slug(raw: &str) -> String {
    let s = solid_domain::delivery_slug(raw);
    if s.is_empty() {
        "part".to_string()
    } else {
        s
    }
}

#[derive(Deserialize)]
struct RepairArgs<'a> {
    part_id: Option<&'a str>,
    mesh_path: Option<PathBuf>,
    strategy: Option<&'a str>,
    output_stl: Option<PathBuf>,
}

#[derive(Deserialize)]
struct MeasureArgs<'a> {
    mode: Option<&'a str>,
    part_id: Option<&'a str>,
    other_part_id: Option<&'a str>,
    mesh_path: Option<PathBuf>,
    tolerance_mm: Option<f32>,
}

#[derive(Deserialize)]
struct DirectEditArgs<'a> {
    part_id: Option<&'a str>,
    mesh_path: Option<PathBuf>,
    ops: Vec<CadOp>,
    output_stl: Option<PathBuf>,
}

#[derive(Deserialize)]
struct CncAfrGcodeArgs<'a> {
    part_id: Option<&'a str>,
    mesh_path: Option<PathBuf>,
    mode: Option<&'a str>,
    material: Option<&'a str>,
    post: Option<&'a str>,
    tool_diameter_mm: Option<f32>,
    out_dir: Option<PathBuf>,
}

#[derive(Deserialize)]
struct MoldDeepDfmArgs<'a> {
    part_id: Option<&'a str>,
    mesh_path: Option<PathBuf>,
    pull_axis: Option<&'a str>,
    min_draft_deg: Option<f32>,
    shrink_pct: Option<f32>,
}

#[derive(Deserialize)]
struct SheetMetalArgs<'a> {
    part_id: Option<&'a str>,
    mesh_path: Option<PathBuf>,
    material: Option<&'a str>,
    thickness_mm: Option<f32>,
    bend_radius_mm: Option<f32>,
    batch_qty: Option<u32>,
    out_dir: Option<PathBuf>,
}

#[derive(Deserialize)]
struct VacuumCastArgs<'a> {
    part_id: Option<&'a str>,
    mesh_path: Option<PathBuf>,
    resin: Option<&'a str>,
    batch_qty: Option<u32>,
}

#[derive(Deserialize)]
struct DrawingInteropArgs<'a> {
    part_id: Option<&'a str>,
    mesh_path: Option<PathBuf>,
    mode: Option<&'a str>,
    format: Option<&'a str>,
    section_axis: Option<&'a str>,
    surface_ra_um: Option<f32>,
    general_tolerance: Option<&'a str>,
    material_label: Option<&'a str>,
    process_label: Option<&'a str>,
    out_dir: Option<PathBuf>,
}

#[derive(Deserialize)]
struct BrepStepArgs<'a> {
    part_id: Option<&'a str>,
    mesh_path: Option<PathBuf>,
    out_dir: Option<PathBuf>,
}

#[derive(Deserialize)]
struct KinematicsSweepArgs<'a> {
    path: Option<PathBuf>,
    mode: Option<&'a str>,
    joint: Option<&'a str>,
    steps: Option<usize>,
    poses: Option<std::collections::HashMap<String, f64>>,
}

#[derive(Deserialize)]
struct KinematicsPoseFeaArgs {
    path: Option<PathBuf>,
    poses: Option<std::collections::HashMap<String, f64>>,
    payload_kg: Option<f64>,
}

#[derive(Deserialize)]
struct LiveTwinCallArgs<'a> {
    cmd: Option<&'a str>,
    tool: Option<&'a str>,
    arguments: Option<Value>,
    source: Option<&'a str>,
    joint_states: Option<Value>,
    endpoint_path: Option<PathBuf>,
}

impl McpServer {
    fn resolve_kernel_mesh(
        &self,
        part_id: Option<&str>,
        mesh_path: Option<&Path>,
    ) -> Result<(String, Vec<Triangle>), ToolError> {
        if let Some(path) = mesh_path {
            let label = part_id
                .filter(|s| !s.trim().is_empty())
                .map(str::to_string)
                .unwrap_or_else(|| {
                    path.file_stem()
                        .and_then(|s| s.to_str())
                        .unwrap_or("part")
                        .to_string()
                });
            let tris = read_triangles_from_path(path)?;
            return Ok((label, tris));
        }
        let asm = self
            .session
            .assembly
            .as_ref()
            .ok_or("No active assembly loaded; supply mesh_path or call cad_load_assembly first")?;
        let part = if let Some(pid) = part_id.filter(|s| !s.trim().is_empty()) {
            asm.parts
                .iter()
                .find(|p| p.part_id == pid)
                .ok_or_else(|| format!("Part '{pid}' not found in active assembly"))?
        } else {
            asm.parts.first().ok_or("Active assembly contains no parts")?
        };
        let tris = read_triangles_from_path(Path::new(&part.meshbin_path))?;
        Ok((part.part_id.clone(), tris))
    }

    pub(super) fn geometry_repair_watertight(&mut self, args: &Value) -> Result<Value, ToolError> {
        let req: RepairArgs = input(args)?;
        let (label, tris) = self.resolve_kernel_mesh(req.part_id, req.mesh_path.as_deref())?;
        let strategy = match req
            .strategy
            .unwrap_or("auto")
            .trim()
            .to_ascii_lowercase()
            .as_str()
        {
            "stitch" | "topology" => RepairStrategy::TopologyOnly,
            "voxel" | "remesh" => RepairStrategy::VoxelRemesh,
            _ => RepairStrategy::Auto,
        };
        let res = repair::repair_mesh(
            &tris,
            RepairOptions {
                strategy,
                ..Default::default()
            },
        )?;
        let mut written_stl: Option<String> = None;
        if let Some(out) = req.output_stl {
            if let Some(parent) = out.parent() {
                std::fs::create_dir_all(parent).map_err(|e| e.to_string())?;
            }
            let stl_bytes = interop::export_stl_binary(&res.triangles, &label, 1.0)?;
            std::fs::write(&out, stl_bytes).map_err(|e| e.to_string())?;
            written_stl = Some(out.display().to_string());
        }
        Ok(json!({
            "part_id": label,
            "method": res.method,
            "steps_applied": res.steps_applied,
            "before": res.before,
            "after": res.after,
            "repaired_watertight": res.after.is_watertight,
            "triangle_count": res.triangles.len(),
            "output_stl": written_stl,
        }))
    }

    pub(super) fn geometry_measure_and_interference(
        &mut self,
        args: &Value,
    ) -> Result<Value, ToolError> {
        let req: MeasureArgs = input(args)?;
        let mode = req
            .mode
            .unwrap_or("part_dimensions")
            .trim()
            .to_ascii_lowercase();
        let tol = req.tolerance_mm.unwrap_or(0.1).max(0.0);
        match mode.as_str() {
            "assembly_interference" | "interference" => {
                let asm = self
                    .session
                    .assembly
                    .as_ref()
                    .ok_or("No active assembly loaded; call cad_load_assembly first")?;
                let mut meshes = Vec::with_capacity(asm.parts.len());
                for p in &asm.parts {
                    if let Ok(t) = read_triangles_from_path(Path::new(&p.meshbin_path)) {
                        meshes.push((p.part_id.clone(), t));
                    }
                }
                let rep = measure::check_assembly_interference(&meshes, tol);
                serde_json::to_value(rep).map_err(|e| e.to_string().into())
            }
            "pair_distance" | "clearance" => {
                let (a_id, ta) =
                    self.resolve_kernel_mesh(req.part_id, req.mesh_path.as_deref())?;
                let b_id_str = req
                    .other_part_id
                    .filter(|s| !s.trim().is_empty())
                    .ok_or("other_part_id is required when mode is pair_distance")?;
                let (b_id, tb) = self.resolve_kernel_mesh(Some(b_id_str), None)?;
                let rep = measure::measure_pair(&a_id, &ta, &b_id, &tb, tol);
                serde_json::to_value(rep).map_err(|e| e.to_string().into())
            }
            _ => {
                let (label, tris) =
                    self.resolve_kernel_mesh(req.part_id, req.mesh_path.as_deref())?;
                let rep = measure::measure_part(&label, &tris);
                serde_json::to_value(rep).map_err(|e| e.to_string().into())
            }
        }
    }

    pub(super) fn geometry_direct_edit(&mut self, args: &Value) -> Result<Value, ToolError> {
        let req: DirectEditArgs = input(args)?;
        if req.ops.is_empty() {
            return Err("ops must contain at least one CadOp".into());
        }
        let (label, tris) = self.resolve_kernel_mesh(req.part_id, req.mesh_path.as_deref())?;
        let res = cad_ops::apply_cad_ops(&tris, &req.ops)?;
        let meas = measure::measure_part(&label, &res.triangles);
        let mut written_stl: Option<String> = None;
        if let Some(out) = req.output_stl {
            if let Some(parent) = out.parent() {
                std::fs::create_dir_all(parent).map_err(|e| e.to_string())?;
            }
            let stl_bytes = interop::export_stl_binary(&res.triangles, &label, 1.0)?;
            std::fs::write(&out, stl_bytes).map_err(|e| e.to_string())?;
            written_stl = Some(out.display().to_string());
        }
        Ok(json!({
            "part_id": label,
            "method": res.method,
            "summary": res.summary,
            "triangle_count": res.triangles.len(),
            "bbox_size_mm": meas.dims_mm,
            "volume_cm3": meas.volume_cm3,
            "is_watertight": meas.is_watertight,
            "output_stl": written_stl,
        }))
    }

    pub(super) fn cnc_afr_and_gcode(&mut self, args: &Value) -> Result<Value, ToolError> {
        let req: CncAfrGcodeArgs = input(args)?;
        let (label, tris) = self.resolve_kernel_mesh(req.part_id, req.mesh_path.as_deref())?;
        let material = CncMaterial::parse_loose(req.material.unwrap_or("al6061"));
        let tool_dia = req.tool_diameter_mm.unwrap_or(6.0).clamp(0.5, 50.0);
        let mode = req.mode.unwrap_or("gcode").trim().to_ascii_lowercase();
        if mode == "afr" {
            let afr = cnc_cam::recognize_cnc_features(&tris, tool_dia, material)?;
            return serde_json::to_value(afr).map_err(|e| e.to_string().into());
        }
        let post = PostProcessor::parse_loose(req.post.unwrap_or("fanuc"));
        let cam = cnc_cam::generate_cnc_gcode(
            &tris,
            &CncCamRequest {
                part_id: label.clone(),
                material,
                rough_tool_dia_mm: tool_dia,
                finish_tool_dia_mm: (tool_dia * 0.5).clamp(1.0, 12.0),
                post_processor: post,
                ..Default::default()
            },
        )?;
        let mut nc_path: Option<String> = None;
        if let Some(dir) = req.out_dir {
            std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
            let p = dir.join(format!("{}.nc", kernel_slug(&label)));
            std::fs::write(&p, &cam.gcode).map_err(|e| e.to_string())?;
            nc_path = Some(p.display().to_string());
        }
        let preview: String = cam.gcode.lines().take(24).collect::<Vec<_>>().join("\n");
        Ok(json!({
            "part_id": label,
            "material": cam.material,
            "post_processor": cam.post_processor,
            "gcode_path": nc_path,
            "gcode_sha256": cam.gcode_sha256,
            "gcode_line_count": cam.gcode_line_count,
            "segment_count": cam.segments.len(),
            "cutting_length_mm": cam.cutting_length_mm,
            "est_cycle_time_min": cam.est_cycle_time_min,
            "est_unit_cost_cny": cam.est_unit_cost_cny,
            "operations": cam.operations,
            "afr": cam.afr,
            "gcode_preview": preview,
        }))
    }

    pub(super) fn mold_deep_dfm_audit(&mut self, args: &Value) -> Result<Value, ToolError> {
        let req: MoldDeepDfmArgs = input(args)?;
        let (label, tris) = self.resolve_kernel_mesh(req.part_id, req.mesh_path.as_deref())?;
        let rep = mold_dfm::analyze_mold_dfm(
            &tris,
            &MoldDfmRequest {
                part_id: label,
                pull_axis: req.pull_axis.map(str::to_string),
                min_draft_deg: req.min_draft_deg.unwrap_or(1.0).clamp(0.2, 8.0),
                shrink_pct: req.shrink_pct.unwrap_or(0.55).clamp(0.05, 4.0),
                ..Default::default()
            },
        )?;
        serde_json::to_value(rep).map_err(|e| e.to_string().into())
    }

    pub(super) fn sheet_metal_unfold_dxf(&mut self, args: &Value) -> Result<Value, ToolError> {
        let req: SheetMetalArgs = input(args)?;
        let (label, tris) = self.resolve_kernel_mesh(req.part_id, req.mesh_path.as_deref())?;
        let mat = SheetMaterial::parse_loose(req.material.unwrap_or("al5052"));
        let rep = sheet_metal::analyze_and_unfold(
            &tris,
            &SheetMetalRequest {
                part_id: label.clone(),
                material: mat,
                thickness_override_mm: req.thickness_mm,
                k_factor_override: None,
                inner_radius_override_mm: req.bend_radius_mm,
                batch_qty: req.batch_qty.unwrap_or(50).clamp(1, 100_000),
            },
        )?;
        let mut dxf_path: Option<String> = None;
        if let Some(dir) = req.out_dir {
            std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
            let p = dir.join(format!("{}_flat.dxf", kernel_slug(&label)));
            std::fs::write(&p, &rep.dxf_content).map_err(|e| e.to_string())?;
            dxf_path = Some(p.display().to_string());
        }
        Ok(json!({
            "part_id": rep.part_id,
            "material_label": rep.material_label,
            "is_native_sheet_metal": rep.is_native_sheet_metal,
            "thickness_mm": rep.thickness_mm,
            "k_factor": rep.k_factor,
            "planar_panel_count": rep.planar_panel_count,
            "bend_count": rep.bend_count,
            "flat_blank_size_mm": rep.flat_blank_size_mm,
            "bends": rep.bends,
            "pem_callouts": rep.pem_callouts,
            "cost": rep.cost,
            "dxf_path": dxf_path,
            "dxf_sha256": rep.dxf_sha256,
            "dfm_warnings": rep.dfm_warnings,
        }))
    }

    pub(super) fn vacuum_cast_crossover(&mut self, args: &Value) -> Result<Value, ToolError> {
        let req: VacuumCastArgs = input(args)?;
        let (label, tris) = self.resolve_kernel_mesh(req.part_id, req.mesh_path.as_deref())?;
        let resin = VacuumResin::parse_loose(req.resin.unwrap_or("pu_abs"));
        let rep = vacuum_casting::analyze_vacuum_casting(
            &tris,
            &VacuumCastRequest {
                part_id: label,
                resin,
                batch_qty: req.batch_qty.unwrap_or(50).clamp(1, 100_000),
            },
        )?;
        serde_json::to_value(rep).map_err(|e| e.to_string().into())
    }

    pub(super) fn drawing_gdt_and_interop_export(
        &mut self,
        args: &Value,
    ) -> Result<Value, ToolError> {
        let req: DrawingInteropArgs = input(args)?;
        let (label, tris) = self.resolve_kernel_mesh(req.part_id, req.mesh_path.as_deref())?;
        let out_dir = req
            .out_dir
            .unwrap_or_else(|| solid_domain::resolve_solidworks_home().join("out/kernels"));
        std::fs::create_dir_all(&out_dir).map_err(|e| e.to_string())?;
        let s = kernel_slug(&label);
        let mode = req.mode.unwrap_or("drawing_gdt").trim().to_ascii_lowercase();
        if mode == "cad_export" {
            let fmt = req.format.unwrap_or("glb").trim().to_ascii_lowercase();
            let part = InteropPart {
                name: label.clone(),
                triangles: tris,
                rgba: [0.65, 0.72, 0.80, 1.0],
            };
            let (ext, bytes) = match fmt.as_str() {
                "glb" | "gltf" => ("glb", interop::export_glb(&[part])?),
                "obj" => ("obj", interop::export_obj(&[part])?.into_bytes()),
                "igs" | "iges" => ("igs", interop::export_iges(&part.triangles, &part.name)?.into_bytes()),
                "step" | "stp" => (
                    "step",
                    interop::export_step_faceted(&part.triangles, &part.name)?.into_bytes(),
                ),
                "stl" => ("stl", interop::export_stl_binary(&part.triangles, &part.name, 1.0)?),
                other => return Err(format!("Unsupported CAD format '{other}'").into()),
            };
            let out_path = out_dir.join(format!("{s}.{ext}"));
            std::fs::write(&out_path, &bytes).map_err(|e| e.to_string())?;
            return Ok(json!({
                "part_id": label,
                "format": ext,
                "path": out_path.display().to_string(),
                "size_bytes": bytes.len(),
            }));
        }

        let draw_req = Drawing2dRequest {
            part_id: label.clone(),
            material_label: req.material_label.unwrap_or("AL 6061-T6").to_string(),
            process_label: req.process_label.unwrap_or("CNC").to_string(),
            general_tolerance: req.general_tolerance.unwrap_or("ISO 2768-mK").to_string(),
            surface_ra_um: req.surface_ra_um.unwrap_or(3.2).clamp(0.4, 25.0),
            section_axis: req.section_axis.unwrap_or("y").to_ascii_lowercase(),
            section_ratio: 0.5,
            gdt_callouts: Vec::new(),
        };
        let rep = drawing_2d::generate_2d_drawing(&tris, &draw_req)?;
        let pdf_path = out_dir.join(format!("{s}_gdt_a3.pdf"));
        let dxf_path = out_dir.join(format!("{s}_gdt_a3.dxf"));
        std::fs::write(&pdf_path, &rep.pdf_bytes).map_err(|e| e.to_string())?;
        std::fs::write(&dxf_path, &rep.dxf_content).map_err(|e| e.to_string())?;
        Ok(json!({
            "part_id": rep.part_id,
            "bbox_size_mm": rep.bbox_size_mm,
            "section_label": rep.section_label,
            "section_hatch_count": rep.section_hatch_count,
            "detected_hole_count": rep.detected_hole_count,
            "gdt_callouts": rep.gdt_callouts,
            "pdf_path": pdf_path.display().to_string(),
            "pdf_size_bytes": rep.pdf_bytes.len(),
            "pdf_sha256": rep.pdf_sha256,
            "dxf_path": dxf_path.display().to_string(),
            "dxf_size_bytes": rep.dxf_content.len(),
            "dxf_sha256": rep.dxf_sha256,
        }))
    }

    pub(super) fn brep_export_analytic_step(&mut self, args: &Value) -> Result<Value, ToolError> {
        let req: BrepStepArgs = input(args)?;
        let (label, tris) = self.resolve_kernel_mesh(req.part_id, req.mesh_path.as_deref())?;
        let rep = brep_step::export_analytic_brep_step(&tris, &label)?;
        let mut step_path: Option<String> = None;
        if let Some(dir) = req.out_dir {
            std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
            let p = dir.join(format!("{}_brep.step", kernel_slug(&label)));
            std::fs::write(&p, &rep.step_content).map_err(|e| e.to_string())?;
            step_path = Some(p.display().to_string());
        }
        Ok(json!({
            "part_id": label,
            "step_path": step_path,
            "input_triangle_count": rep.input_triangle_count,
            "planar_face_count": rep.planar_face_count,
            "cylindrical_face_count": rep.cylindrical_face_count,
            "freeform_face_count": rep.freeform_face_count,
            "total_advanced_faces": rep.total_advanced_faces,
            "compression_ratio": rep.compression_ratio,
            "recognized_cylinders": rep.recognized_cylinders,
            "step_size_bytes": rep.step_size_bytes,
            "step_sha256": rep.step_sha256,
        }))
    }

    pub(super) fn kinematics_urdf_collision_sweep(
        &mut self,
        args: &Value,
    ) -> Result<Value, ToolError> {
        let req: KinematicsSweepArgs = input(args)?;
        let urdf_path = if let Some(p) = req.path {
            p
        } else {
            let asm = self
                .session
                .assembly
                .as_ref()
                .ok_or("No active assembly loaded; supply URDF path or call cad_load_assembly first")?;
            PathBuf::from(&asm.source_path)
        };
        let xml = std::fs::read_to_string(&urdf_path)
            .map_err(|e| format!("Failed to read URDF {}: {e}", urdf_path.display()))?;
        let model = kinematics::parse_urdf_kinematics(&xml)?;
        let mode = req.mode.unwrap_or("sweep").trim().to_ascii_lowercase();
        if mode == "inspect_joints" {
            let joints: Vec<Value> = model
                .movable_joints()
                .into_iter()
                .map(|j| {
                    json!({
                        "name": j.name,
                        "kind": j.kind,
                        "parent": j.parent,
                        "child": j.child,
                        "unit": if j.kind == "prismatic" { "mm" } else { "deg" },
                        "lower": j.to_user_unit(j.lower),
                        "upper": j.to_user_unit(j.upper),
                    })
                })
                .collect();
            return Ok(json!({
                "robot_name": model.robot_name,
                "link_count": model.links.len(),
                "movable_count": joints.len(),
                "joints": joints,
            }));
        }

        let asm = self
            .session
            .assembly
            .as_ref()
            .ok_or("Call cad_load_assembly on the URDF first before sweeping collisions")?;
        let mut meshes = Vec::with_capacity(asm.parts.len());
        for p in &asm.parts {
            if let Ok(t) = read_triangles_from_path(Path::new(&p.meshbin_path)) {
                meshes.push((p.part_id.clone(), t));
            }
        }
        let mut base_pose = std::collections::HashMap::new();
        if let Some(poses) = req.poses {
            for (jn, val) in poses {
                if let Some(j) = model.joints.iter().find(|j| j.name == jn) {
                    let q = if j.kind == "prismatic" {
                        val.clamp(j.lower, j.upper)
                    } else {
                        val.to_radians().clamp(j.lower, j.upper)
                    };
                    base_pose.insert(jn, q);
                }
            }
        }
        let steps = req.steps.unwrap_or(12).clamp(5, 36);
        let rep = kinematics::sweep_urdf_collisions(&model, &meshes, req.joint, steps, &base_pose)?;
        serde_json::to_value(rep).map_err(|e| e.to_string().into())
    }

    pub(super) fn kinematics_pose_gravity_fea(&mut self, args: &Value) -> Result<Value, ToolError> {
        let req: KinematicsPoseFeaArgs = input(args)?;
        let asm = self
            .session
            .assembly
            .as_ref()
            .ok_or("Call cad_load_assembly on the URDF first before running pose-coupled gravity FEA")?;
        let urdf_path = req.path.unwrap_or_else(|| PathBuf::from(&asm.source_path));
        let xml = std::fs::read_to_string(&urdf_path)
            .map_err(|e| format!("Failed to read URDF {}: {e}", urdf_path.display()))?;
        let model = kinematics::parse_urdf_kinematics(&xml)?;

        let mut meshes_with_dens = Vec::with_capacity(asm.parts.len());
        for p in &asm.parts {
            if let Ok(t) = read_triangles_from_path(Path::new(&p.meshbin_path)) {
                let dens = match p.assigned_process {
                    ProcessKind::Cnc => 2.70,
                    ProcessKind::Mold => 1.15,
                    ProcessKind::SlsMjf => 1.01,
                    ProcessKind::Sla => 1.18,
                    ProcessKind::Fdm => 1.24,
                    _ => 3.50,
                };
                meshes_with_dens.push((p.part_id.clone(), t, dens));
            }
        }
        let mut pose_map = std::collections::HashMap::new();
        if let Some(poses) = req.poses {
            for (jn, val) in poses {
                if let Some(j) = model.joints.iter().find(|j| j.name == jn) {
                    let q = if j.kind == "prismatic" {
                        val.clamp(j.lower, j.upper)
                    } else {
                        val.to_radians().clamp(j.lower, j.upper)
                    };
                    pose_map.insert(jn, q);
                }
            }
        }
        let payload = req.payload_kg.unwrap_or(1.0).clamp(0.0, 20.0);
        let rep = kinematics::analyze_pose_gravity_loads(&model, &meshes_with_dens, &pose_map, payload)?;
        serde_json::to_value(rep).map_err(|e| e.to_string().into())
    }

    pub(super) fn studio_live_twin_call(&mut self, args: &Value) -> Result<Value, ToolError> {
        use std::io::{BufRead, BufReader, Write};
        use std::net::TcpStream;
        use std::time::Duration;

        let req: LiveTwinCallArgs = input(args)?;
        let desc_path = req
            .endpoint_path
            .or_else(|| {
                std::env::var_os("SOLID_LIVE_TWIN_FILE")
                    .filter(|v| !v.is_empty())
                    .map(PathBuf::from)
            })
            .unwrap_or_else(|| {
                solid_domain::resolve_solidworks_home()
                    .join("out")
                    .join("v2_cache")
                    .join("live_twin.json")
            });
        let raw = std::fs::read_to_string(&desc_path).map_err(|e| {
            format!(
                "No running Solid Studio live twin window found at {}: {e}",
                desc_path.display()
            )
        })?;
        let desc: Value =
            serde_json::from_str(&raw).map_err(|e| format!("Invalid live_twin.json: {e}"))?;
        let host = desc["host"].as_str().unwrap_or("127.0.0.1");
        if host != "127.0.0.1" && host != "localhost" {
            return Err("Live twin endpoint must be loopback 127.0.0.1".into());
        }
        let port = desc["port"]
            .as_u64()
            .filter(|&p| p > 0 && p <= 65535)
            .ok_or("Missing port in live_twin.json")? as u16;
        let token = desc["token"]
            .as_str()
            .filter(|s| !s.is_empty())
            .ok_or("Missing token in live_twin.json")?;

        let mut stream = TcpStream::connect(("127.0.0.1", port))
            .map_err(|e| format!("Failed to connect to live Solid Studio window on 127.0.0.1:{port}: {e}"))?;
        let _ = stream.set_read_timeout(Some(Duration::from_secs(30)));
        let _ = stream.set_write_timeout(Some(Duration::from_secs(10)));

        let cmd = req.cmd.unwrap_or("tool_call");
        let mut msg = json!({
            "token": token,
            "cmd": cmd,
            "tool": req.tool.unwrap_or(""),
            "arguments": req.arguments.unwrap_or_else(|| json!({})),
        });
        if cmd == "telemetry_push" {
            msg["arguments"] = json!({
                "source": req.source.unwrap_or("mcp_hardware_twin"),
                "joint_states": req.joint_states.unwrap_or_else(|| json!({})),
            });
        }
        let mut line = serde_json::to_string(&msg).map_err(|e| e.to_string())?;
        line.push('\n');
        stream.write_all(line.as_bytes()).map_err(|e| e.to_string())?;
        stream.flush().map_err(|e| e.to_string())?;

        let mut reply_line = String::new();
        BufReader::new(stream)
            .read_line(&mut reply_line)
            .map_err(|e| format!("Failed reading live twin reply: {e}"))?;
        let reply: Value = serde_json::from_str(reply_line.trim())
            .map_err(|e| format!("Invalid live twin JSON reply: {e}"))?;
        if reply.get("ok").and_then(Value::as_bool) == Some(false) {
            return Err(reply
                .get("error")
                .and_then(Value::as_str)
                .unwrap_or("Live twin call returned error")
                .to_string()
                .into());
        }
        Ok(reply)
    }
}
