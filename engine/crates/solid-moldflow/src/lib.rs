pub mod assembly_fit;
mod snap_windows;
pub mod bvh_undercut;
pub mod datum_lock;
pub mod fast_flow;
pub mod field_io;
mod hex_grid;
mod calculix;
mod volume_cooling;
mod charging;
pub use solid_domain::materials::reference as materials;
pub mod materials_db;
pub mod mechanics;
pub mod member;
pub mod openfoam;
pub mod packing_cooling;
pub mod powder;
pub mod pptx;
pub mod sla_slicer;
pub mod ctb;
pub mod structural_fea;
pub mod surface_fill;
pub mod warpage_fea;

use fast_flow::{
    build_portable_m02_shell_mesh, default_m02_gate_candidates, extract_m02_shell_from_stl,
    nearest_vertex, solve_fast_flow, solve_fast_flow_with_vertex_fields, GateCandidateConfig,
    ShellMesh, ALU_CLAMPING_SAFE_LIMIT_TON,
};
use field_io::{export_m02_meshbin, write_mfield_binary, MeshbinHeader};
use materials::find_material;
use openfoam::{detect_native_openfoam_app, generate_openfoam_case, run_native_openfoam_3d_solve};
use pptx::parse_factory_moldflow_pptx;
use solid_domain::{
    FactoryPptxReport, MoldflowCandidateResult, MoldflowDragGateResult,
    MoldflowReconciliationReport, Native3dReconciliationReport, NativeOpenFoamEnv,
    OpenFoamCaseSummary,
};
use std::path::{Path, PathBuf};

/// Locate real `主体模流分析-prt0001.pptx` and `base_body.stl` via portable `SOLIDWORKS_HOME` resolution.
pub fn default_moldflow_asset_paths() -> (Option<PathBuf>, Option<PathBuf>) {
    let (adora, _) = solid_ingest::default_refs_dirs();
    let pptx = adora.join("主体模流分析-prt0001.pptx");
    let stl = solid_domain::resolve_adora_visual_meshes_dir()
        .map(|d| d.join("base_body.stl"))
        .filter(|p| p.is_file())
        .or_else(|| {
            let p = adora.join("adora_nano/meshes/visual/base_body.stl");
            if p.is_file() { Some(p) } else { None }
        });
    (
        if pptx.is_file() { Some(pptx) } else { None },
        stl,
    )
}

/// Load the real 30,082-triangle M02 shell from `base_body.stl` (or portable synthetic M02 mesh on workers).
pub fn load_m02_shell_mesh(stl_override: Option<&Path>) -> Result<ShellMesh, String> {
    if let Some(p) = stl_override {
        return extract_m02_shell_from_stl(p);
    }
    let (_, default_stl) = default_moldflow_asset_paths();
    if let Some(p) = default_stl {
        extract_m02_shell_from_stl(&p)
    } else {
        Ok(build_portable_m02_shell_mesh())
    }
}

/// Export the pure M02 shell to binary `SM3D` `.meshbin` format (with 52-degree smooth crease normals).
pub fn export_m02_shell_meshbin(
    stl_override: Option<&Path>,
    out_path: &Path,
) -> Result<MeshbinHeader, String> {
    let mesh = load_m02_shell_mesh(stl_override)?;
    export_m02_meshbin(&mesh, out_path)
}

/// Detect Zero-Docker native ARM64 `OpenFOAM.app` + `wmake` `libsolidCrossWLFTait.dylib`.
pub fn detect_openfoam_environment() -> NativeOpenFoamEnv {
    detect_native_openfoam_app()
}

/// Execute or load verified Zero-Docker native ARM64 OpenFOAM 3D solve for `G0..G3`.
pub fn solve_native_3d_openfoam(
    out_dir_opt: Option<&Path>,
    force_rerun: bool,
    part_id_opt: Option<&str>,
    resin_id_opt: Option<&str>,
    candidates_opt: Option<&[String]>,
) -> Result<Native3dReconciliationReport, String> {
    run_native_openfoam_3d_solve(
        out_dir_opt,
        force_rerun,
        part_id_opt,
        resin_id_opt,
        candidates_opt,
    )
}

/// A persisted vertex number only has meaning for exactly one indexed surface.
#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub struct GateLocations {
    candidate_id: String,
    surface_sha256: String,
    vertices: Vec<Option<u32>>,
}

