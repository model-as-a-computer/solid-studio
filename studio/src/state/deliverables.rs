//! Phase 5 Agent-First Delivery, Full-Format CAD Interop, Complete 2D GD&T Drawing,
//! Clean Factory Variant Pack & Real Direct Printer LAN/HTTP Integration.

use super::*;
use crate::paths;
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use solid_geometry::cnc_cam::{self, CncCamRequest};
use solid_geometry::drawing_2d::{self, Drawing2dRequest, GdtCallout};
use solid_geometry::interop::{self, InteropPart};
use solid_geometry::printer_link::{self, PrinterEndpoint, PrinterProtocol};
use solid_geometry::sheet_metal::{self, SheetMetalRequest};
use std::collections::HashMap;
use std::io::Write as _;
use std::path::{Path, PathBuf};
use zip::write::SimpleFileOptions;
use zip::{CompressionMethod, ZipWriter};

#[derive(Clone, Debug)]
pub struct Phase5DeliverablesState {
    pub gdt_ra_um: f32,
    pub gdt_tolerance_class: String,
    pub section_axis: String,
    pub custom_gdt_callouts: Vec<GdtCallout>,
    pub last_drawing_summary: String,
    pub last_drawing_pdf: Option<PathBuf>,
    pub last_drawing_dxf: Option<PathBuf>,
    pub last_interop_summary: String,
    pub last_factory_pack_dir: Option<PathBuf>,
    pub last_factory_pack_zip: Option<PathBuf>,
    pub last_factory_pack_summary: String,
    pub printer_endpoint: PrinterEndpoint,
    pub printer_lan_status: String,
}

impl Default for Phase5DeliverablesState {
    fn default() -> Self {
        Self {
            gdt_ra_um: 3.2,
            gdt_tolerance_class: "ISO 2768-mK".into(),
            section_axis: "y".into(),
            custom_gdt_callouts: Vec::new(),
            last_drawing_summary: String::new(),
            last_drawing_pdf: None,
            last_drawing_dxf: None,
            last_interop_summary: String::new(),
            last_factory_pack_dir: None,
            last_factory_pack_zip: None,
            last_factory_pack_summary: String::new(),
            printer_endpoint: PrinterEndpoint::default(),
            printer_lan_status: "未连接（可填 IP:端口后测试 Klipper / OctoPrint / Bambu LAN）".into(),
        }
    }
}

fn slug(raw: &str) -> String {
    let s: String = raw
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || c == '_' || c == '-' {
                c.to_ascii_lowercase()
            } else {
                '_'
            }
        })
        .collect();
    let t = s.trim_matches('_');
    if t.is_empty() {
        "part".to_string()
    } else {
        t.to_string()
    }
}

fn sha256_bytes(bytes: &[u8]) -> String {
    format!("{:x}", Sha256::digest(bytes))
}

fn part_process_label(state: &StudioState, part: &PartNode) -> String {
    if let Some(spec) = state.phase4.specialty_assignments.get(&part.part_id) {
        format!("{} ({})", spec.process_label, spec.material_label)
    } else {
        part.assigned_process.display_label().to_string()
    }
}

fn part_material_label(state: &StudioState, part: &PartNode) -> String {
    if let Some(spec) = state.phase4.specialty_assignments.get(&part.part_id) {
        return spec.material_label.clone();
    }
    let lower = part.part_id.to_ascii_lowercase();
    match part.assigned_process {
        ProcessKind::Cnc => {
            if lower.contains("7075") {
                "AL 7075-T6 航空铝".into()
            } else if lower.contains("5052") {
                "AL 5052-H32 铝合金".into()
            } else {
                state.phase4.cnc_material.label().to_string()
            }
        }
        ProcessKind::Mold => state.mold.active_resin().display_name_zh.to_string(),
        ProcessKind::Fdm => state.fdm_filament.label().to_string(),
        ProcessKind::Sla => "Tough 2000 Resin".into(),
        ProcessKind::SlsMjf => state.sls.material_label.clone(),
        ProcessKind::StandardHardware => "Standard Hardware".into(),
    }
}

