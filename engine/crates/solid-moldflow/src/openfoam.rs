//! Layer 2 Back-End 3D Verification: Zero-Docker Native Apple Silicon `OpenFOAM.app`
//! (`compressibleInterFoam` + native `wmake` `libsolidCrossWLFTait.dylib`) Case Generator,
//! Environment Detector, and 3D Reconciliation Runner (ADR-13).

use crate::fast_flow::{
    default_m02_gate_candidates, solve_fast_flow_with_vertex_fields, GateCandidateConfig,
};
use crate::field_io::{export_m02_meshbin, validate_meshbin, validate_mfield, write_mfield_binary};
use crate::load_m02_shell_mesh;
use crate::materials::{cross_wlf_viscosity_pa_s, find_material, tait_density_kg_m3};
use solid_domain::{
    Native3dCandidateReport, Native3dReconciliationReport, NativeOpenFoamEnv, OpenFoamCaseSummary,
    PolymerMaterial,
};
use std::path::{Path, PathBuf};
use std::process::Command;

#[path = "foam_runtime.rs"]
mod runtime;

pub fn detect_native_openfoam_app() -> NativeOpenFoamEnv {
    runtime::detect()
}

/// Default directory for verified native 3D OpenFOAM `.meshbin`, `.mfield`, and `reconciliation_3d.json`.
pub fn default_moldflow_3d_out_dir() -> PathBuf {
    solid_domain::resolve_solidworks_home().join("out/moldflow_3d")
}