impl GateLocations {
    fn restore(
        mesh: &fast_flow::ShellMesh,
        cfg: &mut GateCandidateConfig,
        previous: Option<Self>,
    ) -> Result<Self, String> {
        use sha2::{Digest, Sha256};
        let mut hash = Sha256::new();
        hash.update([u8::from(mesh.synthetic)]);
        hash.update((mesh.vertices_mm.len() as u64).to_le_bytes());
        for p in &mesh.vertices_mm {
            for x in p { hash.update(x.to_le_bytes()); }
        }
        for face in &mesh.triangles {
            for id in face { hash.update(id.to_le_bytes()); }
        }
        let surface_sha256 = format!("{:x}", hash.finalize());
        if let Some(saved) = previous {
            if saved.surface_sha256 != surface_sha256 || saved.candidate_id != cfg.id
                || saved.vertices.len() != cfg.gates.len() {
                return Err("Saved gate positions belong to another surface or runner".into());
            }
            for (gate, &vertex) in cfg.gates.iter_mut().zip(&saved.vertices) {
                if let Some(id) = vertex {
                    gate.pos_mm = *mesh.vertices_mm.get(id as usize).ok_or("Invalid saved gate vertex")?;
                }
            }
            disjoint_gates(mesh, &cfg.gates)?;
            Ok(saved)
        } else {
            Ok(Self { candidate_id: cfg.id.clone(), surface_sha256, vertices: vec![None; cfg.gates.len()] })
        }
    }
}

/// Move a reference runner gate on the M02 mesh or labelled example.
/// Snaps `gate_index` (1-based `1..=N`) to the closest vertex and recomputes
/// Layer-1 Fast-Flow + clamping force + robot TCO, writes updated binary `SMFD` `.mfield`,
/// and returns exact before/after telemetry.
#[allow(clippy::too_many_arguments)]
pub fn drag_gate_on_m02_surface(
    resin_id: &str,
    candidate_id: &str,
    gate_index_1based: usize,
    pos_mm: Option<[f64; 3]>,
    delta_mm: Option<[f64; 3]>,
    baseline_robot_tco_cny: f64,
    stl_override: Option<&Path>,
    mfield_out_path: Option<&Path>,
) -> Result<MoldflowDragGateResult, String> {
    move_reference_gate(
        resin_id, candidate_id, gate_index_1based, pos_mm, delta_mm,
        baseline_robot_tco_cny, stl_override, mfield_out_path, None,
    ).map(|(result, _)| result)
}