impl StudioState {
    /// Export complete ISO 128/1101 2D Engineering Drawing (Front + Top + Right + 45° Hatched Section A-A
    /// + GD&T Feature Control Frames + Ra) to BOTH A3 Vector PDF 1.4 and AutoCAD ASCII `.dxf`.
    #[allow(clippy::too_many_arguments)]
    pub fn export_part_drawing_gdt(
        &mut self,
        part_id: &str,
        section_axis: Option<&str>,
        section_ratio: Option<f32>,
        surface_ra_um: Option<f32>,
        general_tol: Option<&str>,
        custom_gdts: Option<Vec<GdtCallout>>,
    ) -> Result<Value, String> {
        let part = self
            .graph
            .as_ref()
            .and_then(|g| g.part_by_id(part_id))
            .ok_or_else(|| format!("未找到部件 {part_id}"))?
            .clone();
        let tris = self.read_part_triangles(part_id)?;

        if let Some(ax) = section_axis {
            self.phase5.section_axis = ax.to_ascii_lowercase();
        }
        if let Some(ra) = surface_ra_um {
            self.phase5.gdt_ra_um = ra.clamp(0.4, 25.0);
        }
        if let Some(gt) = general_tol {
            self.phase5.gdt_tolerance_class = gt.to_string();
        }
        if let Some(gdts) = custom_gdts {
            self.phase5.custom_gdt_callouts = gdts;
        }

        let req = Drawing2dRequest {
            part_id: part_id.to_string(),
            material_label: part_material_label(self, &part),
            process_label: part_process_label(self, &part),
            general_tolerance: self.phase5.gdt_tolerance_class.clone(),
            surface_ra_um: self.phase5.gdt_ra_um,
            section_axis: self.phase5.section_axis.clone(),
            section_ratio: section_ratio.unwrap_or(0.5),
            gdt_callouts: self.phase5.custom_gdt_callouts.clone(),
        };
        let rep = drawing_2d::generate_2d_drawing(&tris, &req)?;

        let out_dir = paths::v2_cache_dir().join("drawings_gdt");
        std::fs::create_dir_all(&out_dir).map_err(|e| format!("无法创建工程图目录：{e}"))?;
        let s = slug(part_id);
        let pdf_path = out_dir.join(format!("{s}_gdt_a3.pdf"));
        let dxf_path = out_dir.join(format!("{s}_gdt_a3.dxf"));
        std::fs::write(&pdf_path, &rep.pdf_bytes).map_err(|e| format!("写入 PDF 失败：{e}"))?;
        std::fs::write(&dxf_path, &rep.dxf_content).map_err(|e| format!("写入 DXF 失败：{e}"))?;

        self.phase5.last_drawing_pdf = Some(pdf_path.clone());
        self.phase5.last_drawing_dxf = Some(dxf_path.clone());
        let summary = format!(
            "📐 2D 工程图 [{part_id}] · 3视图+{} ({} 剖面线) · {} 项 GD&T · Ra {:.1} · PDF+DXF 已导出",
            rep.section_label,
            rep.section_hatch_count,
            rep.gdt_callouts.len(),
            rep.surface_ra_um
        );
        self.phase5.last_drawing_summary = summary.clone();
        self.select_part(part_id);
        self.enter_ship_stage();
        self.set_ship_view_mode(ShipViewMode::Dual3D2D);
        self.push_receipt(summary);

        Ok(json!({
            "part_id": rep.part_id,
            "bbox_size_mm": rep.bbox_size_mm,
            "material_label": rep.material_label,
            "process_label": rep.process_label,
            "general_tolerance": rep.general_tolerance,
            "surface_ra_um": rep.surface_ra_um,
            "section_label": rep.section_label,
            "views": rep.views,
            "total_vector_segments": rep.total_vector_segments,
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

    /// Export single part or whole assembly to OBJ / glTF 2.0 Binary (GLB) / IGES 5.3 / STL / Faceted AP242 STEP / DXF.
    pub fn export_cad_format(
        &mut self,
        format: &str,
        part_id_opt: Option<&str>,
        whole_assembly: bool,
    ) -> Result<Value, String> {
        let g = self.graph.as_ref().ok_or("尚未载入模型")?.clone();
        let fmt = format.trim().to_ascii_lowercase();
        let out_dir = paths::v2_cache_dir().join("interop_exports");
        std::fs::create_dir_all(&out_dir).map_err(|e| format!("无法创建互操作导出目录：{e}"))?;

        let target_pid = part_id_opt
            .filter(|s| !s.trim().is_empty())
            .map(str::to_string)
            .unwrap_or_else(|| self.selected_part_id.clone());

        let collect_parts = |st: &StudioState, all: bool| -> Result<Vec<InteropPart>, String> {
            let mut list = Vec::new();
            if all {
                for p in &g.parts {
                    if let Ok(tris) = st.read_part_triangles(&p.part_id) {
                        list.push(InteropPart {
                            name: p.part_id.clone(),
                            triangles: tris,
                            rgba: p.rgba_process,
                        });
                    }
                }
            } else {
                let p = g
                    .part_by_id(&target_pid)
                    .ok_or_else(|| format!("未找到部件 {target_pid}"))?;
                let tris = st.read_part_triangles(&p.part_id)?;
                list.push(InteropPart {
                    name: p.part_id.clone(),
                    triangles: tris,
                    rgba: p.rgba_process,
                });
            }
            if list.is_empty() {
                return Err("没有可导出的几何部件".into());
            }
            Ok(list)
        };

        let (ext, path, bytes, tri_count, part_count) = match fmt.as_str() {
            "glb" | "gltf" => {
                let parts = collect_parts(self, whole_assembly || part_id_opt.is_none())?;
                let tris: usize = parts.iter().map(|p| p.triangles.len()).sum();
                let pcnt = parts.len();
                let data = interop::export_glb(&parts)?;
                let fname = if pcnt > 1 {
                    format!("{}_assembly.glb", slug(&g.assembly_name))
                } else {
                    format!("{}.glb", slug(&parts[0].name))
                };
                let p = out_dir.join(fname);
                std::fs::write(&p, &data).map_err(|e| e.to_string())?;
                ("glb", p, data, tris, pcnt)
            }
            "obj" => {
                let parts = collect_parts(self, whole_assembly || part_id_opt.is_none())?;
                let tris: usize = parts.iter().map(|p| p.triangles.len()).sum();
                let pcnt = parts.len();
                let text = interop::export_obj(&parts)?;
                let fname = if pcnt > 1 {
                    format!("{}_assembly.obj", slug(&g.assembly_name))
                } else {
                    format!("{}.obj", slug(&parts[0].name))
                };
                let p = out_dir.join(fname);
                std::fs::write(&p, &text).map_err(|e| e.to_string())?;
                ("obj", p, text.into_bytes(), tris, pcnt)
            }
            "igs" | "iges" => {
                let parts = collect_parts(self, false)?;
                let tris = parts[0].triangles.len();
                let text = interop::export_iges(&parts[0].triangles, &parts[0].name)?;
                let p = out_dir.join(format!("{}.igs", slug(&parts[0].name)));
                std::fs::write(&p, &text).map_err(|e| e.to_string())?;
                ("igs", p, text.into_bytes(), tris, 1)
            }
            "step" | "stp" => {
                let parts = collect_parts(self, false)?;
                let tris = parts[0].triangles.len();
                let text = interop::export_step_faceted(&parts[0].triangles, &parts[0].name)?;
                let p = out_dir.join(format!("{}.step", slug(&parts[0].name)));
                std::fs::write(&p, &text).map_err(|e| e.to_string())?;
                ("step", p, text.into_bytes(), tris, 1)
            }
            "stl" => {
                let parts = collect_parts(self, false)?;
                let tris = parts[0].triangles.len();
                let data = interop::export_stl_binary(&parts[0].triangles, &parts[0].name, 1.0)?;
                let p = out_dir.join(format!("{}.stl", slug(&parts[0].name)));
                std::fs::write(&p, &data).map_err(|e| e.to_string())?;
                ("stl", p, data, tris, 1)
            }
            "dxf" => {
                return self.export_part_drawing_gdt(&target_pid, None, None, None, None, None);
            }
            other => return Err(format!("不支持的导出格式：{other}（支持 glb / obj / igs / step / stl / dxf）")),
        };

        let sha = sha256_bytes(&bytes);
        let kb = bytes.len() as f64 / 1024.0;
        let summary = format!(
            "📤 已导出 {} ({part_count} 件 · {tri_count} 面 · {kb:.1} KB) → {}",
            ext.to_ascii_uppercase(),
            path.file_name().and_then(|s| s.to_str()).unwrap_or("")
        );
        self.phase5.last_interop_summary = summary.clone();
        self.push_receipt(summary);

        Ok(json!({
            "format": ext,
            "path": path.display().to_string(),
            "size_bytes": bytes.len(),
            "sha256": sha,
            "triangle_count": tri_count,
            "part_count": part_count,
        }))
    }

    /// One-click Complete Factory Production Package:
    /// - 01_urdf_variant/: clean repaired/edited `.urdf` + watertight `meshes/*.stl` + `step/*.step`
    /// - 02_drawings_gdt/: A3 3-View + 45° Hatched Section A-A + GD&T `.pdf` & `.dxf`
    /// - 03_sheet_metal_dxf/: laser-cut `.dxf` flat patterns for sheet-metal parts
    /// - 04_cnc_gcode/: real Fanuc ISO `.nc` G-Code files for CNC parts
    /// - 05_fdm_3mf/: real printable `.gcode.3mf` build plates
    /// - 06_3d_interop/: assembled `assembly.glb` + `assembly.obj` + active part `.igs`
    /// - 07_factory_manifest.json + README_FACTORY_HANDOFF.md + verified `.zip` archive!
    pub fn export_complete_factory_pack(
        &mut self,
        pack_name_override: Option<&str>,
    ) -> Result<Value, String> {
        let g = self.graph.as_ref().ok_or("尚未载入模型")?.clone();
        let ts = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap_or_default()
            .as_secs();
        let base_slug = pack_name_override
            .filter(|s| !s.trim().is_empty())
            .map(slug)
            .unwrap_or_else(|| format!("{}_factory_pack_{ts}", slug(&g.assembly_name)));

        let pack_root = paths::v2_cache_dir().join("factory_packs").join(&base_slug);
        let dir_urdf = pack_root.join("01_urdf_variant");
        let dir_meshes = dir_urdf.join("meshes");
        let dir_step = dir_urdf.join("step");
        let dir_draw = pack_root.join("02_drawings_gdt");
        let dir_sheet = pack_root.join("03_sheet_metal_dxf");
        let dir_cnc = pack_root.join("04_cnc_gcode");
        let dir_fdm = pack_root.join("05_fdm_3mf");
        let dir_interop = pack_root.join("06_3d_interop");
        for d in [
            &dir_meshes,
            &dir_step,
            &dir_draw,
            &dir_sheet,
            &dir_cnc,
            &dir_fdm,
            &dir_interop,
        ] {
            std::fs::create_dir_all(d).map_err(|e| format!("无法创建交付目录：{e}"))?;
        }

        let mut manifest_files: Vec<Value> = Vec::new();
        let mut record = |rel: String, category: &str, bytes: &[u8]| {
            manifest_files.push(json!({
                "path": rel,
                "category": category,
                "size_bytes": bytes.len(),
                "sha256": sha256_bytes(bytes),
            }));
        };

        // 1. Clean URDF variant + watertight STLs (meters for URDF) + AP242 STEP (top structural/key parts + all repaired)
        let mut link_to_stl: HashMap<String, String> = HashMap::new();
        let mut all_interop_parts: Vec<InteropPart> = Vec::new();
        let mut step_count = 0usize;
        for part in &g.parts {
            let Ok(tris) = self.read_part_triangles(&part.part_id) else {
                continue;
            };
            let s = slug(&part.part_id);
            let stl_bytes = interop::export_stl_binary(&tris, &part.part_id, 0.001)?;
            let stl_path = dir_meshes.join(format!("{s}.stl"));
            std::fs::write(&stl_path, &stl_bytes).map_err(|e| e.to_string())?;
            record(format!("01_urdf_variant/meshes/{s}.stl"), "urdf_stl", &stl_bytes);
            link_to_stl.insert(part.part_id.clone(), format!("meshes/{s}.stl"));

            // Export AP242 STEP for CNC, Sheet Metal, Mold, edited/repaired, or selected parts (cap large raw meshes cleanly)
            let want_step = part.part_id == self.selected_part_id
                || self.phase4.specialty_assignments.contains_key(&part.part_id)
                || self.repaired_meshes.contains_key(&part.part_id)
                || matches!(part.assigned_process, ProcessKind::Cnc | ProcessKind::Mold);
            if want_step && tris.len() <= 25_000 && step_count < 12 {
                if let Ok(step_txt) = interop::export_step_faceted(&tris, &part.part_id) {
                    let sp = dir_step.join(format!("{s}.step"));
                    std::fs::write(&sp, &step_txt).map_err(|e| e.to_string())?;
                    record(format!("01_urdf_variant/step/{s}.step"), "step", step_txt.as_bytes());
                    step_count += 1;
                }
            }

            all_interop_parts.push(InteropPart {
                name: part.part_id.clone(),
                triangles: tris,
                rgba: part.rgba_process,
            });
        }

        // Write clean rewritten URDF if loaded from a URDF source
        let mut clean_urdf_rel: Option<String> = None;
        let src_path = Path::new(&g.source_path);
        if src_path.is_file()
            && src_path
                .extension()
                .and_then(|e| e.to_str())
                .is_some_and(|e| e.eq_ignore_ascii_case("urdf"))
        {
            if let Ok(orig_xml) = std::fs::read_to_string(src_path) {
                let clean_xml = interop::rewrite_clean_urdf_xml(&orig_xml, &link_to_stl);
                let u_name = format!("{}_clean.urdf", slug(&g.assembly_name));
                let u_path = dir_urdf.join(&u_name);
                std::fs::write(&u_path, &clean_xml).map_err(|e| e.to_string())?;
                record(format!("01_urdf_variant/{u_name}"), "urdf", clean_xml.as_bytes());
                clean_urdf_rel = Some(format!("01_urdf_variant/{u_name}"));
            }
        }

        // 2. 2D ISO GD&T + Hatched Section A-A Drawings (PDF + DXF) for selected + sheet-metal + CNC parts (up to 4)
        let mut draw_ids: Vec<String> = Vec::new();
        if !self.selected_part_id.is_empty() {
            draw_ids.push(self.selected_part_id.clone());
        }
        for pid in self.phase4.specialty_assignments.keys() {
            if !draw_ids.contains(pid) {
                draw_ids.push(pid.clone());
            }
        }
        for p in &g.parts {
            if matches!(p.assigned_process, ProcessKind::Cnc | ProcessKind::Mold)
                && !draw_ids.contains(&p.part_id)
            {
                draw_ids.push(p.part_id.clone());
            }
            if draw_ids.len() >= 3 {
                break;
            }
        }
        let mut drawing_count = 0usize;
        for pid in &draw_ids {
            if let (Some(part), Ok(tris)) = (g.part_by_id(pid), self.read_part_triangles(pid)) {
                let req = Drawing2dRequest {
                    part_id: pid.clone(),
                    material_label: part_material_label(self, part),
                    process_label: part_process_label(self, part),
                    general_tolerance: self.phase5.gdt_tolerance_class.clone(),
                    surface_ra_um: self.phase5.gdt_ra_um,
                    section_axis: self.phase5.section_axis.clone(),
                    section_ratio: 0.5,
                    gdt_callouts: self.phase5.custom_gdt_callouts.clone(),
                };
                if let Ok(rep) = drawing_2d::generate_2d_drawing(&tris, &req) {
                    let s = slug(pid);
                    let pdf_p = dir_draw.join(format!("{s}_gdt_a3.pdf"));
                    let dxf_p = dir_draw.join(format!("{s}_gdt_a3.dxf"));
                    std::fs::write(&pdf_p, &rep.pdf_bytes).map_err(|e| e.to_string())?;
                    std::fs::write(&dxf_p, &rep.dxf_content).map_err(|e| e.to_string())?;
                    record(format!("02_drawings_gdt/{s}_gdt_a3.pdf"), "drawing_pdf", &rep.pdf_bytes);
                    record(format!("02_drawings_gdt/{s}_gdt_a3.dxf"), "drawing_dxf", rep.dxf_content.as_bytes());
                    drawing_count += 1;
                }
            }
        }

        // 3. Sheet Metal Laser-Cut DXF flat patterns
        let mut sheet_dxf_count = 0usize;
        for (pid, assign) in &self.phase4.specialty_assignments {
            if assign.process != "sheet_metal" {
                continue;
            }
            if let Ok(tris) = self.read_part_triangles(pid) {
                let req = SheetMetalRequest {
                    part_id: pid.clone(),
                    material: self.phase4.sheet_material,
                    thickness_override_mm: self.phase4.sheet_thickness_mm,
                    batch_qty: self.batch_qty.max(1),
                    ..Default::default()
                };
                if let Ok(rep) = sheet_metal::analyze_and_unfold(&tris, &req) {
                    let s = slug(pid);
                    let dp = dir_sheet.join(format!("{s}_laser_flat.dxf"));
                    std::fs::write(&dp, &rep.dxf_content).map_err(|e| e.to_string())?;
                    record(format!("03_sheet_metal_dxf/{s}_laser_flat.dxf"), "sheet_metal_dxf", rep.dxf_content.as_bytes());
                    sheet_dxf_count += 1;
                }
            }
        }
        // Include any recently generated DXF even if not assigned yet
        if sheet_dxf_count == 0 {
            if let Some(last_dxf) = &self.phase4.last_dxf_path {
                if let Ok(bytes) = std::fs::read(last_dxf) {
                    let fname = last_dxf
                        .file_name()
                        .and_then(|s| s.to_str())
                        .unwrap_or("sheet_flat.dxf");
                    std::fs::write(dir_sheet.join(fname), &bytes).map_err(|e| e.to_string())?;
                    record(format!("03_sheet_metal_dxf/{fname}"), "sheet_metal_dxf", &bytes);
                    sheet_dxf_count += 1;
                }
            }
        }

        // 4. CNC ISO G-Code `.nc` files
        let mut gcode_count = 0usize;
        if let Some(last_nc) = &self.phase4.last_gcode_path {
            if let Ok(bytes) = std::fs::read(last_nc) {
                let fname = last_nc
                    .file_name()
                    .and_then(|s| s.to_str())
                    .unwrap_or("cnc_program.nc");
                std::fs::write(dir_cnc.join(fname), &bytes).map_err(|e| e.to_string())?;
                record(format!("04_cnc_gcode/{fname}"), "cnc_gcode", &bytes);
                gcode_count += 1;
            }
        }
        for p in g.parts.iter().filter(|p| {
            p.assigned_process == ProcessKind::Cnc
                && !self.phase4.specialty_assignments.contains_key(&p.part_id)
                && p.metrics.printable_solid()
        }).take(2) {
            if gcode_count >= 2 {
                break;
            }
            if let Ok(tris) = self.read_part_triangles(&p.part_id) {
                let req = CncCamRequest {
                    part_id: p.part_id.clone(),
                    material: self.phase4.cnc_material,
                    ..Default::default()
                };
                if let Ok(cam) = cnc_cam::generate_cnc_gcode(&tris, &req) {
                    let s = slug(&p.part_id);
                    let np = dir_cnc.join(format!("{s}.nc"));
                    std::fs::write(&np, &cam.gcode).map_err(|e| e.to_string())?;
                    record(format!("04_cnc_gcode/{s}.nc"), "cnc_gcode", cam.gcode.as_bytes());
                    gcode_count += 1;
                }
            }
        }

        // Fallback: if no part is explicitly assigned CNC yet, generate 1 reference Fanuc `.nc` for a compact metal/selected part
        if gcode_count == 0 {
            let fallback_cnc = g
                .parts
                .iter()
                .find(|p| {
                    p.metrics.printable_solid()
                        && (p.part_id.to_ascii_lowercase().contains("al6061")
                            || p.part_id.to_ascii_lowercase().contains("beam")
                            || p.part_id == self.selected_part_id)
                })
                .or_else(|| g.parts.iter().find(|p| p.metrics.printable_solid()));
            if let Some(p) = fallback_cnc {
                if let Ok(tris) = self.read_part_triangles(&p.part_id) {
                    let req = CncCamRequest {
                        part_id: p.part_id.clone(),
                        material: self.phase4.cnc_material,
                        ..Default::default()
                    };
                    if let Ok(cam) = cnc_cam::generate_cnc_gcode(&tris, &req) {
                        let s = slug(&p.part_id);
                        let np = dir_cnc.join(format!("{s}.nc"));
                        std::fs::write(&np, &cam.gcode).map_err(|e| e.to_string())?;
                        record(format!("04_cnc_gcode/{s}.nc"), "cnc_gcode", cam.gcode.as_bytes());
                        gcode_count += 1;
                    }
                }
            }
        }
        let mut fdm_3mf_count = 0usize;
        let mut fdm_gcode_abs: Option<String> = None;
        let mut fdm_3mf_abs: Option<String> = None;
        let cached_plates_dir = paths::v2_cache_dir().join("fdm_plates");
        if let Ok(entries) = std::fs::read_dir(&cached_plates_dir) {
            for entry in entries.flatten() {
                let ep = entry.path();
                if ep.to_string_lossy().ends_with(".gcode.3mf") {
                    if let Ok(bytes) = std::fs::read(&ep) {
                        let fname = ep.file_name().and_then(|s| s.to_str()).unwrap_or("plate.gcode.3mf");
                        let dst = dir_fdm.join(fname);
                        std::fs::write(&dst, &bytes).map_err(|e| e.to_string())?;
                        record(format!("05_fdm_3mf/{fname}"), "fdm_3mf", &bytes);
                        fdm_3mf_abs = Some(dst.display().to_string());
                        fdm_3mf_count += 1;
                    }
                }
            }
        }
        if fdm_3mf_count == 0 {
            let mut fdm_candidates: Vec<&PartNode> = g
                .parts
                .iter()
                .filter(|p| {
                    p.assigned_process == ProcessKind::Fdm
                        && p.metrics.printable_solid()
                        && p.metrics.bbox_size_mm.iter().all(|&d| d <= 180.0)
                })
                .collect();
            fdm_candidates.sort_by_key(|p| {
                let vol_key = (p.metrics.volume_cm3 * 100.0) as u64;
                (p.metrics.tri_count, vol_key)
            });
            let mut compact_fdm: Vec<solid_fab::MultiPlatePart> = Vec::new();
            for p in fdm_candidates.into_iter().take(2) {
                if let Ok(tris) = self.read_part_triangles(&p.part_id) {
                    let mut m = solid_fab::Mesh::default();
                    for t in tris {
                        let base = m.verts.len() as u32;
                        for v in t {
                            m.verts.push([f64::from(v[0]), f64::from(v[1]), f64::from(v[2])]);
                        }
                        m.tris.push([base, base + 1, base + 2]);
                    }
                    let offset_x = 80.0 + (compact_fdm.len() as f64) * 90.0;
                    compact_fdm.push(solid_fab::MultiPlatePart {
                        part_id: p.part_id.clone(),
                        mesh: m,
                        x_mm: offset_x,
                        y_mm: 128.0,
                        rot_z_deg: 0,
                    });
                }
            }
            if !compact_fdm.is_empty() {
                let mat = self.material_for(ProcessKind::Fdm);
                if let Ok(rep) = solid_fab::slice_multi_part_plate(
                    "factory_plate_1",
                    &compact_fdm,
                    &dir_fdm,
                    self.slice_params.layer_height_mm,
                    self.slice_params.nozzle_mm,
                    self.slice_params.infill_pct,
                    &self.slice_params.infill_pattern,
                    self.slice_params.wall_loops as usize,
                    self.slice_params.support_enabled,
                    self.slice_params.tree_support,
                    &mat,
                ) {
                    if let Ok(bytes) = std::fs::read(&rep.gcode_3mf_path) {
                        record("05_fdm_3mf/factory_plate_1.gcode.3mf".into(), "fdm_3mf", &bytes);
                        fdm_3mf_abs = Some(rep.gcode_3mf_path.clone());
                        fdm_3mf_count += 1;
                    }
                    if let Ok(gbytes) = std::fs::read(&rep.gcode_path) {
                        record("05_fdm_3mf/factory_plate_1.gcode".into(), "fdm_gcode", &gbytes);
                        fdm_gcode_abs = Some(rep.gcode_path.clone());
                    }
                }
            }
        }

        // 6. Full-Format 3D Interop (Assembled GLB + OBJ + Active Part IGES)
        // Keep preview GLB/OBJ responsive for ultra-dense multi-million-triangle assemblies
        // while keeping full 1:1 watertight triangles in 01_urdf_variant/meshes/*.stl!
        if !all_interop_parts.is_empty() {
            let total_tris: usize = all_interop_parts.iter().map(|p| p.triangles.len()).sum();
            let glb_step = (total_tris / 140_000).max(1);
            let glb_parts: Vec<InteropPart> = if glb_step == 1 {
                all_interop_parts.clone()
            } else {
                all_interop_parts
                    .iter()
                    .map(|p| InteropPart {
                        name: p.name.clone(),
                        triangles: p.triangles.iter().step_by(glb_step).copied().collect(),
                        rgba: p.rgba,
                    })
                    .collect()
            };
            let glb_bytes = interop::export_glb(&glb_parts)?;
            std::fs::write(dir_interop.join("assembly.glb"), &glb_bytes).map_err(|e| e.to_string())?;
            record("06_3d_interop/assembly.glb".into(), "glb", &glb_bytes);

            let obj_step = (total_tris / 45_000).max(1);
            let obj_parts: Vec<InteropPart> = if obj_step == 1 {
                all_interop_parts.clone()
            } else {
                all_interop_parts
                    .iter()
                    .map(|p| InteropPart {
                        name: p.name.clone(),
                        triangles: p.triangles.iter().step_by(obj_step).copied().collect(),
                        rgba: p.rgba,
                    })
                    .collect()
            };
            let obj_txt = interop::export_obj(&obj_parts)?;
            std::fs::write(dir_interop.join("assembly.obj"), &obj_txt).map_err(|e| e.to_string())?;
            record("06_3d_interop/assembly.obj".into(), "obj", obj_txt.as_bytes());

            let igs_part = all_interop_parts
                .iter()
                .find(|p| p.name == self.selected_part_id)
                .unwrap_or(&all_interop_parts[0]);
            let igs_txt = interop::export_iges(&igs_part.triangles, &igs_part.name)?;
            let igs_name = format!("{}.igs", slug(&igs_part.name));
            std::fs::write(dir_interop.join(&igs_name), &igs_txt).map_err(|e| e.to_string())?;
            record(format!("06_3d_interop/{igs_name}"), "iges", igs_txt.as_bytes());
        }

        // 7. BOM Manifest JSON + Factory Handoff Markdown
        let bom_rows: Vec<Value> = g
            .parts
            .iter()
            .map(|p| {
                json!({
                    "part_id": p.part_id,
                    "display_name": p.display_name,
                    "process": part_process_label(self, p),
                    "material": part_material_label(self, p),
                    "watertight": p.metrics.printable_solid(),
                    "bbox_mm": p.metrics.bbox_size_mm,
                    "volume_cm3": (p.metrics.volume_cm3 * 100.0).round() / 100.0,
                    "unit_cost_cny": (p.active_unit_cost() * 100.0).round() / 100.0,
                    "tooling_cost_cny": (p.active_tooling_cost() * 100.0).round() / 100.0,
                })
            })
            .collect();
        let manifest = json!({
            "pack_name": base_slug,
            "assembly_name": g.assembly_name,
            "batch_qty": self.batch_qty,
            "unit_tco_cny": (self.tco_cache.active_unit_tco_cny * 100.0).round() / 100.0,
            "tooling_cny": (self.tco_cache.active_tooling_cny * 100.0).round() / 100.0,
            "invalid_solids": g.invalid_solids(),
            "clean_urdf": clean_urdf_rel,
            "counts": {
                "urdf_stls": link_to_stl.len(),
                "step_files": step_count,
                "gdt_drawings": drawing_count,
                "sheet_metal_dxfs": sheet_dxf_count,
                "cnc_gcodes": gcode_count,
                "fdm_3mfs": fdm_3mf_count,
                "total_files": manifest_files.len(),
            },
            "bom": bom_rows,
            "files": manifest_files,
        });
        let manifest_bytes = serde_json::to_vec_pretty(&manifest).map_err(|e| e.to_string())?;
        std::fs::write(pack_root.join("07_factory_manifest.json"), &manifest_bytes)
            .map_err(|e| e.to_string())?;

        let readme = format!(
            "# Solid Studio 完整工厂生产交付包 · {}\n\n\
             - 批量：`{} 台` · 单台 TCO：`¥{:.2}` · 模具/工装：`¥{:.0}`\n\
             - 清洗后 URDF + 水密 STL：`{} 件` · AP242 STEP：`{} 件`\n\
             - 2D ISO 三视图 + 剖视图 + GD&T 图纸（PDF + DXF）：`{} 套`\n\
             - 钣金激光切割 DXF：`{} 份` · CNC Fanuc G-Code `.nc`：`{} 份` · FDM `.gcode.3mf`：`{} 盘`\n\
             - 3D 全格式互操作：`assembly.glb` (glTF 2.0) + `assembly.obj` + `.igs` (IGES 5.3)\n",
            g.assembly_name,
            self.batch_qty,
            self.tco_cache.active_unit_tco_cny,
            self.tco_cache.active_tooling_cny,
            link_to_stl.len(),
            step_count,
            drawing_count,
            sheet_dxf_count,
            gcode_count,
            fdm_3mf_count,
        );
        std::fs::write(pack_root.join("README_FACTORY_HANDOFF.md"), &readme)
            .map_err(|e| e.to_string())?;

        // 8. Package verified ZIP archive (fast Stored for dense binary meshes/3mf, Deflated for text CAD)
        let zip_path = pack_root
            .parent()
            .unwrap_or(&pack_root)
            .join(format!("{base_slug}.zip"));
        let zf = std::fs::File::create(&zip_path).map_err(|e| format!("无法创建 ZIP：{e}"))?;
        let mut zw = ZipWriter::new(zf);
        let mut zip_entry_count = 0usize;
        fn add_dir_to_zip(
            zw: &mut ZipWriter<std::fs::File>,
            root: &Path,
            dir: &Path,
            cnt: &mut usize,
        ) -> Result<(), String> {
            for entry in std::fs::read_dir(dir).map_err(|e| e.to_string())?.flatten() {
                let p = entry.path();
                if p.is_dir() {
                    add_dir_to_zip(zw, root, &p, cnt)?;
                } else if p.is_file() {
                    let rel = p
                        .strip_prefix(root)
                        .map_err(|e| e.to_string())?
                        .to_string_lossy()
                        .replace('\\', "/");
                    let data = std::fs::read(&p).map_err(|e| e.to_string())?;
                    let is_binary_blob = rel.ends_with(".stl")
                        || rel.ends_with(".glb")
                        || rel.ends_with(".3mf")
                        || data.len() > 2 * 1024 * 1024;
                    let opts = SimpleFileOptions::default().compression_method(if is_binary_blob {
                        CompressionMethod::Stored
                    } else {
                        CompressionMethod::Deflated
                    });
                    zw.start_file(&rel, opts).map_err(|e| e.to_string())?;
                    zw.write_all(&data).map_err(|e| e.to_string())?;
                    *cnt += 1;
                }
            }
            Ok(())
        }
        add_dir_to_zip(&mut zw, &pack_root, &pack_root, &mut zip_entry_count)?;
        zw.finish().map_err(|e| e.to_string())?;
        let zip_bytes = std::fs::read(&zip_path).map_err(|e| e.to_string())?;
        let zip_sha = sha256_bytes(&zip_bytes);

        self.phase5.last_factory_pack_dir = Some(pack_root.clone());
        self.phase5.last_factory_pack_zip = Some(zip_path.clone());
        let summary = format!(
            "📦 完整工厂包已打包 ({zip_entry_count} 文件 · {:.2} MB · URDF+STEP+GD&T+DXF+NC+3MF+GLB) → {}",
            zip_bytes.len() as f64 / (1024.0 * 1024.0),
            zip_path.file_name().and_then(|s| s.to_str()).unwrap_or("factory_pack.zip")
        );
        self.phase5.last_factory_pack_summary = summary.clone();
        self.enter_ship_stage();
        self.push_receipt(summary);

        Ok(json!({
            "pack_dir": pack_root.display().to_string(),
            "zip_path": zip_path.display().to_string(),
            "zip_size_bytes": zip_bytes.len(),
            "zip_sha256": zip_sha,
            "zip_entry_count": zip_entry_count,
            "clean_urdf": clean_urdf_rel,
            "fdm_gcode_path": fdm_gcode_abs,
            "fdm_3mf_path": fdm_3mf_abs,
            "counts": manifest["counts"],
        }))
    }

    /// Probe a real Klipper/Moonraker, OctoPrint, or Bambu LAN printer endpoint.
    pub fn probe_lan_printer(
        &mut self,
        protocol: Option<PrinterProtocol>,
        host: Option<&str>,
        port: Option<u16>,
        api_key: Option<&str>,
        access_code: Option<&str>,
        serial: Option<&str>,
    ) -> Value {
        if let Some(p) = protocol {
            self.phase5.printer_endpoint.protocol = p;
            if port.is_none() {
                self.phase5.printer_endpoint.port = p.default_port();
            }
        }
        if let Some(h) = host.filter(|s| !s.trim().is_empty()) {
            // Support "host:port" shorthand cleanly!
            if let Some((hh, pp)) = h.trim().rsplit_once(':') {
                self.phase5.printer_endpoint.host = hh.to_string();
                if let Ok(pnum) = pp.parse::<u16>() {
                    self.phase5.printer_endpoint.port = pnum;
                }
            } else {
                self.phase5.printer_endpoint.host = h.trim().to_string();
            }
        }
        if let Some(p) = port {
            self.phase5.printer_endpoint.port = p;
        }
        if let Some(k) = api_key {
            self.phase5.printer_endpoint.api_key = k.trim().to_string();
        }
        if let Some(c) = access_code {
            self.phase5.printer_endpoint.access_code = c.trim().to_string();
        }
        if let Some(sn) = serial {
            self.phase5.printer_endpoint.serial_number = sn.trim().to_string();
        }

        let res = printer_link::probe_printer(&self.phase5.printer_endpoint);
        self.phase5.printer_lan_status = res.detail.clone();
        self.save_ui_prefs_only();
        self.push_receipt(res.detail.clone());
        serde_json::to_value(&res).unwrap_or(Value::Null)
    }

    /// Send a real `.gcode` or `.gcode.3mf` print file directly to Klipper / OctoPrint / Bambu LAN.
    #[allow(clippy::too_many_arguments)]
    pub fn send_to_lan_printer(
        &mut self,
        protocol: Option<PrinterProtocol>,
        host: Option<&str>,
        port: Option<u16>,
        api_key: Option<&str>,
        access_code: Option<&str>,
        file_path_opt: Option<&str>,
        start_print: bool,
    ) -> Result<Value, String> {
        if let Some(p) = protocol {
            self.phase5.printer_endpoint.protocol = p;
            if port.is_none() {
                self.phase5.printer_endpoint.port = p.default_port();
            }
        }
        if let Some(h) = host.filter(|s| !s.trim().is_empty()) {
            if let Some((hh, pp)) = h.trim().rsplit_once(':') {
                self.phase5.printer_endpoint.host = hh.to_string();
                if let Ok(pnum) = pp.parse::<u16>() {
                    self.phase5.printer_endpoint.port = pnum;
                }
            } else {
                self.phase5.printer_endpoint.host = h.trim().to_string();
            }
        }
        if let Some(p) = port {
            self.phase5.printer_endpoint.port = p;
        }
        if let Some(k) = api_key {
            self.phase5.printer_endpoint.api_key = k.trim().to_string();
        }
        if let Some(c) = access_code {
            self.phase5.printer_endpoint.access_code = c.trim().to_string();
        }

        // Resolve target printable file: explicit path -> active FDM slice gcode/3mf -> cached plate
        let resolved: PathBuf = if let Some(fp) = file_path_opt.filter(|s| !s.trim().is_empty()) {
            PathBuf::from(fp)
        } else if let Some(sum) = &self.active_slice_summary {
            let prefer_3mf = self.phase5.printer_endpoint.protocol == PrinterProtocol::BambuLan;
            let gcode_sibling = sum.beads_path.with_extension("gcode");
            if prefer_3mf {
                sum.gcode_3mf_path
                    .clone()
                    .filter(|p| p.is_file())
                    .unwrap_or(gcode_sibling)
            } else if gcode_sibling.is_file() {
                gcode_sibling
            } else {
                sum.gcode_3mf_path
                    .clone()
                    .filter(|p| p.is_file())
                    .ok_or("当前切片尚未生成可发送的 .gcode / .gcode.3mf")?
            }
        } else {
            // Check latest factory_pack/05_fdm_3mf or cached fdm_plates dir
            let ext = if self.phase5.printer_endpoint.protocol == PrinterProtocol::BambuLan {
                ".gcode.3mf"
            } else {
                ".gcode"
            };
            let mut search_dirs = Vec::new();
            if let Some(pdir) = &self.phase5.last_factory_pack_dir {
                search_dirs.push(pdir.join("05_fdm_3mf"));
            }
            search_dirs.push(paths::v2_cache_dir().join("fdm_plates"));
            search_dirs
                .into_iter()
                .find_map(|d| {
                    std::fs::read_dir(&d).ok().and_then(|rd| {
                        rd.flatten()
                            .map(|e| e.path())
                            .find(|p| p.to_string_lossy().ends_with(ext))
                    })
                })
                .ok_or("尚未生成可发送的 FDM .gcode / .gcode.3mf（请先在 3 Adapt 切片、排盘或生成工厂包）")?
        };

        let res = printer_link::send_print_job(&self.phase5.printer_endpoint, &resolved, start_print)?;
        self.phase5.printer_lan_status = res.detail.clone();
        self.save_ui_prefs_only();
        self.push_receipt(res.detail.clone());
        serde_json::to_value(&res).map_err(|e| e.to_string())
    }
}