/// Generate the legacy M02 input templates for manual review. Only the
/// measured batch runner creates the volume mesh and executes a solver.
pub fn generate_openfoam_case(
    cases_root: &Path,
    mat: &PolymerMaterial,
    cfg: &GateCandidateConfig,
) -> Result<OpenFoamCaseSummary, String> {
    if !matches!(cfg.id.as_str(),"G0"|"G1"|"G2"|"G3") {
        return Err("Expected an M02 reference candidate".into());
    }
    let case_dir = cases_root.join(&cfg.id);
    if case_dir.join("Allrun").symlink_metadata().is_ok(){
        return Err("An older executable case exists. Select a new case directory.".into())
    }
    let mut templates = Vec::new();
    let mut write_file = |rel: &str, body: String| -> Result<(), String> {
        templates.push((rel.to_owned(), body));
        Ok(())
    };

    // 1. system/controlDict (loads native wmake libsolidCrossWLFTait.dylib)
    write_file(
        "system/controlDict",
        format!(
            r#"FoamFile
{{
    version     2.0;
    format      ascii;
    class       dictionary;
    location    "system";
    object      controlDict;
}}
application     compressibleInterFoam;
libs            ("libsolidCrossWLFTait.dylib");
startFrom       startTime;
startTime       0;
stopAt          endTime;
endTime         {:.3};
deltaT          0.004;
writeControl    adjustableRunTime;
writeInterval   0.20;
purgeWrite      0;
writeFormat     ascii;
writePrecision  6;
writeCompression off;
timeFormat      general;
timePrecision   6;
runTimeModifiable true;
adjustTimeStep  yes;
maxCo           0.65;
maxAlphaCo      0.45;
maxDeltaT       0.04;
functions
{{
    crossWLFTait
    {{
        type            solidCrossWLFTait;
        libs            ("libsolidCrossWLFTait.dylib");
        executeControl  writeTime;
        writeControl    writeTime;
        alpha           alpha.polymer;
        U               U;
        T               T;
        p               p_rgh;
        n               {:.4};
        TauStar         {:.2};
        D1              {:.4e};
        D2              {:.2};
        D3              {:.4e};
        A1              {:.3};
        A2Tilde         {:.2};
        b5              {:.2};
        b6              {:.4e};
    }}
}}
"#,
            cfg.fill_time_s,
            mat.cross_n,
            mat.cross_tau_star_pa,
            mat.wlf_d1_pa_s,
            mat.wlf_d2_k,
            mat.wlf_d3_k_per_pa,
            mat.wlf_a1,
            mat.wlf_a2_tilde_k,
            mat.tait_b5_k,
            mat.tait_b6_k_per_pa,
        ),
    )?;

    // 2. system/fvSchemes
    write_file(
        "system/fvSchemes",
        r#"FoamFile
{
    version     2.0;
    format      ascii;
    class       dictionary;
    location    "system";
    object      fvSchemes;
}
ddtSchemes          { default Euler; }
gradSchemes         { default Gauss linear; }
divSchemes
{
    div(phi,alpha)      Gauss vanLeer;
    div(phirb,alpha)    Gauss linear;
    div(rhoPhi,U)       Gauss upwind;
    div(rhoPhi,T)       Gauss upwind;
    div(rhoPhi,K)       Gauss upwind;
    div(phi,p)          Gauss upwind;
    div(phi,k)          Gauss upwind;
    div(((rho*nuEff)*dev2(T(grad(U))))) Gauss linear;
}
laplacianSchemes    { default Gauss linear uncorrected; }
interpolationSchemes{ default linear; }
snGradSchemes       { default uncorrected; }
"#
        .to_string(),
    )?;

    // 3. system/fvSolution
    write_file(
        "system/fvSolution",
        r#"FoamFile
{
    version     2.0;
    format      ascii;
    class       dictionary;
    location    "system";
    object      fvSolution;
}
solvers
{
    "alpha.polymer.*"
    {
        nAlphaCorr      1;
        nAlphaSubCycles 2;
        cAlpha          1;
        MULESCorr       no;
        nLimiterIter    3;
        solver          smoothSolver;
        smoother        symGaussSeidel;
        tolerance       1e-8;
        relTol          0;
    }
    "pcorr.*"
    {
        solver          PCG;
        preconditioner  DIC;
        tolerance       1e-5;
        relTol          0;
    }
    ".*(rho|rhoFinal)" { solver diagonal; }
    p_rgh
    {
        solver          GAMG;
        tolerance       1e-6;
        relTol          0.02;
        smoother        DIC;
    }
    p_rghFinal
    {
        $p_rgh;
        relTol          0;
    }
    U
    {
        solver          smoothSolver;
        smoother        GaussSeidel;
        tolerance       1e-6;
        relTol          0;
    }
    "(T|e|h|K).*"
    {
        solver          smoothSolver;
        smoother        symGaussSeidel;
        tolerance       1e-7;
        relTol          0;
    }
}
PIMPLE
{
    momentumPredictor   no;
    transonic           no;
    nOuterCorrectors    1;
    nCorrectors         2;
    nNonOrthogonalCorrectors 0;
}
"#
        .to_string(),
    )?;

    // 4. system/snappyHexMeshDict (referencing M02 STL + gate refinement spheres)
    let mut gate_spheres = String::new();
    for g in &cfg.gates {
        gate_spheres.push_str(&format!(
            "    {}_zone {{ type searchableSphere; centre ({:.4} {:.4} {:.4}); radius {:.4}; }}\n",
            g.id,
            g.pos_mm[0] / 1000.0,
            g.pos_mm[1] / 1000.0,
            g.pos_mm[2] / 1000.0,
            (g.diameter_mm * 3.0) / 1000.0
        ));
    }
    write_file(
        "system/snappyHexMeshDict",
        format!(
            r#"FoamFile
{{
    version     2.0;
    format      ascii;
    class       dictionary;
    location    "system";
    object      snappyHexMeshDict;
}}
castellatedMesh true;
snap            true;
addLayers       true;
geometry
{{
    m02_shell.stl {{ type triSurfaceMesh; name m02_cavity; }}
{}}}
castellatedMeshControls
{{
    maxLocalCells 250000;
    maxGlobalCells 1000000;
    minRefinementCells 10;
    nCellsBetweenLevels 3;
    features ();
    refinementSurfaces
    {{
        m02_cavity {{ level (2 3); }}
    }}
    resolveFeatureAngle 30;
    refinementRegions {{}}
    locationInMesh (0.0 0.0 0.015);
    allowFreeStandingZoneFaces true;
}}
snapControls {{ nSmoothPatch 3; tolerance 2.0; nSolveIter 30; nRelaxIter 5; }}
addLayersControls
{{
    relativeSizes true;
    layers {{ "m02_cavity.*" {{ nSurfaceLayers 2; }} }}
    expansionRatio 1.2;
    finalLayerThickness 0.4;
    minThickness 0.1;
}}
meshQualityControls {{ maxNonOrtho 65; maxBoundarySkewness 20; maxInternalSkewness 4; minVol 1e-13; }}
mergeTolerance 1e-6;
"#,
            gate_spheres
        ),
    )?;

    // 5. Reference coefficients for the derived fields only.
    write_file(
        "constant/thermophysicalProperties",
        format!(
            r#"FoamFile
{{
    version     2.0;
    format      ascii;
    class       dictionary;
    location    "constant";
    object      thermophysicalProperties;
}}
// Polymer: {} {} ({}, {}) — Native OpenFOAM-v2612 compressibleInterFoam
// Diagnostic coefficients only. No transport or equation-of-state coupling.
phases          (polymer air);
pMin            10000;
sigma           0.035;
polymerCrossWLF
{{
    Cp          {:.2};
    n           {:.4};
    TauStar     {:.2};
    D1          {:.4e};
    D2          {:.2};
    D3          {:.4e};
    A1          {:.3};
    A2Tilde     {:.2};
    kappa       {:.3};
    b5          {:.2};
    b6          {:.4e};
    b1m         {:.6e};
    b2m         {:.6e};
    b3m         {:.4e};
    b4m         {:.6e};
    b1s         {:.6e};
    b2s         {:.6e};
    b3s         {:.4e};
    b4s         {:.6e};
}}
"#,
            mat.producer,
            mat.grade_name,
            mat.polymer_type,
            mat.mfi_spec,
            mat.cp_j_per_kg_k,
            mat.cross_n,
            mat.cross_tau_star_pa,
            mat.wlf_d1_pa_s,
            mat.wlf_d2_k,
            mat.wlf_d3_k_per_pa,
            mat.wlf_a1,
            mat.wlf_a2_tilde_k,
            mat.k_thermal_w_per_m_k,
            mat.tait_b5_k,
            mat.tait_b6_k_per_pa,
            mat.tait_b1m_m3_per_kg,
            mat.tait_b2m_m3_per_kg_k,
            mat.tait_b3m_pa,
            mat.tait_b4m_per_k,
            mat.tait_b1s_m3_per_kg,
            mat.tait_b2s_m3_per_kg_k,
            mat.tait_b3s_pa,
            mat.tait_b4s_per_k,
        ),
    )?;

    // 6. constant/g & constant/turbulenceProperties
    write_file(
        "constant/g",
        r#"FoamFile
{
    version     2.0;
    format      ascii;
    class       uniformDimensionedVectorField;
    location    "constant";
    object      g;
}
dimensions      [0 1 -2 0 0 0 0];
value           (0 0 -9.80665);
"#
        .to_string(),
    )?;

    write_file(
        "constant/turbulenceProperties",
        r#"FoamFile
{
    version     2.0;
    format      ascii;
    class       dictionary;
    location    "constant";
    object      turbulenceProperties;
}
simulationType  laminar;
"#
        .to_string(),
    )?;

    // 7. 0/U, 0/p_rgh, 0/T, 0/alpha.polymer with exact 3D gate patches
    let q_per_gate_m3_s = 1.041e-3 / (cfg.fill_time_s.max(0.5) * cfg.gates.len().max(1) as f64);
    let mut u_patches = String::new();
    let mut p_patches = String::new();
    let mut t_patches = String::new();
    let mut a_patches = String::new();
    for g in &cfg.gates {
        let area = 0.25 * std::f64::consts::PI * (g.diameter_mm / 1000.0).powi(2);
        let vel = (q_per_gate_m3_s / area.max(1e-9)).min(18.0);
        u_patches.push_str(&format!(
            "    // Gate {} at ({:.1}, {:.1}, {:.1}) mm, D={:.1} mm, delay={:.2} s\n    {} {{ type flowRateInletVelocity; volumetricFlowRate constant {:.6e}; value uniform (0 0 {:.3}); }}\n",
            g.label, g.pos_mm[0], g.pos_mm[1], g.pos_mm[2], g.diameter_mm, g.valve_delay_s, g.id, q_per_gate_m3_s, vel
        ));
        p_patches.push_str(&format!("    {} {{ type zeroGradient; }}\n", g.id));
        t_patches.push_str(&format!(
            "    {} {{ type fixedValue; value uniform {:.2}; }}\n",
            g.id,
            mat.melt_temp_c + 273.15
        ));
        a_patches.push_str(&format!(
            "    {} {{ type fixedValue; value uniform 1; }}\n",
            g.id
        ));
    }

    write_file(
        "0/U",
        format!(
            r#"FoamFile
{{
    version     2.0;
    format      ascii;
    class       volVectorField;
    object      U;
}}
dimensions      [0 1 -1 0 0 0 0];
internalField   uniform (0 0 0);
boundaryField
{{
{}    m02_cavity {{ type noSlip; }}
    vents_14   {{ type pressureInletOutletVelocity; value uniform (0 0 0); }}
}}
"#,
            u_patches
        ),
    )?;

    write_file(
        "0/p_rgh",
        format!(
            r#"FoamFile
{{
    version     2.0;
    format      ascii;
    class       volScalarField;
    object      p_rgh;
}}
dimensions      [1 -1 -2 0 0 0 0];
internalField   uniform 101325;
boundaryField
{{
{}    m02_cavity {{ type fixedFluxPressure; value uniform 101325; }}
    vents_14   {{ type totalPressure; p0 uniform 101325; }}
}}
"#,
            p_patches
        ),
    )?;

    write_file(
        "0/T",
        format!(
            r#"FoamFile
{{
    version     2.0;
    format      ascii;
    class       volScalarField;
    object      T;
}}
dimensions      [0 0 0 1 0 0 0];
internalField   uniform {:.2};
boundaryField
{{
{}    m02_cavity {{ type fixedValue; value uniform {:.2}; }}
    vents_14   {{ type zeroGradient; }}
}}
"#,
            mat.mold_temp_c + 273.15,
            t_patches,
            mat.mold_temp_c + 273.15
        ),
    )?;

    write_file(
        "0/alpha.polymer",
        format!(
            r#"FoamFile
{{
    version     2.0;
    format      ascii;
    class       volScalarField;
    object      alpha.polymer;
}}
dimensions      [0 0 0 0 0 0 0];
internalField   uniform 0;
boundaryField
{{
{}    m02_cavity {{ type zeroGradient; }}
    vents_14   {{ type inletOutlet; inletValue uniform 0; value uniform 0; }}
}}
"#,
            a_patches
        ),
    )?;

    // These review dictionaries alone have no meshed cavity. The former
    // Allrun script reported success even with no installed solver.
    write_file(
        "REVIEW.md",
        format!("# {} · input templates only\n\nThese dictionaries have passed header and brace checks. No volume mesh, solver result or manufacturing approval was produced.\n\nFor the M02 PC-345K reference, request moldflow_solve_native_3d with force_rerun enabled. It creates a separate run with the actual shell, gate and vent patches and checked time history. The plugin records derived properties. Fluid transport uses a constant model.\n",cfg.id)
    )?;

    for (rel, body) in &templates {
        if rel == "REVIEW.md" {
            continue;
        }
        if !body.contains("FoamFile") {
            return Err(format!("OpenFOAM file {} missing FoamFile header", rel));
        }
        let opens = body.matches('{').count();
        let closes = body.matches('}').count();
        if opens != closes {
            return Err(format!(
                "OpenFOAM file {} unbalanced braces ({} vs {})",
                rel, opens, closes
            ));
        }
    }

    // Reuse identical exports but never overwrite an operator's case.
    // Validate every destination before publishing any dictionaries.
    for name in ["", "system", "constant", "0"] {
        let dir = if name.is_empty() { case_dir.clone() } else { case_dir.join(name) };
        if dir.is_symlink() || (dir.exists() && !dir.is_dir()) {
            return Err(format!("Expected a case directory at {}", dir.display()));
        }
    }
    let mut create = Vec::new();
    for (rel, body) in &templates {
        let path = case_dir.join(rel);
        if path.is_symlink() || (path.exists() && (!path.is_file()
            || std::fs::read(&path).map_err(|e| e.to_string())? != body.as_bytes()))
        {
            return Err(format!("The existing case has local changes at {rel}. Choose another directory."));
        }
        if !path.exists() { create.push((path, body)); }
    }
    let mut published = Vec::new();
    for (path, body) in create {
        let mut write = || -> std::io::Result<()> {
            use std::io::Write;
            std::fs::create_dir_all(path.parent().unwrap())?;
            let mut file = std::fs::File::create_new(&path)?;
            published.push(path.clone());
            file.write_all(body.as_bytes())?;
            file.sync_all()
        };
        if let Err(e) = write() {
            for target in published { let _ = std::fs::remove_file(target); }
            return Err(format!("Could not export {}: {e}", path.display()));
        }
    }
    let files = templates.into_iter().map(|(rel, _)| rel).collect();
    let native_env = detect_native_openfoam_app();
    let verification_status = "template_headers_and_braces_only_no_volume_solve".to_owned();

    let visc = cross_wlf_viscosity_pa_s(mat, mat.melt_temp_c, 1000.0, 50.0e6);
    let dens = tait_density_kg_m3(mat, mat.melt_temp_c, 50.0e6);

    Ok(OpenFoamCaseSummary {
        candidate_id: cfg.id.clone(),
        case_dir: case_dir.display().to_string(),
        files_generated: files,
        solver: "compressibleInterFoam input template · fixed polymer properties · Cross-WLF and Tait diagnostics only".to_string(),
        docker_available: false,
        zero_docker: true,
        native_openfoam_available: native_env.available,
        verification_status,
        viscosity_235c_1000s_pa_s: (visc * 100.0).round() / 100.0,
        tait_density_235c_50mpa_kg_m3: (dens * 100.0).round() / 100.0,
    })
}