#[allow(clippy::too_many_arguments)]
pub fn move_reference_gate(
    resin_id: &str,
    candidate_id: &str,
    gate_index_1based: usize,
    pos_mm: Option<[f64; 3]>,
    delta_mm: Option<[f64; 3]>,
    baseline_robot_tco_cny: f64,
    stl_override: Option<&Path>,
    mfield_out_path: Option<&Path>,
    previous: Option<GateLocations>,
) -> Result<(MoldflowDragGateResult, GateLocations), String> {
    let mat = find_material(resin_id)?;
    let mesh = load_m02_shell_mesh(stl_override)?;
    let mut cfg = default_m02_gate_candidates()
        .into_iter()
        .find(|c| c.id.eq_ignore_ascii_case(candidate_id))
        .ok_or_else(|| format!("Unknown gate candidate '{}'", candidate_id))?;

    if gate_index_1based == 0 || gate_index_1based > cfg.gates.len() {
        return Err(format!(
            "gate_index {} out of bounds for {} (1..={})",
            gate_index_1based,
            cfg.id,
            cfg.gates.len()
        ));
    }

    let mut locations = GateLocations::restore(&mesh, &mut cfg, previous)?;
    let before = solve_fast_flow(&mesh, &mat, &cfg, baseline_robot_tco_cny);
    let g_slot = &mut cfg.gates[gate_index_1based - 1];
    let requested = if let Some(p) = pos_mm {
        p
    } else if let Some(d) = delta_mm {
        [
            g_slot.pos_mm[0] + d[0],
            g_slot.pos_mm[1] + d[1],
            g_slot.pos_mm[2] + d[2],
        ]
    } else {
        g_slot.pos_mm
    };

    if pos_mm.is_some()==delta_mm.is_some() || !requested.iter().all(|v|v.is_finite()){
        return Err("Use either a finite absolute position or a relative gate move".into())
    }
    let snapped_vid = nearest_vertex(&mesh, requested);
    let snapped=mesh.vertices_mm[snapped_vid as usize];
    g_slot.pos_mm = snapped;
    locations.vertices[gate_index_1based - 1] = Some(snapped_vid);
    disjoint_gates(&mesh, &cfg.gates)?;

    let (after, vfields) =
        solve_fast_flow_with_vertex_fields(&mesh, &mat, &cfg, baseline_robot_tco_cny);

    let (mfield_path_str, mfield_bytes) = if let Some(out_p) = mfield_out_path {
        let hdr = write_mfield_binary(
            out_p,
            cfg.gates.len() as u32,
            after.fill_time_s as f32,
            after.peak_clamping_force_ton as f32,
            after.peak_melt_temp_c as f32,
            after.estimated_cycle_time_s as f32,
            &vfields,
        )?;
        (Some(out_p.display().to_string()), hdr.size_bytes)
    } else {
        (None, 0)
    };

    let clamping_delta = ((after.peak_clamping_force_ton - before.peak_clamping_force_ton) * 100.0)
        .round()
        / 100.0;

    Ok((MoldflowDragGateResult {
        part_id: "M02_bottom_shell".to_string(),
        candidate_id: cfg.id,
        gate_index: gate_index_1based,
        requested_pos_mm: requested,
        snapped_pos_mm: snapped,
        solve_time_ms: after.solve_time_ms,
        before_clamping_ton: before.peak_clamping_force_ton,
        after_clamping_ton: after.peak_clamping_force_ton,
        clamping_delta_ton: clamping_delta,
        before_peak_temp_c: before.peak_melt_temp_c,
        after_peak_temp_c: after.peak_melt_temp_c,
        before_robot_tco_cny: before.robot_tco_cny.ok_or("Missing reference runner budget")?,
        after_robot_tco_cny: after.robot_tco_cny.ok_or("Missing dragged runner budget")?,
        alu_safety_pass: after.alu_safety_limit_pass,
        mfield_path: mfield_path_str,
        mfield_size_bytes: mfield_bytes,
        candidate: after,
    }, locations))
}

fn disjoint_gates(mesh: &fast_flow::ShellMesh, gates: &[solid_domain::GatePoint]) -> Result<(), String> {
    let mut sites: Vec<([f64; 3], f64)> = Vec::new();
    for gate in gates {
        let point = mesh.vertices_mm[nearest_vertex(mesh, gate.pos_mm) as usize];
        for (other, diameter) in &sites {
            let d2 = (0..3).map(|k| (point[k] - other[k]).powi(2)).sum::<f64>();
            if d2 < ((diameter + gate.diameter_mm) / 2.).powi(2) {
                return Err("Gate openings overlap on the reference surface".into());
            }
        }
        sites.push((point, gate.diameter_mm));
    }
    Ok(())
}

/// Screen one of the M02 reference runners or an unpriced custom layout.
pub fn run_fast_flow_candidate(
    resin_id: &str,
    candidate_id: &str,
    stl_override: Option<&Path>,
    custom_cfg: Option<GateCandidateConfig>,
    baseline_robot_tco_cny: f64,
) -> Result<MoldflowCandidateResult, String> {
    let mat = find_material(resin_id)?;
    let mesh = load_m02_shell_mesh(stl_override)?;
    let candidate_id = candidate_id.trim();
    if let Some(mut c) = custom_cfg {
        c.id = c.id.trim().to_owned();
        if c.id.is_empty() || !c.id.eq_ignore_ascii_case(candidate_id)
            || !(1..=64).contains(&c.gates.len())
            || !c.fill_time_s.is_finite() || c.fill_time_s <= 0.
            || !c.sprue_diam_mm.is_finite() || c.sprue_diam_mm < 0.
            || c.runner_kind.trim().is_empty()
            || !c.gates.iter().any(|g| g.valve_delay_s == 0.)
        {
            return Err("Provide a named runner with 1 to 64 gates and at least one open at fill start".into());
        }
        let mut ids = std::collections::BTreeSet::new();
        for gate in &mut c.gates {
            if gate.id.trim().is_empty() || !ids.insert(gate.id.trim().to_owned())
                || !(0.4..=8.).contains(&gate.diameter_mm)
                || !(0.0..c.fill_time_s).contains(&gate.valve_delay_s)
                || (0..3).any(|k| !(mesh.bbox_min_mm[k]..=mesh.bbox_max_mm[k]).contains(&gate.pos_mm[k]))
            {
                return Err("Invalid reference gate ID, diameter, delay or position".into());
            }
            gate.pos_mm = mesh.vertices_mm[nearest_vertex(&mesh, gate.pos_mm) as usize];
        }
        disjoint_gates(&mesh, &c.gates)?;
        return Ok(fast_flow::evaluate_layout(&mesh, &mat, &c, baseline_robot_tco_cny, false).0);
    }
    let cfg = default_m02_gate_candidates()
        .into_iter()
        .find(|c| c.id.eq_ignore_ascii_case(candidate_id))
        .ok_or_else(|| format!("Unknown gate candidate '{}'", candidate_id))?;
    Ok(solve_fast_flow(&mesh, &mat, &cfg, baseline_robot_tco_cny))
}

