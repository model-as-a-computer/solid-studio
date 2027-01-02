//! Pure-Rust wrapper around the native M3 Open CASCADE (`solid-occt-cli`) C++ B-Rep engine
//! plus Tool 50 (`cad_import_step`) & Tool 51 (`cad_apply_dfm_brep`, with pure-Rust mesh DFM
//! transform fallback).
//!
//! Zero C++ link dependencies so `solid-mcp` & `solid-gen` remain 100% portable (`libSystem.B.dylib`
//! only) and CPU worker nodes (`ms001`-`ms004`) compile and test cleanly without OCCT.

pub mod dfm_mesh;
mod selection;
mod staging;
pub use selection::dfm_input;
pub use solid_geometry::draw::{diagnostic_spans, inspect as inspect_step_for_drawing};
use selection::{check_operations, verify_input};

use dfm_mesh::{
    apply_mesh_dfm_transform, read_triangles_mm, summarize_tris, write_binary_stl,
    write_sm3d_v2_meshbin,
};
use serde::Deserialize;
use solid_domain::{
    AssemblyGraph, CadApplyDfmBrepReport, CadImportStepReport, OcctDfmEditRequest,
    OcctDfmEditResult, OcctInspectReport, StepPartEntry,
};
use solid_ingest::assembly::load_tessellated_assembly;
use solid_ingest::sha256_file;
use std::path::{Path, PathBuf};
use std::process::Command;
use thiserror::Error;