/// Load or execute the Zero-Docker Native ARM64 OpenFOAM-v2612 3D solve for `G0..G3`,
/// validating binary `SM3D` `.meshbin` and `SMFD` `.mfield` files strictly inside `out_dir`.
#[path="foam_reference.rs"]
mod reference;

pub fn reference_selection(names: Option<&[String]>)->Result<std::collections::BTreeSet<String>,String>{
    reference::selection(names)
}

/// This legacy endpoint covers only the reference study for one resin.
/// The active desk's surface model is separate and has its own mesh key.
pub fn run_native_openfoam_3d_solve(
    out_dir_opt: Option<&Path>,
    force_rerun: bool,
    part_id_opt: Option<&str>,
    resin_id_opt: Option<&str>,
    candidates_opt: Option<&[String]>,
) -> Result<Native3dReconciliationReport, String> {
    let root=out_dir_opt.map(PathBuf::from).unwrap_or_else(default_moldflow_3d_out_dir);
    let env=detect_native_openfoam_app();
    if !matches!(part_id_opt.unwrap_or("m02").trim().to_ascii_lowercase().as_str(),"m02"|"m02_bottom_shell")
        || !matches!(resin_id_opt.unwrap_or("pc_abs_pc345k").trim().to_ascii_lowercase().as_str(),"pc_abs_pc345k"|"pc_abs"|"pc345k"|"pc-345k"){
        return Err("The reference study requires the M02 shell and PC-345K. For another part use moldflow_drag_gate with its mesh and resin.".into())
    }
    let selection=reference::selection(candidates_opt)?;
    if force_rerun{return reference::execute(&root,&env,&selection)}
    if root.join("reconciliation_3d.json").symlink_metadata().is_ok(){
        return reference::load(&root,&selection,false)
    }
    // A surface estimate is a separate artifact. Never replace an existing
    // native run, even if comparison and execution happen concurrently.
    let start=std::time::Instant::now();
    let mesh=load_m02_shell_mesh(None)?;
    let mat=find_material("pc_abs_pc345k")?;
    let out_dir=crate::case_directory(&root,"preview")?;
    let mesh_stem="m02_pure_shell";
    let meshbin_path=out_dir.join(format!("{mesh_stem}.meshbin"));
    let mb_hdr = export_m02_meshbin(&mesh, &meshbin_path)?;
    let (_, mb_sha) = solid_ingest::sha256_file(&meshbin_path).map_err(|e| e.to_string())?;

    let mut cands = Vec::new();
    for cfg in default_m02_gate_candidates() {
        if !selection.contains(&cfg.id){continue}
        let (res, vfields) = solve_fast_flow_with_vertex_fields(&mesh, &mat, &cfg, 1680.0);
        let mf_path = out_dir.join(format!(
            "{}_{}_field.mfield",
            mesh_stem,
            cfg.id.to_lowercase()
        ));
        let mf_hdr = write_mfield_binary(
            &mf_path,
            cfg.gates.len() as u32,
            res.fill_time_s as f32,
            res.peak_clamping_force_ton as f32,
            res.peak_melt_temp_c as f32,
            res.estimated_cycle_time_s as f32,
            &vfields,
        )?;
        let (_, mf_sha) = solid_ingest::sha256_file(&mf_path).map_err(|e| e.to_string())?;
        let visc = cross_wlf_viscosity_pa_s(&mat, mat.melt_temp_c, 1000.0, 45.0e6);
        let rho = tait_density_kg_m3(&mat, mat.melt_temp_c, 45.0e6);
        cands.push(Native3dCandidateReport {
            timeline:Vec::new(),plugin_log_sample:Vec::new(),
            candidate_id: cfg.id.clone(),
            name: cfg.name.clone(),
            runner_kind: cfg.runner_kind.clone(),
            num_gates: cfg.gates.len(),
            gates_mm: cfg.gates.iter().map(|g| g.pos_mm).collect(),
            mesh_cells: 0,
            solve_wall_s: (res.solve_time_ms as f64) / 1000.0,
            timesteps: 0,
            written_frames: 0,
            final_3d_fill_pct: None,
            raw_openfoam_peak_p_mpa: None,
            mu_crosswlf_mean_pa_s: (visc * 100.0).round() / 100.0,
            rho_tait_mean_kg_m3: (rho * 100.0).round() / 100.0,
            fill_time_s: res.fill_time_s,
            peak_cavity_pressure_mpa: res.peak_cavity_pressure_mpa,
            peak_clamping_ton: Some(res.peak_clamping_force_ton),
            peak_temp_c: res.peak_melt_temp_c,
            cycle_time_s: Some(res.estimated_cycle_time_s),
            front_weld_eliminated: None,
            alu_7075_shots: None,
            m02_piece_cost_cny: None,
            robot_tco_cny: None,
            mold_upfront_delta_cny: None,
            mfield_path: mf_path.display().to_string(),
            mfield_size_bytes: mf_hdr.size_bytes,
            mfield_sha256: mf_sha,
        });
    }

    let source_kind=if crate::default_moldflow_asset_paths().1.is_some(){"reference_surface_estimate"}else{"synthetic_example"};
    let rep = Native3dReconciliationReport {
        schema_version:"1.4".into(),
        source_kind:source_kind.into(),executed_now:false,
        limitations:vec!["Surface estimate only. No OpenFOAM volume, fill percentage or factory comparison is available.".into()],
        part_id:"M02_bottom_shell".into(),
        resin:reference::GRADE.into(),
        openfoam_version:String::new(),
        openfoam_app_path:String::new(),
        zero_docker:true,
        wmake_plugin_path:String::new(),
        wmake_plugin_sha256:String::new(),
        solver_used:"portable_surface_estimate".into(),
        mesh_method:"reference thin-shell triangulation".into(),
        meshbin_path: meshbin_path.display().to_string(),
        meshbin_sha256: mb_sha,
        meshbin_triangles: mb_hdr.num_triangles as usize,
        total_batch_wall_s: start.elapsed().as_secs_f64(),
        layer1_vs_3d_match_pct: None,
        recommended_id: String::new(),
        candidates: cands,
    };

    let bytes = serde_json::to_vec_pretty(&rep).map_err(|e| e.to_string())?;
    std::fs::write(out_dir.join("reconciliation_3d.json"), bytes).map_err(|e| e.to_string())?;
    Ok(rep)
}

#[path="recording.rs"]
pub mod recording;