/// Run the full Dual-Layer Moldflow evaluation:
/// 1) Pure-Rust PPTX ingest of Shenzhen PTC factory report (when present)
/// 2) Layer-1 Fast-Flow / 2.5D Hele-Shaw across all 4 gate candidates (`G0`, `G1`, `G2`, `G3`)
/// 3) Layer-2 Zero-Docker OpenFOAM-v2612 3D case generation (when `openfoam_root` provided)
pub fn run_full_moldflow_reconciliation(
    resin_id: &str,
    pptx_override: Option<&Path>,
    stl_override: Option<&Path>,
    openfoam_root: Option<&Path>,
    baseline_robot_tco_cny: f64,
) -> Result<MoldflowReconciliationReport, String> {
    run_reference_layouts(resin_id,pptx_override,stl_override,openfoam_root,baseline_robot_tco_cny,None)
}
pub fn run_reference_layouts(
    resin_id:&str,pptx_override:Option<&Path>,stl_override:Option<&Path>,
    openfoam_root:Option<&Path>,baseline_robot_tco_cny:f64,
    names:Option<&[String]>,
)->Result<MoldflowReconciliationReport,String>{
    let selection=openfoam::reference_selection(names)?;
    let mat = find_material(resin_id)?;
    let (def_pptx, _) = default_moldflow_asset_paths();
    let pptx_path = pptx_override.map(|p| p.to_path_buf()).or(def_pptx);
    let factory_baseline: Option<FactoryPptxReport> = match pptx_path {
        Some(p) => Some(parse_factory_moldflow_pptx(&p)?),
        None => None,
    };

    let mesh = load_m02_shell_mesh(stl_override)?;
    let configs = default_m02_gate_candidates();

    let mut candidates = Vec::with_capacity(configs.len());
    let mut openfoam_cases: Vec<OpenFoamCaseSummary> = Vec::new();
    for cfg in &configs {
        if !selection.contains(&cfg.id){continue}
        candidates.push(solve_fast_flow(&mesh, &mat, cfg, baseline_robot_tco_cny));
        if let Some(root) = openfoam_root {
            openfoam_cases.push(generate_openfoam_case(root, &mat, cfg)?);
        }
    }

    Ok(MoldflowReconciliationReport {
        part_id: "M02_bottom_shell".to_string(),
        resin: mat,
        factory_baseline,
        candidates,
        recommended_candidate_id: String::new(),
        openfoam_cases,
        alu_clamping_safe_limit_ton: ALU_CLAMPING_SAFE_LIMIT_TON,
    })
}