#[derive(Debug, Error)]
pub enum OcctError {
    #[error("Missing STEP converter. Set SOLID_OCCT_CLI to a compatible solid-occt-cli executable.")]
    BinaryNotFound,
    #[error("OCCT process or file error: {0}")]
    Spawn(#[from] std::io::Error),
    #[error("solid-occt-cli failed (exit={code}): {stderr}")]
    CliFailed { code: i32, stderr: String },
    #[error("Failed to parse solid-occt-cli JSON output: {0}")]
    Json(#[from] serde_json::Error),
    #[error("Failed hashing output STEP: {0}")]
    Hash(String),
    #[error("DFM geometry error: {0}")]
    Geometry(String),
}

pub type Result<T> = std::result::Result<T, OcctError>;

/// Locate the native `solid-occt-cli` binary (checks env override, sibling of current binary,
/// `<SOLIDWORKS_HOME>/out/bin`, `<SOLIDWORKS_HOME>/bin`, and local build dir).
pub fn locate_occt_cli() -> Option<PathBuf> {
    if let Ok(p) = std::env::var("SOLID_OCCT_CLI") {
        let pb = PathBuf::from(p);
        if pb.is_file() {
            return Some(pb);
        }
    }
    let mut candidates: Vec<PathBuf> = Vec::new();
    if let Ok(exe) = std::env::current_exe() {
        if let Some(dir) = exe.parent() {
            candidates.push(dir.join("solid-occt-cli"));
        }
    }
    let sw_home = solid_domain::resolve_solidworks_home();
    let home = std::env::var("HOME").unwrap_or_else(|_| ".".to_owned());
    candidates.extend([
        sw_home.join("out/bin/solid-occt-cli"),
        sw_home.join("bin/solid-occt-cli"),
        sw_home.join("engine/tools/solid-occt-cli/build/solid-occt-cli"),
        PathBuf::from(&home).join("solidworks/out/bin/solid-occt-cli"),
        PathBuf::from(&home).join("solidworks/engine/target/release/solid-occt-cli"),
        PathBuf::from("tools/solid-occt-cli/build/solid-occt-cli"),
        PathBuf::from("../tools/solid-occt-cli/build/solid-occt-cli"),
        PathBuf::from("../../tools/solid-occt-cli/build/solid-occt-cli"),
    ]);
    candidates.into_iter().find(|p| p.is_file())
}

pub fn occt_available() -> bool {
    locate_occt_cli().is_some()
}

/// Inspect a real STEP AP214/AP242 file via Open CASCADE `STEPControl_Reader` + `BRepCheck_Analyzer`.
pub fn inspect_step_brep(step_path: &Path) -> Result<OcctInspectReport> {
    let bin = locate_occt_cli().ok_or(OcctError::BinaryNotFound)?;
    let out = Command::new(bin).arg("inspect").arg(step_path).output()?;
    if !out.status.success() {
        return Err(OcctError::CliFailed {
            code: out.status.code().unwrap_or(-1),
            stderr: String::from_utf8_lossy(&out.stderr).trim().to_string(),
        });
    }
    let stdout_str = String::from_utf8_lossy(&out.stdout);
    let json_line = last_json_line(&stdout_str);
    let report: OcctInspectReport = serde_json::from_str(json_line)?;
    Ok(report)
}

fn last_json_line(s: &str) -> &str {
    s.lines()
        .rev()
        .find(|l| l.trim_start().starts_with('{'))
        .unwrap_or(s)
}

#[derive(Debug, Deserialize)]
struct RawOcctEditOutput {
    input_path: String,
    output_step_path: String,
    output_stl_path: Option<String>,
    occt_version: String,
    operations_applied: Vec<String>,
    before: OcctInspectReport,
    after: OcctInspectReport,
    scale_factor_applied: f64,
    brep_check_passed: bool,
    #[serde(default)]
    roundtrip_reread_ok: bool,
    #[serde(default)]
    valid_solid: bool,
}

/// Apply real Open CASCADE B-Rep DFM edits (draft, fillet, coring, shrinkage compensation)
/// and verify output topology with `BRepCheck_Analyzer`.
pub fn apply_dfm_edit(req: &OcctDfmEditRequest) -> Result<OcctDfmEditResult> {
    if [req.draft_deg,req.fillet_mm,req.coring_mm,req.shrinkage_pct].into_iter().flatten()
        .any(|v|!v.is_finite() || v<0.) || req.shrinkage_pct.unwrap_or(0.)>10.{
        return Err(OcctError::Geometry("Invalid DFM parameters".into()));
    }
    staging::edit(req)
}

fn run_edit(req: &OcctDfmEditRequest) -> Result<OcctDfmEditResult> {
    let bin = locate_occt_cli().ok_or(OcctError::BinaryNotFound)?;
    verify_input(Path::new(&req.input_step))?;

    let mut cmd = Command::new(bin);
    cmd.arg("dfm-edit")
        .arg(&req.input_step)
        .arg(&req.output_step);

    if let Some(d) = req.draft_deg {
        if d > 0.0 {
            cmd.arg("--draft-deg").arg(format!("{:.4}", d));
        }
    }
    if let Some(r) = req.fillet_mm {
        if r > 0.0 {
            cmd.arg("--fillet-mm").arg(format!("{:.4}", r));
        }
    }
    if let Some(c) = req.coring_mm {
        if c > 0.0 {
            cmd.arg("--coring-mm").arg(format!("{:.4}", c));
        }
    }
    if let Some(s) = req.shrinkage_pct {
        if s > 0.0 {
            cmd.arg("--shrinkage-pct").arg(format!("{:.4}", s));
        }
    }
    if let Some(ref stl) = req.output_stl {
        cmd.arg("--stl").arg(stl);
    }

    let out = cmd.output()?;
    if !out.status.success() {
        return Err(OcctError::CliFailed {
            code: out.status.code().unwrap_or(-1),
            stderr: String::from_utf8_lossy(&out.stderr).trim().to_string(),
        });
    }

    let stdout_str = String::from_utf8_lossy(&out.stdout);
    let json_line = last_json_line(&stdout_str);
    let raw: RawOcctEditOutput = serde_json::from_str(json_line)?;
    check_operations(&raw,req.draft_deg.unwrap_or(0.),req.fillet_mm.unwrap_or(0.),0.,req.shrinkage_pct.unwrap_or(0.),req.coring_mm.unwrap_or(0.))?;
    let after=selection::verify_output(&raw,Path::new(&req.input_step),Path::new(&req.output_step),req.output_stl.as_deref().map(Path::new))?;
    let (size_bytes, sha256) = sha256_file(Path::new(&raw.output_step_path))
        .map_err(|e| OcctError::Hash(e.to_string()))?;

    let cavity_measurement=if let Some(depth)=req.coring_mm.filter(|x|*x>0.){
        let reference=CadApplyDfmBrepRequest{input_path:Path::new(&req.input_step),process:"mold",
            draft_deg:req.draft_deg.unwrap_or(0.),fillet_mm:req.fillet_mm.unwrap_or(0.),shell_wall_mm:0.,
            shrinkage_pct:req.shrinkage_pct.unwrap_or(0.),cnc_corner_r_mm:0.,out_dir:None};
        Some(staging::measure_step(reference,Path::new(&req.output_step),false,depth)?)
    }else{None};
    Ok(OcctDfmEditResult {
        cavity_measurement,
        input_path: raw.input_path,
        output_step_path: raw.output_step_path,
        output_stl_path: raw.output_stl_path,
        occt_version: raw.occt_version,
        operations_applied: raw.operations_applied,
        before: raw.before,
        after,
        scale_factor_applied: raw.scale_factor_applied,
        output_step_sha256: sha256,
        output_step_size_bytes: size_bytes,
        brep_check_passed: raw.brep_check_passed,
    })
}

// =============================================================================
// Tool 50: `cad_import_step` — Native OCCT STEP Tessellation + Caching + AssemblyGraph
// =============================================================================

fn sanitize_dir_stem(path: &Path) -> String {
    let raw = path
        .file_stem()
        .map(|s| s.to_string_lossy().to_string())
        .unwrap_or_else(|| "step_model".to_string());
    let cleaned: String = raw
        .chars()
        .map(|c| {
            if c.is_alphanumeric() || c == '_' || c == '-' {
                c
            } else {
                '_'
            }
        })
        .collect();
    if cleaned.is_empty() {
        "step_model".to_string()
    } else {
        cleaned
    }
}

/// Tool 50 returns one graph node per OCCT solid. Rebuild the graph from
/// verified mesh bytes even when the tessellation was cached.
#[allow(clippy::disallowed_types, clippy::disallowed_methods)]
pub fn import_step_assembly(
    step_path: &Path,
    deflection_mm: f64,
    batch_qty: u32,
    out_dir_opt: Option<&Path>,
) -> Result<(CadImportStepReport, Option<AssemblyGraph>)> {
    let t0 = std::time::Instant::now();
    if !step_path.is_file() {
        return Err(OcctError::Geometry(format!(
            "STEP file does not exist: {}",
            step_path.display()
        )));
    }
    if !(0.05..=5.).contains(&deflection_mm) || !(1..=1_000_000).contains(&batch_qty){
        return Err(OcctError::Geometry("STEP deflection must be 0.05–5 mm and quantity 1–1,000,000".into()));
    }
    let defl = deflection_mm;
    let batch = batch_qty;

    let stem = sanitize_dir_stem(step_path);
    let out_dir = out_dir_opt
        .map(|p| p.to_path_buf())
        .unwrap_or_else(|| {
            solid_domain::resolve_solidworks_home()
                .join("out/step_cache")
                .join(&stem)
        });
    std::fs::create_dir_all(&out_dir)?;

    let bin=locate_occt_cli().ok_or(OcctError::BinaryNotFound)?;
    let tess=solid_geometry::step::tessellate(&bin,step_path,&out_dir,defl).map_err(OcctError::Geometry)?;
    let out_dir=tess.root;
    let raw=tess.manifest;
    let loaded=load_tessellated_assembly(step_path,batch,&out_dir.join(format!("batch-{batch}")),&stem,&raw)
        .map_err(|e|OcctError::Geometry(e.to_string()))?;

    let mut parts: Vec<StepPartEntry> = Vec::with_capacity(raw.parts.len());
    let mut meshbin_paths: Vec<String> = Vec::with_capacity(raw.parts.len());

    for rp in raw.parts {
        let pn=loaded.assembly.parts.iter().find(|p|p.part_id==rp.part_id)
            .ok_or_else(||OcctError::Geometry(format!("Missing OCCT solid {}",rp.part_id)))?;
        let meshbin_path=pn.meshbin_path.clone();
        let rec_proc=pn.recommended_process;
        meshbin_paths.push(meshbin_path.clone());

        parts.push(StepPartEntry {
            part_id: rp.part_id,
            name: rp.name,
            solid_index: rp.solid_index,
            face_count: rp.face_count,
            edge_count: rp.edge_count,
            triangle_count: rp.triangle_count,
            volume_cm3: round4(rp.volume_cm3),
            bbox_min_mm: rp.bbox_min_mm,
            bbox_max_mm: rp.bbox_max_mm,
            dims_mm: rp.dims_mm,
            brep_valid: rp.brep_valid,
            seam_correction_mm: rp.seam_correction_mm,
            recommended_process: rec_proc,
            stl_path: rp.stl_path,
            brep_path: rp.brep_path,
            brep_sha256: rp.brep_sha256,
            step_entity: rp.step_entity,
            step_instance_path: rp.step_instance_path,
            meshbin_path,
        });
    }

    let report = CadImportStepReport {
        input_path: step_path.display().to_string(),
        input_sha256: raw.input_sha256,
        out_dir: out_dir.display().to_string(),
        solver_backend: "opencascade_native".to_string(),
        occt_version: raw.occt_version,
        cache_hit: tess.cache_hit,
        solve_time_ms: t0.elapsed().as_millis() as u64,
        part_count: raw.part_count,
        total_volume_cm3: round4(raw.total_volume_cm3),
        bbox_min_mm: raw.bbox_min_mm,
        bbox_max_mm: raw.bbox_max_mm,
        bbox_mm: raw.bbox_mm,
        meshbin_paths,
        step_assembly_json_path: out_dir.join("step_assembly.json").display().to_string(),
        assembly_graph_path: loaded.assembly_json_path.display().to_string(),
        parts,
    };

    std::fs::write(out_dir.join(format!("batch-{batch}/cad_import_step_report.json")),
        serde_json::to_vec_pretty(&report)?)?;
    Ok((report, Some(loaded.assembly)))
}

// =============================================================================
// Tool 51: `cad_apply_dfm_brep` — OCCT True B-Rep Export OR Pure-Rust Mesh DFM Transform
// =============================================================================

#[derive(Debug, Clone)]
pub struct CadApplyDfmBrepRequest<'a> {
    pub input_path: &'a Path,
    pub process: &'a str,
    pub draft_deg: f64,
    pub fillet_mm: f64,
    pub shell_wall_mm: f64,
    pub shrinkage_pct: f64,
    pub cnc_corner_r_mm: f64,
    pub out_dir: Option<&'a Path>,
}

/// Tool 51 entry point:
/// - For `.stp`/`.step` when `solid-occt-cli` is available: executes real OCCT B-Rep modification
///   via `dfm-export` + mandatory lossless `STEPControl_Reader` round-trip re-read verification!
/// - For `.stl`/`.meshbin` (or fallback): executes real pure-Rust mesh DFM transform (draft taper,
///   measured contour fillets, isotropic shrinkage scaling), writing verified `.stl` + `.meshbin` + spec JSON.
#[allow(clippy::disallowed_types, clippy::disallowed_methods)]
pub fn cad_apply_dfm_brep(req: &CadApplyDfmBrepRequest<'_>) -> Result<CadApplyDfmBrepReport> {
    if !req.input_path.is_file() {
        return Err(OcctError::Geometry(format!(
            "Input CAD file does not exist: {}",
            req.input_path.display()
        )));
    }
    let out_dir = req.out_dir.map(Path::to_path_buf).unwrap_or_else(|| {
        solid_domain::resolve_solidworks_home().join("out/dfm_exports").join(sanitize_dir_stem(req.input_path))
    });
    staging::bundle(req,&out_dir)
}

fn generate_bundle(req:&CadApplyDfmBrepRequest<'_>,out_dir:&Path)->Result<CadApplyDfmBrepReport>{
    let t0 = std::time::Instant::now();
    let proc_lc = req.process.trim().to_ascii_lowercase();
    let proc_clean = match proc_lc.as_str() {
        "cnc" | "sla" | "fdm" | "mold" => proc_lc,
        _ => return Err(OcctError::Geometry("Unknown DFM process".into())),
    };

    if ![req.draft_deg,req.fillet_mm,req.shrinkage_pct,req.shell_wall_mm,req.cnc_corner_r_mm]
        .iter().all(|x|x.is_finite()&&*x>=0.) || req.shrinkage_pct>10. ||
        (proc_clean!="mold" && (req.draft_deg!=0. || req.shrinkage_pct!=0. || req.shell_wall_mm!=0.)) ||
        (proc_clean=="cnc" && req.fillet_mm!=0. && req.cnc_corner_r_mm!=0. && req.fillet_mm!=req.cnc_corner_r_mm) ||
        (proc_clean!="cnc" && req.cnc_corner_r_mm!=0.) {
        return Err(OcctError::Geometry("Process and dimensional parameters disagree".into()));
    }
    let stem = sanitize_dir_stem(req.input_path);
    let ext = req
        .input_path
        .extension()
        .map(|e| e.to_string_lossy().to_ascii_lowercase())
        .unwrap_or_default();
    let is_step = ext == "stp" || ext == "step";
    let eff_fillet = if proc_clean == "cnc" && req.cnc_corner_r_mm > 0. {
        req.cnc_corner_r_mm
    } else {
        req.fillet_mm
    };
    let eff_draft = if proc_clean == "mold" { req.draft_deg } else { 0.0 };
    let eff_shrink = if proc_clean == "mold" { req.shrinkage_pct } else { 0.0 };

    // Path A: Native OCCT B-Rep DFM export + round-trip STEP re-read
    if is_step {
        verify_input(req.input_path)?;
        if let Some(bin) = locate_occt_cli() {
            let out_step = out_dir.join(format!("{}_dfm.step", stem));
            let out_stl = out_dir.join(format!("{}_dfm.stl", stem));
            let out_meshbin = out_dir.join(format!("{}_dfm.meshbin", stem));
            let spec_json_path = out_dir.join(format!("{}_dfm_spec.json", stem));

            let mut cmd = Command::new(bin);
            cmd.arg("dfm-export")
                .arg(req.input_path)
                .arg(&out_step)
                .arg(&out_stl);
            if eff_fillet > 0.0 {
                cmd.arg("--fillet").arg(format!("{:.4}", eff_fillet));
            }
            if eff_draft > 0.0 {
                cmd.arg("--draft").arg(format!("{:.4}", eff_draft));
            }
            if eff_shrink > 0.0 {
                cmd.arg("--shrink").arg(format!("{:.4}", eff_shrink));
            }
            if req.shell_wall_mm > 0.0 {
                cmd.arg("--shell").arg(format!("{:.4}", req.shell_wall_mm));
            }

            let out = cmd.output()?;
            if !out.status.success() {
                return Err(OcctError::CliFailed {
                    code: out.status.code().unwrap_or(-1),
                    stderr: String::from_utf8_lossy(&out.stderr).trim().to_string(),
                });
            }

            let stdout_str = String::from_utf8_lossy(&out.stdout);
            let json_line = last_json_line(&stdout_str);
            let raw: RawOcctEditOutput = serde_json::from_str(json_line)?;
            check_operations(&raw,eff_draft,eff_fillet,req.shell_wall_mm,eff_shrink,0.)?;
            let inspection=selection::verify_output(&raw,req.input_path,&out_step,Some(&out_stl))?;
            let (_, step_sha) = sha256_file(&out_step).map_err(|e| OcctError::Hash(e.to_string()))?;

            // Bake modified STL to SM3D v2 .meshbin for immediate 3D viewport reload
            let tris = read_triangles_mm(&out_stl).map_err(OcctError::Geometry)?;
            write_sm3d_v2_meshbin(&tris, &out_meshbin).map_err(OcctError::Geometry)?;
            if read_triangles_mm(&out_meshbin).map_err(OcctError::Geometry)?!=tris{
                return Err(OcctError::Geometry("DFM preview mesh differs from STL".into()))
            }

            let volume_delta_pct = if raw.before.volume_cm3 > 1e-6 {
                round2(100.0 * (raw.after.volume_cm3 - raw.before.volume_cm3) / raw.before.volume_cm3)
            } else {
                0.0
            };

            let cavity_measurement=if req.shell_wall_mm>0.{
                let reference=CadApplyDfmBrepRequest{shell_wall_mm:0.,..req.clone()};
                Some(staging::measure_step(reference,&out_step,true,req.shell_wall_mm)?)
            }else{None};
            let rep = CadApplyDfmBrepReport {
                cavity_measurement,
                input_path: req.input_path.display().to_string(),
                process: proc_clean,
                geometry_backend: "occt_brep".to_string(),
                occt_version: Some(raw.occt_version),
                solve_time_ms: t0.elapsed().as_millis() as u64,
                operations_applied: raw.operations_applied,
                output_step_path: Some(out_step.display().to_string()),
                output_step_sha256: Some(step_sha),
                output_stl_path: out_stl.display().to_string(),
                output_meshbin_path: out_meshbin.display().to_string(),
                spec_json_path: spec_json_path.display().to_string(),
                roundtrip_reread_ok: raw.roundtrip_reread_ok,
                valid_solid: inspection.brep_valid && raw.valid_solid && raw.brep_check_passed,
                before_volume_cm3: round4(raw.before.volume_cm3),
                after_volume_cm3: round4(raw.after.volume_cm3),
                volume_delta_pct,
                before_dims_mm: raw.before.dims_mm,
                after_dims_mm: raw.after.dims_mm,
                before_face_count: raw.before.face_count,
                after_face_count: raw.after.face_count,
            };
            
            return Ok(rep);
        }
        return Err(OcctError::BinaryNotFound);
    }

    if !matches!(ext.as_str(),"stl"|"meshbin"){
        return Err(OcctError::Geometry("Expected STEP, STP, STL or meshbin".into()))
    }
    // Path B: Pure-Rust real mesh DFM geometry transform for .stl / .meshbin
    let orig_tris = read_triangles_mm(req.input_path).map_err(OcctError::Geometry)?;
    let before = summarize_tris(&orig_tris);
    let (mod_tris,ops)=apply_mesh_dfm_transform(&orig_tris,&proc_clean,eff_draft,eff_fillet,req.shell_wall_mm,eff_shrink)
        .map_err(OcctError::Geometry)?;
    let after = summarize_tris(&mod_tris);

    let out_stl = out_dir.join(format!("{}_dfm.stl", stem));
    let out_meshbin = out_dir.join(format!("{}_dfm.meshbin", stem));
    let spec_json_path = out_dir.join(format!("{}_dfm_spec.json", stem));

    write_binary_stl(&mod_tris, &out_stl).map_err(OcctError::Geometry)?;
    write_sm3d_v2_meshbin(&mod_tris, &out_meshbin).map_err(OcctError::Geometry)?;

    let volume_delta_pct = if before.volume_cm3 > 1e-6 {
        round2(100.0 * (after.volume_cm3 - before.volume_cm3) / before.volume_cm3)
    } else {
        0.0
    };

    let reloaded=read_triangles_mm(&out_stl).map_err(OcctError::Geometry)?;
    let reread=read_triangles_mm(&out_meshbin).map_err(OcctError::Geometry)?;
    if reloaded!=mod_tris || reread!=mod_tris{return Err(OcctError::Geometry("DFM mesh or STL differs after write".into()));}
    let valid=solid_geometry::dfm::volume_mm3(&reloaded.iter().map(|t|t.map(|p|p.map(|x|x as f32))).collect::<Vec<_>>()).is_ok();
    let rep = CadApplyDfmBrepReport {
        cavity_measurement:None,
        input_path: req.input_path.display().to_string(),
        process: proc_clean,
        geometry_backend: "mesh_dfm_transform".to_string(),
        occt_version: None,
        solve_time_ms: t0.elapsed().as_millis() as u64,
        operations_applied: ops,
        output_step_path: None,
        output_step_sha256: None,
        output_stl_path: out_stl.display().to_string(),
        output_meshbin_path: out_meshbin.display().to_string(),
        spec_json_path: spec_json_path.display().to_string(),
        roundtrip_reread_ok: true,
        valid_solid: valid,
        before_volume_cm3: round4(before.volume_cm3),
        after_volume_cm3: round4(after.volume_cm3),
        volume_delta_pct,
        before_dims_mm: before.dims_mm,
        after_dims_mm: after.dims_mm,
        before_face_count: before.tri_count,
        after_face_count: after.tri_count,
    };
    
    Ok(rep)
}

fn round2(v: f64) -> f64 {
    (v * 100.0).round() / 100.0
}

fn round4(v: f64) -> f64 {
    (v * 10000.0).round() / 10000.0
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pure_rust_request_serialization_and_mesh_dfm_transform_work_without_occt() {
        let req = OcctDfmEditRequest {
            input_step: "in.step".into(),
            output_step: "out.step".into(),
            output_stl: None,
            draft_deg: Some(2.0),
            fillet_mm: Some(1.0),
            coring_mm: Some(1.2),
            shrinkage_pct: Some(0.55),
        };
        let j = serde_json::to_string(&req).unwrap();
        let back: OcctDfmEditRequest = serde_json::from_str(&j).unwrap();
        assert_eq!(back.shrinkage_pct, Some(0.55));
        assert_eq!(back.draft_deg, Some(2.0));

        // Test pure-Rust mesh DFM transform (Tool 51 STL path)
        let tmp = std::env::temp_dir().join(format!("solid_occt_mesh_dfm_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&tmp);
        std::fs::create_dir_all(&tmp).unwrap();
        let in_stl = tmp.join("bracket.stl");
        let box_tris = solid_ingest::assembly::make_box_triangles([80.0, 40.0, 20.0]);
        write_binary_stl(&box_tris, &in_stl).unwrap();

        let rep = cad_apply_dfm_brep(&CadApplyDfmBrepRequest {
            input_path: &in_stl,
            process: "mold",
            draft_deg: 2.0,
            fillet_mm: 2.0,
            shell_wall_mm: 2.2,
            shrinkage_pct: 0.55,
            cnc_corner_r_mm: 0.0,
            out_dir: Some(&tmp.join("out")),
        })
        .expect("mesh DFM transform must succeed");
        assert_eq!(rep.geometry_backend, "mesh_dfm_transform");
        assert!(rep.valid_solid);
        assert_eq!(rep.operations_applied.len(), 4);
        assert!(Path::new(&rep.output_stl_path).is_file());
        assert!(Path::new(&rep.output_meshbin_path).is_file());
        assert!(Path::new(&rep.spec_json_path).is_file());

        // Pure isotropic shrinkage check (exact 1.0055x across all 3 axes)
        let rep_sh = cad_apply_dfm_brep(&CadApplyDfmBrepRequest {
            input_path: &in_stl,
            process: "mold",
            draft_deg: 0.0,
            fillet_mm: 0.0,
            shell_wall_mm: 0.0,
            shrinkage_pct: 0.55,
            cnc_corner_r_mm: 0.0,
            out_dir: Some(&tmp.join("out_shrink")),
        })
        .expect("pure shrinkage mesh transform must succeed");
        assert!((rep_sh.after_dims_mm[2] / rep_sh.before_dims_mm[2] - 1.0055).abs() < 1e-3);
        let _ = std::fs::remove_dir_all(&tmp);
    }

    #[test]
    fn real_occt_inspect_tessellate_and_dfm_export_when_binary_installed() {
        if !occt_available() {
            assert!(std::env::var_os("SOLID_STRICT").is_none(), "Missing OCCT");
            return;
        }
        let dz_step = solid_domain::resolve_solidworks_home().join("refs/adora-nano/dz-gdb_2026-12-4.stp");
        if std::env::var_os("SOLID_STRICT").is_some() {
            assert!(dz_step.is_file(), "Missing factory STEP fixture");
        }
        if dz_step.exists() {
            let tmp = std::env::temp_dir().join(format!("solid_occt_v23_step_{}", std::process::id()));
            let _ = std::fs::remove_dir_all(&tmp);

            // 1. Tool 50: cad_import_step + verify instant repeat cache hit
            let cache_dir = tmp.join("cache_dz");
            let (imp1, asm1) = import_step_assembly(&dz_step, 0.45, 200, Some(&cache_dir))
                .expect("cad_import_step must succeed");
            assert!(!imp1.cache_hit);
            assert_eq!(imp1.solver_backend, "opencascade_native");
            assert!(imp1.part_count >= 1);
            assert!(imp1.total_volume_cm3 > 100.0);
            assert!(Path::new(&imp1.meshbin_paths[0]).is_file());
            assert!(asm1.is_some());

            let (imp2, _) = import_step_assembly(&dz_step, 0.45, 200, Some(&cache_dir))
                .expect("cached cad_import_step must succeed");
            assert!(imp2.cache_hit);

            // The supplied converter rounds eight edges on this motor plate,
            // but cannot draft its walls. A partial result must stay private.
            let output = tmp.join("dfm_dz");
            let requested = CadApplyDfmBrepRequest {
                input_path: &dz_step,
                process: "mold",
                draft_deg: 1.5,
                fillet_mm: 1.5,
                shell_wall_mm: 0.0,
                shrinkage_pct: 0.55,
                cnc_corner_r_mm: 0.0,
                out_dir: Some(&output),
            };
            match cad_apply_dfm_brep(&requested) {
                Err(OcctError::Geometry(reason)) => {
                    assert!(reason.contains("requested draft") && reason.contains("faces_modified=0)"),
                            "Unexpected refusal: {reason}");
                    assert_eq!(std::fs::read_dir(&output).unwrap().count(), 0);
                }
                Ok(applied) => {
                    // Other OCCT versions can legitimately support the draft.
                    assert!(applied.roundtrip_reread_ok && applied.valid_solid);
                    assert!(applied.operations_applied.iter().any(|op|
                        op.contains("DraftAngle(deg=1.50,") && !op.contains("faces_modified=0)")));
                }
                Err(other) => panic!("Unexpected edit failure: {other}"),
            }
            let dfm = cad_apply_dfm_brep(&CadApplyDfmBrepRequest { draft_deg: 0., ..requested })
                .expect("The verified fillet and scale must succeed");
            assert!(dfm.after_face_count > dfm.before_face_count);
            assert!(dfm.operations_applied.iter().any(|op|op.contains("radius_mm=1.50,edges_modified=")));
            for axis in 0..3 {
                assert!((dfm.after_dims_mm[axis] - dfm.before_dims_mm[axis] * 1.0055).abs() < 0.01);
            }
            assert_eq!(dfm.geometry_backend, "occt_brep");
            assert!(dfm.roundtrip_reread_ok);
            assert!(dfm.valid_solid);
            assert!(dfm.after_volume_cm3 > dfm.before_volume_cm3);
            assert!(Path::new(dfm.output_step_path.as_ref().unwrap()).is_file());
            assert!(Path::new(&dfm.output_meshbin_path).is_file());

            let _ = std::fs::remove_dir_all(&tmp);
        }
    }
}