/// Export a review record. Chart scale labels and empirical scenario
/// estimates cannot establish an approved mold, press size or release.
pub fn render_factory_reconciliation_markdown(rep: &MoldflowReconciliationReport) -> String {
    use std::fmt::Write;
    let mut md = String::from("# M02 底壳 · 浇口预演对照记录\n\n仅供方案复核，未签核。工厂图表与预演的几何、浇口及工况需另行核对。\n\n");
    if let Some(fb) = &rep.factory_baseline {
        let [x,y,z] = fb.part_dims_mm;
        let _ = writeln!(md, "## 工厂报告\n\n文件 SHA-256 `{}`  ·  {} 页  ·  {} 单元  ·  {x} × {y} × {z} mm\n",
            fb.sha256, fb.slide_count, fb.element_count);
        let _ = writeln!(md, "设定充填 {} s，保压 {} s，熔体 {} °C，模具 {} °C，机台压力上限 {} MPa。\n",
            fb.filling_time_s,fb.packing_time_s,fb.melt_temp_c,fb.mold_temp_c,fb.max_machine_pressure_mpa);
        let _ = writeln!(md,"已识别 {} / 6 个图例或坐标轴上限。读数仅代表图中刻度，未识别项无结论。\n",fb.chart_readings.len());
        md.push_str("| 图表 | 幻灯片 | 上限 | 图片 SHA-256 |\n|---|---:|---:|---|\n");
        for chart in &fb.chart_readings {
            let _=writeln!(md,"| {} | {} | {} {} | `{}` |",chart.key,chart.slide_number,chart.label,chart.unit,chart.media_sha256);
        }
        for issue in &fb.advisor_issues {
            let _=writeln!(md,"\n- 第 {} 页 · {}",issue.slide_number, issue.kind.replace(['<','>', '[', ']','\n'], ""));
        }
        if fb.blank_conclusion_slide_detected { md.push_str("\n结论页包含待填写提示，需复核。\n"); }
    } else { md.push_str("未读取工厂报告，缺少外部对照。\n"); }
    let _ = writeln!(md,"\n## M02 参考预演 · {} {}\n",rep.resin.producer,rep.resin.grade_name);
    if let Some(c)=rep.candidates.first() {
        let _=writeln!(md,"{}，{} 面，{:?} mm。\n",c.geometry_source,c.mesh_triangles,c.mesh_dims_mm);
    }
    md.push_str("预演使用参考件的经验压力、温升与成本模型。浇口和排气候选点需在实际模具上复核。无机台或模具寿命承诺。\n\n");
    md.push_str("| 方案 | 浇口数 | 设定充填 s | 估算锁模 t | 估算熔温 °C | 估算周期 s | 末端候选点 |\n|---|---:|---:|---:|---:|---:|---:|\n");
    for c in &rep.candidates {
        let _=writeln!(md,"| {} | {} | {:.2} | {:.1} | {:.1} | {:.1} | {} |",c.candidate_id,c.gates.len(),
            c.fill_time_s, c.peak_clamping_force_ton,c.peak_melt_temp_c,c.estimated_cycle_time_s,c.vent_locations_mm.len());
    }
    for c in &rep.candidates {
        let _=writeln!(md,"\n### {} 预设位置（mm）\n",c.candidate_id);
        for (i,g) in c.gates.iter().enumerate(){
            let _=writeln!(md,"- 浇口 {} · {:?} · Ø{} mm · 延时 {} s",i+1,g.pos_mm,g.diameter_mm,g.valve_delay_s);
        }
        for (i,v) in c.vent_locations_mm.iter().enumerate(){
            let _=writeln!(md,"- 排气候选 {} · ({:.2}, {:.2}, {:.2})",i+1,v[0],v[1],v[2]);
        }
    }
    if !rep.openfoam_cases.is_empty(){
        md.push_str("\n## OpenFOAM 输入草案 · 本次未执行体积求解\n\n");
        for of in &rep.openfoam_cases{
            let _=writeln!(md,"- {} · {} · {} 个文件 · {}",of.candidate_id,of.solver,of.files_generated.len(),of.verification_status);
        }
    }
    md
}

#[cfg(test)]
mod tests {
    use super::*;
    use field_io::{validate_meshbin, validate_mfield};
    use materials::{cross_wlf_viscosity_pa_s, tait_density_kg_m3};

    #[test]
    fn cross_wlf_and_tait_pvt_are_physically_accurate_for_pc345k() {
        let mat = find_material("pc_abs_pc345k").unwrap();
        assert_eq!(mat.grade_name, "WONDERLOY PC-345K");
        assert!((mat.shrinkage_pct - 0.55).abs() < 1e-6);

        let eta_10 = cross_wlf_viscosity_pa_s(&mat, 235.0, 10.0, 20e6);
        let eta_1000 = cross_wlf_viscosity_pa_s(&mat, 235.0, 1000.0, 20e6);
        let eta_10000 = cross_wlf_viscosity_pa_s(&mat, 235.0, 10_000.0, 20e6);
        assert!(eta_10 > eta_1000 && eta_1000 > eta_10000);
        assert!(eta_1000 > 30.0 && eta_1000 < 1500.0, "eta_1000={}", eta_1000);

        let eta_250 = cross_wlf_viscosity_pa_s(&mat, 250.0, 1000.0, 20e6);
        assert!(eta_250 < eta_1000);

        let rho_melt_0 = tait_density_kg_m3(&mat, 235.0, 0.0);
        let rho_melt_50 = tait_density_kg_m3(&mat, 235.0, 50e6);
        let rho_solid = tait_density_kg_m3(&mat, 25.0, 0.0);
        assert!(rho_melt_50 > rho_melt_0);
        assert!(rho_solid > rho_melt_0);
        assert!(rho_solid > 1050.0 && rho_solid < 1250.0, "rho_solid={}", rho_solid);
    }

    #[test]
    fn fast_flow_four_gate_candidates_and_openfoam_cases_portable() {
        let out_of = std::env::temp_dir().join("solid_moldflow_openfoam_test");
        let _ = std::fs::remove_dir_all(&out_of);
        let rep = run_full_moldflow_reconciliation("pc_abs_pc345k", None, None, Some(&out_of), 1680.0)
            .expect("full moldflow must succeed");
        assert_eq!(rep.candidates.len(), 4);
        assert_eq!(rep.openfoam_cases.len(), 4);

        let g0 = rep.candidates.iter().find(|c| c.candidate_id == "G0").unwrap();
        let g1 = rep.candidates.iter().find(|c| c.candidate_id == "G1").unwrap();
        let g2 = rep.candidates.iter().find(|c| c.candidate_id == "G2").unwrap();
        let g3 = rep.candidates.iter().find(|c| c.candidate_id == "G3").unwrap();

        assert!(rep.recommended_candidate_id.is_empty() && rep.candidates.iter().all(|g|!g.recommended));
        if g0.geometry_source=="synthetic_example"{
            assert!(g0.peak_clamping_force_ton>650.0);
            assert!(g0.recommended_press_ton.is_none());
            assert_eq!(g0.vent_locations_mm.len(),8);
            assert!(!g1.front_cosmetic_weld_line);
        }else{
            // Front intersections on the actual archived M02 mesh used
            // to be hidden solely because this was labelled G1.
            assert!(g1.front_cosmetic_weld_line);
            assert!((g0.peak_clamping_force_ton-166.30).abs()<0.10);
        }
        for c in &rep.candidates{
            assert!(c.peak_clamping_force_ton>0.);
            assert!(c.peak_cavity_pressure_mpa<c.max_injection_pressure_mpa);
            assert_eq!(c.clamping_curve.last().unwrap().clamping_force_ton,c.peak_clamping_force_ton);
            assert_eq!(c.clamping_curve.last().unwrap().sprue_pressure_mpa,c.max_injection_pressure_mpa);
        }
        assert!(g0.degradation_risk);
        assert!(g1.peak_clamping_force_ton <= 295.0, "g1 clamp={}", g1.peak_clamping_force_ton);
        assert!(g1.peak_melt_temp_c < 250.0, "g1 temp={}", g1.peak_melt_temp_c);
        assert!(!g1.degradation_risk);
        assert_eq!(g1.air_trap_count, 14);
        assert!(g1.alu_safety_limit_pass);
        assert!((g1.m02_piece_cost_cny.unwrap() - 54.0).abs() < 1e-6);
        assert!((g1.robot_tco_cny.unwrap() - 1666.0).abs() < 1e-6);
        assert!(g2.peak_clamping_force_ton < g0.peak_clamping_force_ton);
        assert_eq!(g3.gates.len(), 5);
        assert!(g1.solve_time_ms < 1500, "Fast-Flow must be < 1.5s, got {} ms", g1.solve_time_ms);

        for of in &rep.openfoam_cases {
            assert_eq!(of.files_generated.len(), 12);
            assert!(!Path::new(&of.case_dir).join("Allrun").exists());
            assert!(Path::new(&of.case_dir).join("REVIEW.md").is_file());
            assert!(of.verification_status.contains("no_volume_solve"));
            assert!(of.solver.contains("diagnostics only"));
            assert!(of.zero_docker);
            assert!(!of.docker_available);
            assert!(Path::new(&of.case_dir).join("constant/thermophysicalProperties").is_file());
            assert!(Path::new(&of.case_dir).join("system/controlDict").is_file());
        }
    }

    #[test]
    fn binary_meshbin_mfield_and_interactive_gate_drag_portable() {
        let tmp = std::env::temp_dir().join(format!("solid_mf_v13_io_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&tmp);
        std::fs::create_dir_all(&tmp).unwrap();

        let mb_path = tmp.join("m02_pure_shell.meshbin");
        let hdr = export_m02_shell_meshbin(None, &mb_path).expect("export meshbin");
        let val = validate_meshbin(&mb_path).expect("validate meshbin");
        assert_eq!(val.num_triangles, hdr.num_triangles);
        assert_eq!(val.size_bytes, 12 + (val.num_triangles as u64) * 3 * 24);

        let mf_path = tmp.join("m02_g1_dragged.mfield");
        let dragged = drag_gate_on_m02_surface(
            "pc_abs_pc345k",
            "G1",
            2,
            None,
            Some([0.0, 18.0, 0.0]),
            1680.0,
            None,
            Some(&mf_path),
        )
        .expect("drag_gate_on_m02_surface must succeed");
        assert_eq!(dragged.gate_index, 2);
        assert!(dragged.solve_time_ms < 250, "drag took {} ms", dragged.solve_time_ms);
        let mf_hdr = validate_mfield(&mf_path).expect("validate mfield");
        assert_eq!(mf_hdr.num_vertices, val.num_triangles * 3);
        assert_eq!(mf_hdr.num_gates, 4);

        let env = detect_openfoam_environment();
        assert!(env.zero_docker);

        let _ = std::fs::remove_dir_all(&tmp);
    }

    #[test]
    fn real_pptx_and_30082_tri_m02_stl_when_present_on_m3() {
        let (pptx_opt, stl_opt) = default_moldflow_asset_paths();
        if std::env::var_os("SOLID_STRICT").is_some() {
            assert!(pptx_opt.is_some() && stl_opt.is_some(), "Missing factory fixtures");
        }
        if let Some(pptx_p) = pptx_opt {
            let fb = parse_factory_moldflow_pptx(&pptx_p).expect("real PPTX parse must succeed");
            assert_eq!(fb.slide_count, 33);
            assert!(fb.embedded_media_count >= 40);
            assert_eq!(fb.element_count, 539_936);
            assert_eq!(fb.polymer_type, "PC+ABS");
            assert!(fb.grade_name.contains("PC-345K"));
            assert_eq!(fb.producer, "CHI-MEI");
            assert!((fb.filling_time_s - 3.25).abs() < 0.01);
            assert!((fb.packing_time_s - 9.55).abs() < 0.01);
            assert!((fb.max_machine_pressure_mpa - 158.0).abs() < 0.5);
            assert_eq!(fb.advisor_issues.len(), 3);
            assert!(fb.blank_conclusion_slide_detected);
        }
        if let Some(stl_p) = stl_opt {
            let mesh = extract_m02_shell_from_stl(&stl_p).expect("real M02 STL extraction must succeed");
            assert_eq!(mesh.triangles.len(), 30_082);
            let mat = find_material("pc_abs_pc345k").unwrap();
            let g1_cfg = default_m02_gate_candidates().into_iter().find(|c| c.id == "G1").unwrap();
            let g1 = solve_fast_flow(&mesh, &mat, &g1_cfg, 1680.0);
            assert_eq!(g1.mesh_triangles, 30_082);
            assert!(g1.solve_time_ms < 1500, "Real 30,082-tri solve took {} ms", g1.solve_time_ms);
            assert!(g1.peak_clamping_force_ton <= 295.0, "real M02 g1 clamp={}", g1.peak_clamping_force_ton);
        }
    }
}

/// Reserve a unique run directory, leaving previous studies intact.
pub(crate) fn case_directory(root:&std::path::Path,prefix:&str)->Result<std::path::PathBuf,String>{
    std::fs::create_dir_all(root).map_err(|e|e.to_string())?;
    let stamp=std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_err(|e|e.to_string())?.as_nanos();
    let dir=root.join(format!("{prefix}-{stamp}-{}",std::process::id()));
    std::fs::create_dir(&dir).map_err(|e|e.to_string())?;
    dir.canonicalize().map_err(|e|e.to_string())
}

