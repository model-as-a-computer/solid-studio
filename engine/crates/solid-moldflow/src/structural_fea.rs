//! Tools 52 & 53 (`v2.3` / `v0.9.0`): Real Pure-Rust 3D Isoparametric `HEX8` Linear Elastic
//! Structural Load FEA Solver (`fea_analyze_load`) & Multi-Material Strength-vs-Cost Sweep
//! (`fea_compare_materials`).
//!
//! Reuses our proven conforming 3D `HEX8` voxelizer, 2×2×2 Gauss quadrature `24×24` element
//! stiffness matrix `Ke`, and Symmetric Gauss-Seidel (SSOR) Preconditioned Conjugate Gradient
//! (`PCG`) solver (`< 1.5s`, zero external dependencies, zero hardcoded product names).

use crate::bvh_undercut::{load_tri_mesh_mm, sample_wall_thickness_bvh, MeshBvh, TriMeshMm};
use crate::mechanics::{self,Spec,Case,Face};
#[path="physical_sizing.rs"]
mod physical_sizing;
#[path="layered_brick.rs"]
mod layered_brick;
use solid_domain::layer_strength::{LayerModel,STRENGTH};
use crate::materials_db::lookup_material_50;
use crate::warpage_fea::{
    build_conforming_hex8_mesh, build_csr_with_bc, brick, isotropic_d_matrix,
    solve_ssor_pcg, BMat6x24,
};
use solid_domain::{
    FeaCompareMaterialsReport, FeaLoadReport, FeaMaterialComparisonRow, FeaProcessSizingOption,
    FeaRibSpec, FeaSizeWallAnisotropicReport, FeaStressSample, MaterialEntry50, ProcessKind,
};
use std::collections::HashMap;
use std::path::{Path, PathBuf};

fn round2(v: f64) -> f64 {
    (v * 100.0).round() / 100.0
}

fn round3(v: f64) -> f64 {
    (v * 1000.0).round() / 1000.0
}

#[derive(Debug, Clone)]
pub struct FeaLoadRequest<'a> {
    pub mesh_path: &'a Path,
    pub part_id: &'a str,
    pub material_id: Option<&'a str>,
    pub load_n: f64,
    pub load_axis: &'a str,
    pub fixed_end: &'a str,
    pub export_calculix_inp: bool,
    pub out_dir: Option<&'a Path>,
}

/// Prebuilt geometry & conforming HEX8 grid shared across single-load and multi-material sweeps.
struct PreparedHexGrid {
    geometry_sha256:String,
    capture_surface:bool,
    trace:Option<Vec<solid_geometry::Triangle>>,
    triangles:Vec<solid_geometry::Triangle>,
    nodes: Vec<[f64; 3]>,
    elements: Vec<[usize; 8]>,
    dx: f64,
    dy: f64,
    dz: f64,
    vol_mesh_mm3: f64,
    area_cm2: f64,
    fill:Vec<f64>,
    span_mm: [f64; 3],
    bmin: [f64; 3],
    bmax: [f64; 3],
}

fn prepare_hex_grid(mesh: &TriMeshMm) -> Result<PreparedHexGrid,String> {
    let (nodes, elements, dx, dy, dz,fill) = build_conforming_hex8_mesh(mesh)?;
    let vol_mesh_mm3=mesh.signed_volume_mm3();
    let triangles=mesh.tris.iter().map(|t|t.map(|p|p.map(|x|x as f32))).collect::<Vec<_>>();
    Ok(PreparedHexGrid {
        geometry_sha256:solid_geometry::dfm::digest(&triangles),
        capture_surface:false,
        trace:None,
        triangles,
        nodes,
        elements,
        dx,
        dy,
        dz,
        vol_mesh_mm3,
        area_cm2: mesh.surface_area_mm2()/100.,
        fill,
        span_mm: mesh.span_mm(),
        bmin: mesh.bbox_min,
        bmax: mesh.bbox_max,
    })
}

fn corner_strains(gauss:&[BMat6x24])->Vec<BMat6x24>{
    (0usize..8).map(|c|{
        let mut op=[[0.;24];6];
        for (g,b) in gauss.iter().enumerate(){
            let w=(0..3).map(|k|0.5*(1.+if (c^g)&(1<<k)==0{3f64.sqrt()}else{-3f64.sqrt()})).product::<f64>();
            for (target,source) in op.iter_mut().flatten().zip(b.iter().flatten()){
                *target+=w*source;
            }
        }
        op
    }).collect()
}

fn parse_load_axis(axis: &str) -> (&'static str, [f64; 3]) {
    match axis.trim().to_ascii_lowercase().as_str() {
        "+x" | "x" => ("+x", [1.0, 0.0, 0.0]),
        "-x" => ("-x", [-1.0, 0.0, 0.0]),
        "+y" | "y" => ("+y", [0.0, 1.0, 0.0]),
        "-y" => ("-y", [0.0, -1.0, 0.0]),
        "+z" | "z" => ("+z", [0.0, 0.0, 1.0]),
        _ => ("-z", [0.0, 0.0, -1.0]),
    }
}

/// Tool 52 entry point: load mesh from disk and run 3D Hex8 linear elastic structural load FEA.
#[allow(clippy::disallowed_types, clippy::disallowed_methods)]
pub fn fea_analyze_load(req: &FeaLoadRequest<'_>) -> Result<FeaLoadReport, String> {
    analyze_load_case(req,None,2.)
}

/// An explicit case supplies both loaded and fixed patches, the direction,
/// orientation and the displacement limit. The legacy request specifies
/// endpoints and a force and imposes no displacement limit.
pub fn analyze_load_case(req: &FeaLoadRequest<'_>,case:Option<&Case>,target:f64)->Result<FeaLoadReport,String>{
    if let Some(b)=case {b.validate()?;}

    let t0 = std::time::Instant::now();
    let mesh = load_tri_mesh_mm(req.mesh_path)?;
    let grid = prepare_hex_grid(&mesh)?;
    // P1-11: Match MCP schema default (`pa66_gf30`) when omitted, and strictly reject unknown material IDs.
    let mat = match req.material_id.map(str::trim).filter(|s| !s.is_empty()) {
        None => lookup_material_50("pa66_gf30")
            .ok_or_else(|| "Default material 'pa66_gf30' missing from catalog".to_string())?,
        Some(id) => lookup_material_50(id).ok_or_else(|| {
            format!(
                "E_UNKNOWN_MATERIAL: Unknown material_id '{}' (call mold_material_library to list valid IDs)",
                id
            )
        })?,
    };
    solve_structural_fea_on_grid(
        &grid,
        &req.mesh_path.display().to_string(),
        req.part_id,
        &mat,
        req.load_n,
        case.map_or(req.load_axis,|b|&b.force_axis),
        req.fixed_end,
        req.export_calculix_inp,
        req.out_dir,
        t0.elapsed().as_millis() as u64,case,target,
    )
}

/// Apply the same effective grade, orientation, limits and boundary patches in
/// the active assembly audit and each prospective manufacturing plan.
pub fn solve_member(mesh:&Path,id:&str,process:ProcessKind,conditions:&Spec,load_n:f64,target:f64)->Result<FeaLoadReport,String>{
    compare_processes(mesh,id,conditions,load_n,target,&[process])?.remove(&process)
        .ok_or_else(||format!("No mechanical data available for {} / {}",id,process.as_str()))
}

/// Core pure-Rust 3D Hex8 linear elastic solver on an in-memory `PreparedHexGrid`.
#[allow(clippy::too_many_arguments, clippy::disallowed_types, clippy::disallowed_methods)]
fn solve_structural_fea_on_grid(
    grid: &PreparedHexGrid,
    mesh_path_label: &str,
    part_id: &str,
    mat: &MaterialEntry50,
    load_n_in: f64,
    load_axis_in: &str,
    fixed_end_in: &str,
    export_calculix_inp: bool,
    out_dir: Option<&Path>,
    prep_elapsed_ms: u64,
    boundary:Option<&Case>,target:f64,
) -> Result<FeaLoadReport, String> {
    let t_solve = std::time::Instant::now();
    if !(0.05..=50_000.).contains(&load_n_in) || !(1.0..=10.).contains(&target) ||
        !matches!(load_axis_in,"+x"|"-x"|"+y"|"-y"|"+z"|"-z"|"x"|"y"|"z"){
        return Err("Invalid force, axis or safety target".into());
    }
    let load_n=load_n_in;
    let (load_axis_lbl, load_vec)=parse_load_axis(load_axis_in);
    let default=Case{fixed:Face::endpoint(fixed_end_in),force_axis:load_axis_lbl.into(),..Case::default()};
    let condition=boundary.unwrap_or(&default);
    let applied=mechanics::loads(&grid.triangles,&grid.elements,&grid.nodes,[grid.dx,grid.dy,grid.dz],[grid.bmin,grid.bmax],
        condition,load_vec,load_n)?;
    let n_nodes = grid.nodes.len();
    let n_elems = grid.elements.len();
    let ndof = n_nodes * 3;

    // Weight each element stiffness by its own occupied fraction.
    let nu = if mat.category == "metal_ref" {
        0.33
    } else if mat.category == "elastomer" {
        0.44
    } else {
        0.36
    };
    let mut layer_model=if mat.recommended_process=="fdm"{
        Some(LayerModel::new(grid.span_mm,condition.fdm_orientation_deg)?)
    }else{None};
    let d_mat=layered_brick::stiffness(mat.modulus_mpa.max(5.),nu,layer_model.as_ref());
    let (ke_brick, b_gauss, _) = brick(grid.dx,grid.dy,grid.dz,&d_mat,true);

    // 1. Assemble global stiffness K
    let mut rows: Vec<HashMap<usize, f64>> = vec![HashMap::new(); ndof];
    for (elem,weight) in grid.elements.iter().zip(&grid.fill) {
        let mut dof_map = [0usize; 24];
        for (a, &ni) in elem.iter().enumerate() {
            dof_map[a * 3] = ni * 3;
            dof_map[a * 3 + 1] = ni * 3 + 1;
            dof_map[a * 3 + 2] = ni * 3 + 2;
        }
        for i in 0..24 {
            let gi = dof_map[i];
            let row = &mut rows[gi];
            for j in 0..24 {
                let val = ke_brick[i][j]*weight;
                if val.abs() > 1e-14 {
                    *row.entry(dof_map[j]).or_insert(0.0) += val;
                }
            }
        }
    }

    let mut is_fixed=vec![false;ndof];
    for &n in &applied.fixed{is_fixed[3*n..3*n+3].fill(true);}
    let mut f_glob=vec![0.;ndof];
    for (&n,v) in applied.loaded.iter().zip(&applied.vectors){
        f_glob[3*n..3*n+3].copy_from_slice(v);
    }

    // 3. Apply Dirichlet BCs & solve K u = F with SSOR-PCG
    let (row_ptr, col_idx, values, diag) = build_csr_with_bc(&rows, &is_fixed, &mut f_glob);
    let (u_disp, pcg_iterations, pcg_residual) =
        solve_ssor_pcg(&row_ptr, &col_idx, &values, &diag, &f_glob, 2500, 1e-7);

    if !pcg_residual.is_finite() || pcg_residual>1e-5 || u_disp.iter().any(|d|!d.is_finite()){
        return Err(format!("结构求解未收敛 · residual {pcg_residual:.2e}"));
    }
    // 4. Max displacement & per-element Cauchy + Von Mises stress
    let mut max_disp_mm = 0.0_f64;
    for ni in 0..n_nodes {
        let ux = u_disp[ni * 3];
        let uy = u_disp[ni * 3 + 1];
        let uz = u_disp[ni * 3 + 2];
        let mag = (ux * ux + uy * uy + uz * uz).sqrt();
        if mag > max_disp_mm {
            max_disp_mm = mag;
        }
    }

    // A bending stress peaks at the surface, not at the interior Gauss
    // locations. The affine-brick strain operator is multi-affine (including
    // the local enrichment), so evaluating it at the corners is exact for
    // the element field. Extrapolate strain before taking the stress norm.
    let corner_ops=corner_strains(&b_gauss);
    let mut elem_results: Vec<([f64; 3], [f64; 3], f64, f64)> = Vec::with_capacity(n_elems);
    let mut max_vm_mpa = 0.0_f64;
    let mut max_governing=0_f64;
    let mut hotspot = [0.0_f64; 3];

    for elem in &grid.elements {
        let mut ue = [0.0_f64; 24];
        let mut ec = [0.0_f64; 3];
        let mut edisp = [0.0_f64; 3];
        for (a, &ni) in elem.iter().enumerate() {
            let ux = u_disp[ni * 3];
            let uy = u_disp[ni * 3 + 1];
            let uz = u_disp[ni * 3 + 2];
            ue[a * 3] = ux;
            ue[a * 3 + 1] = uy;
            ue[a * 3 + 2] = uz;
            for k in 0..3 {
                ec[k] += grid.nodes[ni][k] * 0.125;
            }
            edisp[0] += ux * 0.125;
            edisp[1] += uy * 0.125;
            edisp[2] += uz * 0.125;
        }

        // Retain bulk von Mises stress even where interlayer traction
        // controls. Colour the field by the worse of the two utilizations.
        let mut elem_vm=0_f64;
        let mut governing=0_f64;
        for b in &corner_ops{
            let (vm,stress)=corner_stress(b,&d_mat,&ue);
            if !vm.is_finite() || !stress.iter().all(|v|v.is_finite()){
                return Err("Invalid stress tensor".into())
            }
            elem_vm=elem_vm.max(vm);
            if let Some(layers)=&mut layer_model{
                governing=governing.max(layers.observe(stress)/STRENGTH);
            }
        }
        max_vm_mpa=max_vm_mpa.max(elem_vm);
        governing=governing.max(elem_vm);
        if governing>max_governing{
            max_governing=governing;
            hotspot=ec;
        }
        elem_results.push((ec,edisp,elem_vm,governing));
    }

    // Safety factor & fracture verdict
    if !max_vm_mpa.is_finite() || max_vm_mpa<=1e-9 || !max_disp_mm.is_finite() || max_disp_mm<=0.{
        return Err("结构求解缺少有效应力或变形".into());
    }
    let yield_eff=mat.yield_mpa;
    let min_fos=yield_eff/max_governing;
    let verdict=if min_fos<1.{"FRACTURE_RISK"}else if min_fos<target ||
        boundary.is_some_and(|b|max_disp_mm>b.max_deflection_mm){"WARNING"}else{"PASS"};

    // Select up to 64 stress samples (always including peak hotspot first, then evenly spaced elements)
    elem_results.sort_by(|a,b|b.3.total_cmp(&a.3));
    let mut stress_samples: Vec<FeaStressSample> = Vec::with_capacity(64);
    let peak_denom = max_governing.max(1e-6);
    // Keep top 16 hotspots + 48 evenly distributed elements across the part
    for (ec, ed, vm, utilization) in elem_results.iter().take(16) {
        stress_samples.push(FeaStressSample {
            pos_mm: [round2(ec[0]) as f32, round2(ec[1]) as f32, round2(ec[2]) as f32],
            disp_mm:ed.map(|x|x as f32),
            von_mises_mpa: round2(*vm) as f32,
            stress_norm: round3((*utilization / peak_denom).clamp(0.0, 1.0)) as f32,
        });
    }
    if elem_results.len() > 16 {
        let rest = &elem_results[16..];
        let step = (rest.len() / 48).max(1);
        for (ec, ed, vm, utilization) in rest.iter().step_by(step).take(48) {
            stress_samples.push(FeaStressSample {
                pos_mm: [round2(ec[0]) as f32, round2(ec[1]) as f32, round2(ec[2]) as f32],
                disp_mm:ed.map(|x|x as f32),
                von_mises_mpa: round2(*vm) as f32,
                stress_norm: round3((*utilization / peak_denom).clamp(0.0, 1.0)) as f32,
            });
        }
    }

    let mass_g = round2((grid.vol_mesh_mm3 / 1000.0) * mat.density_g_cm3);

    // Optional CalculiX C3D8I static load .inp export
    let mut displacement_check=None;
    let calculix_inp_path = if export_calculix_inp {
        let base_dir = out_dir
            .map(PathBuf::from)
            .unwrap_or_else(|| solid_domain::resolve_solidworks_home().join("out/fea_3d"));
        std::fs::create_dir_all(&base_dir)
            .map_err(|e| format!("Failed creating {}: {}", base_dir.display(), e))?;
        let safe_id: String = part_id
            .chars()
            .map(|c| if c.is_ascii_alphanumeric() || c == '_' || c == '-' { c } else { '_' })
            .collect();
        let dir=crate::case_directory(&base_dir,"load")?;
        let inp_path = dir.join(format!(
            "{}_{}_load.inp",
            if safe_id.is_empty() { "part" } else { &safe_id },
            mat.material_id
        ));
        write_structural_calculix_inp(
            &inp_path,
            part_id,
            mat,
            grid,
            &is_fixed,
            &applied.loaded,
            &applied.vectors,
            nu,layer_model.as_ref(),
        )?;
        if let Some(program)=crate::calculix::configured(){
            let stem=inp_path.file_stem().and_then(|s|s.to_str()).ok_or("Invalid deck name")?;
            displacement_check=Some(crate::calculix::solve(&program,&dir,stem,&u_disp)?);
        }
        Some(inp_path.display().to_string())
    } else {
        None
    };

    Ok(FeaLoadReport {
        geometry_sha256:grid.geometry_sha256.clone(),
        layer_model,displacement_check,
        part_id: part_id.to_string(),
        mesh_path: mesh_path_label.to_string(),
        material_id: mat.material_id.clone(),
        material_name_zh: mat.display_name_zh.clone(),
        recommended_process: mat.recommended_process.clone(),
        solver_backend: "pure_rust_hex8_incompatible_modes_ssor_pcg".to_string(),
        solve_time_ms: prep_elapsed_ms + t_solve.elapsed().as_millis() as u64,
        hex_element_count: n_elems,
        node_count: n_nodes,
        dof_count: ndof,
        pcg_iterations,
        pcg_residual,
        load_n,
        load_axis: load_axis_lbl.to_string(),
        fixed_end:applied.fixed_label,
        load_face:applied.loaded_label,
        fixed_node_count:applied.fixed.len(),
        loaded_node_count:applied.loaded.len(),
        moment_nmm:applied.moment_nmm,
        distribution:Some(applied.distribution),
        target_fos:target,
        deflection_limit_mm:boundary.map(|c|c.max_deflection_mm),
        modulus_mpa: mat.modulus_mpa,
        yield_mpa: yield_eff,
        mass_g,
        max_disp_mm,
        max_von_mises_mpa:max_vm_mpa,
        min_fos,
        verdict: verdict.to_string(),
        hotspot_mm: [
            round2(hotspot[0]) as f32,
            round2(hotspot[1]) as f32,
            round2(hotspot[2]) as f32,
        ],
        stress_samples,
        vertex_displacements_mm:if grid.capture_surface {
            physical_sizing::sample_surface(grid,&u_disp).unwrap_or_default()
        }else{vec![]},
        calculix_inp_path,
    })
}

fn corner_stress(b: &BMat6x24, d_mat: &[[f64; 6]; 6], ue: &[f64; 24]) -> (f64,[f64;6]) {
    let mut eps = [0.0_f64; 6];
    for c in 0..6 {
        let mut s = 0.0;
        for j in 0..24 {
            s += b[c][j] * ue[j];
        }
        eps[c] = s;
    }
    let mut sig = [0.0_f64; 6];
    for r in 0..6 {
        let mut s = 0.0;
        for k in 0..6 {
            s += d_mat[r][k] * eps[k];
        }
        sig[r] = s;
    }
    let d01 = sig[0] - sig[1];
    let d12 = sig[1] - sig[2];
    let d20 = sig[2] - sig[0];
    let shear2 = sig[3] * sig[3] + sig[4] * sig[4] + sig[5] * sig[5];
    let vm=(0.5 * (d01 * d01 + d12 * d12 + d20 * d20) + 3.0 * shear2).max(0.).sqrt();
    (vm,sig)
}

/// Tool 53 (`fea_compare_materials`): Sweep candidate material+process combos on the EXACT same
/// part & load (reusing one prepared HEX8 grid),
/// returning ranked strength/cost rows and the lowest-cost recommendation meeting `min_fos_req`.
#[allow(clippy::too_many_arguments, clippy::disallowed_types, clippy::disallowed_methods)]
pub fn fea_compare_materials(
    mesh_path: &Path,
    part_id: &str,
    materials_opt: Option<&[String]>,
    load_n: f64,
    load_axis: &str,
    fixed_end: &str,
    batch_qty: u32,
    min_fos_req: f64,
) -> Result<FeaCompareMaterialsReport, String> {
    compare_material_cases(mesh_path,part_id,materials_opt,load_n,load_axis,fixed_end,batch_qty,min_fos_req,None)
}

#[allow(clippy::too_many_arguments)]
pub fn compare_material_cases(
    mesh_path: &Path,
    part_id: &str,
    materials_opt: Option<&[String]>,
    load_n: f64,
    load_axis: &str,
    fixed_end: &str,
    batch_qty: u32,
    min_fos_req: f64,
    case:Option<&Case>,
) -> Result<FeaCompareMaterialsReport, String> {
    let t0 = std::time::Instant::now();
    let mesh = load_tri_mesh_mm(mesh_path)?;
    let grid = prepare_hex_grid(&mesh)?;
    if !(1..=1_000_000).contains(&batch_qty) || !(1.0..=10.0).contains(&min_fos_req) {
        return Err("Invalid comparison quantity or safety factor".into());
    }
    if let Some(b)=case {b.validate()?;}
    let batch=batch_qty;
    let fos_req=min_fos_req;
    let load_axis=case.map_or(load_axis,|b|&b.force_axis);

    let default_list: Vec<String> = vec![
        "pla_plus".into(),
        "abs_gp".into(),
        "pa66_gf30".into(),
        "al_6061_t6".into(),
        "al_7075_t6".into(),
    ];
    let candidates=materials_opt.unwrap_or(&default_list);
    if candidates.is_empty() || candidates.len()>50 {
        return Err("Specify 1 to 50 candidate materials".into());
    }
    // Resolve the complete list before solving. An alias must not result in
    // comparing the same material twice or in a silent grade substitution.
    let mut materials=Vec::with_capacity(candidates.len());
    let mut ids=std::collections::BTreeSet::new();
    for id in candidates {
        let grade=lookup_material_50(id.trim()).ok_or_else(||format!("E_UNKNOWN_MATERIAL: {id}"))?;
        if !ids.insert(grade.material_id.clone()){
            return Err(format!("Duplicate material_id {id}"));
        }
        materials.push(grade);
    }
    let mut rows: Vec<FeaMaterialComparisonRow> = Vec::with_capacity(candidates.len());
    let mut labels=None;
    for mat in materials {
        let rep = solve_structural_fea_on_grid(
            &grid,
            &mesh_path.display().to_string(),
            part_id,
            &mat,
            load_n,
            load_axis,
            fixed_end,
            false,
            None,
            0,case,fos_req,
        )?;
        let part=solid_domain::pricing::Part{
            size_mm:grid.span_mm.map(|x|x as f32),
            volume_cm3:grid.vol_mesh_mm3/1000.,
            area_cm2:grid.area_cm2,
        };
        let process=ProcessKind::from_str_loose(&mat.recommended_process).ok_or("Unknown process")?;
        let est_unit_cost_cny = part.estimate(process,&mat,batch)?;
        labels.get_or_insert((rep.load_axis,rep.fixed_end,rep.load_face));
        let meets = rep.min_fos >= fos_req;
        rows.push(FeaMaterialComparisonRow {
            rank: 0,
            material_id: mat.material_id,
            material_name_zh: mat.display_name_zh,
            process: mat.recommended_process,
            max_von_mises_mpa: rep.max_von_mises_mpa,
            max_disp_mm: rep.max_disp_mm,
            min_fos: rep.min_fos,
            mass_g: rep.mass_g,
            est_unit_cost_cny,
            meets_limits: rep.verdict=="PASS",
            layer_model:rep.layer_model,
            verdict: rep.verdict,
            meets_fos_req: meets,
        });
    }

    // Rank: passing options first sorted by lowest unit cost, then failing options by highest FoS
    rows.sort_by(|a, b| {
        b.meets_limits
            .cmp(&a.meets_limits)
            .then_with(|| {
                if a.meets_limits {
                    a.est_unit_cost_cny
                        .partial_cmp(&b.est_unit_cost_cny)
                        .unwrap_or(std::cmp::Ordering::Equal)
                } else {
                    b.min_fos
                        .partial_cmp(&a.min_fos)
                        .unwrap_or(std::cmp::Ordering::Equal)
                }
            })
    });
    for (i, r) in rows.iter_mut().enumerate() {
        r.rank = i + 1;
    }

    let best = rows
        .first()
        .cloned()
        .ok_or_else(|| "No candidate materials evaluated".to_string())?;
    let reason = if best.meets_limits {
        format!(
            "满足安全系数 ≥ {:.1}x 且单件成本最优 ({}, {}, FoS {:.2}x, 预估 ¥{:.2}/件 @ N={})",
            fos_req, best.material_name_zh, best.process, best.min_fos, best.est_unit_cost_cny, batch
        )
    } else {
        "当前载荷下无候选满足全部限制，未推荐材料".to_string()
    };
    let (load_axis,fixed_end,load_face)=labels.ok_or("No solved cases")?;

    Ok(FeaCompareMaterialsReport {
        part_id: part_id.to_string(),
        mesh_path: mesh_path.display().to_string(),
        load_n,load_axis,fixed_end,load_face,
        deflection_limit_mm:case.map(|b|b.max_deflection_mm),
        batch_qty: batch,
        min_fos_req: fos_req,
        solve_time_ms: t0.elapsed().as_millis() as u64,
        recommended_material_id: if best.meets_limits{best.material_id}else{String::new()},
        recommended_process: if best.meets_limits{best.process}else{String::new()},
        recommendation_reason_zh: reason,
        rows,
    })
}

#[allow(clippy::too_many_arguments)]
fn write_structural_calculix_inp(
    path: &Path,
    part_id: &str,
    mat: &MaterialEntry50,
    grid: &PreparedHexGrid,
    is_fixed: &[bool],
    loaded_nodes: &[usize],
    forces: &[[f64;3]],
    nu: f64,layer_model:Option<&LayerModel>,
) -> Result<(), String> {
    let mut out = String::with_capacity(grid.nodes.len() * 48 + grid.elements.len() * 64 + 1024);
    out.push_str(&format!(
        "*HEADING\nSolidWorks-Engine v2.3 Structural Load FEA Deck: {} ({})\n",
        part_id, mat.material_id
    ));
    out.push_str("*NODE, NSET=NALL\n");
    for (i, p) in grid.nodes.iter().enumerate() {
        out.push_str(&format!("{}, {:.11E}, {:.11E}, {:.11E}\n", i + 1, p[0], p[1], p[2]));
    }
    out.push_str("*ELEMENT, TYPE=C3D8I, ELSET=EALL\n");
    for (i, e) in grid.elements.iter().enumerate() {
        out.push_str(&format!(
            "{}, {}, {}, {}, {}, {}, {}, {}, {}\n",
            i + 1,
            e[0] + 1,
            e[1] + 1,
            e[2] + 1,
            e[3] + 1,
            e[4] + 1,
            e[5] + 1,
            e[6] + 1,
            e[7] + 1
        ));
    }
    for (i,f) in grid.fill.iter().enumerate(){
        let id=i+1;
        let elastic=layered_brick::elastic(mat.modulus_mpa*f,nu,layer_model);
        out.push_str(&format!("*ELSET, ELSET=E{id}\n{id}\n*MATERIAL, NAME=M{id}\n{elastic}*SOLID SECTION, ELSET=E{id}, MATERIAL=M{id}\n"));
    }
    out.push_str("*BOUNDARY\n");
    for (dof, &fixed) in is_fixed.iter().enumerate() {
        if fixed {
            out.push_str(&format!("{}, {}, {}, 0.0\n", dof / 3 + 1, dof % 3 + 1, dof % 3 + 1));
        }
    }
    out.push_str("*STEP\n*STATIC\n*CLOAD\n");
    for (&ni,v) in loaded_nodes.iter().zip(forces) {
        for (ax, &lv) in v.iter().enumerate() {
            if lv != 0. {
                out.push_str(&format!("{}, {}, {:.11E}\n", ni + 1, ax + 1, lv));
            }
        }
    }
    out.push_str("*NODE PRINT,NSET=NALL\nU\n*NODE FILE\nU\n*EL FILE\nS\n*END STEP\n");
    std::fs::write(path, out).map_err(|e| format!("Failed writing {}: {}", path.display(), e))
}

// =============================================================================
// Tool 60 (`ADR-21` / `v3.0.0`): Anisotropic & Creep Reverse Wall/Rib Sizing FEA
// =============================================================================

/// Request for `fea_size_wall_anisotropic` (Tool 60).
#[derive(Debug, Clone)]
pub struct FeaSizeWallAnisotropicRequest<'a> {
    pub mesh_path: &'a Path,
    pub part_id: &'a str,
    pub scenario_template: &'a str,
    pub load_n: f64,
    pub target_fos: f64,
    pub max_deflection_mm: f64,
    pub fixed_face_hint: Option<&'a str>,
    pub load_face_hint: Option<&'a str>,
    pub batch_qty: u32,
}

struct SizingProcessSpec {
    process: ProcessKind,
    process_label_zh: &'static str,
    material_id: String,
    material_label_zh: String,
    print_orientation_deg: f64,
    orientation_label_zh: &'static str,
    constitutive_strength_factor: f64,
    constitutive_modulus_factor: f64,
    base_modulus_mpa: f64,
    base_yield_mpa: f64,
    density_g_cm3: f64,
    wall_min_mm: f64,
    wall_max_mm: f64,
    allow_ribs: bool,
}

/// Tool 60 (`ADR-21`): Iterative anisotropic & creep reverse wall + anti-sink rib sizing across
/// CNC (`6061-T6`), SLS/MJF (`PA12-GF`, `0.92x`), FDM (`PA12-CF`, 0° flat vs 90° vertical `0.42x`),
/// SLA (`Tough 2000`, `0.45x` static creep), and Mold (`PA66-GF30`, `1.5–3.5 mm` + `rib <= 0.6*wall`).
#[allow(clippy::disallowed_types, clippy::disallowed_methods)]
pub fn fea_size_wall_anisotropic(
    req: &FeaSizeWallAnisotropicRequest<'_>,
) -> Result<FeaSizeWallAnisotropicReport, String> {
    // Older callers sent an axis in load_face_hint. Retain that spelling
    // only for actual axis literals, and treat named faces as geometry.
    let scenario=normalize_scenario(req.scenario_template)?;
    let mut setup=Spec::default();
    setup.materials.filament="PA12-CF".into();
    setup.materials.resin="pa66_gf30".into();
    let b=&mut setup.boundary;
    b.max_deflection_mm=req.max_deflection_mm;
    b.scenario=scenario.into();
    b.force_axis=match scenario{"torque"=>"+y","internal_pressure"=>"+z",_=>"-z"}.into();
    if let Some(f)=req.fixed_face_hint{b.fixed=Face::endpoint(f);}
    if let Some(f)=req.load_face_hint{
        if matches!(f,"+x"|"+y"|"+z"|"-x"|"-y"|"-z"){b.force_axis=f.into();}
        else{b.loaded=Face::endpoint(f);}
    }
    size_wall_with_spec(req,&setup)
}

pub fn size_wall_with_spec(req:&FeaSizeWallAnisotropicRequest<'_>,setup:&Spec)->Result<FeaSizeWallAnisotropicReport,String>{
    let t0=std::time::Instant::now();
    let b=&setup.boundary;
    b.validate()?;
    if !(0.05..=50000.).contains(&req.load_n) || !(1.0..=10.).contains(&req.target_fos)
        || req.max_deflection_mm!=b.max_deflection_mm || !(1..=1000000).contains(&req.batch_qty)
        || b.scenario!=normalize_scenario(req.scenario_template)?{
        return Err("Sizing conditions fall outside the requested specification".into());
    }
    let load_n=req.load_n;
    let target_fos=req.target_fos;
    let max_def_limit=req.max_deflection_mm;
    let batch=req.batch_qty;
    let scenario=b.scenario.as_str();
    let mesh=load_tri_mesh_mm(req.mesh_path)?;
    let bvh=MeshBvh::build(&mesh);
    let (_,wall_mean_mm,_,_)=sample_wall_thickness_bvh(&mesh,&bvh);
    if !wall_mean_mm.is_finite() || wall_mean_mm<=0.{return Err("No measurable wall for sizing".into());}
    let grid=prepare_hex_grid(&mesh)?;
    // Run ONE real 3D Hex8 SSOR-PCG baseline solve on the actual geometry using reference E=10,000 MPa
    // so stress concentration & structural compliance are 100% grounded in the real 3D mesh!
    let mut ref_mat = lookup_material_50("pa66_gf30").ok_or("Missing PA66-GF30")?;
    ref_mat.modulus_mpa = 10_000.0;
    ref_mat.yield_mpa = 100.0;
    let base_fea = solve_structural_fea_on_grid(
        &grid,
        &req.mesh_path.display().to_string(),
        req.part_id,
        &ref_mat,
        load_n,
        &b.force_axis,
        "auto_root",
        false,None,0,Some(b),target_fos,
    )?;

    let span = grid.span_mm;
    let orig_wall_mm=wall_mean_mm;
    let mut specs=Vec::new();
    for (process,title,angle,label,lo,hi) in [
        (ProcessKind::Cnc,"CNC 金属机加",0,"整体机加",0.8,6.),
        (ProcessKind::SlsMjf,"SLS/MJF 尼龙烧结",0,"粉床",1.4,5.5),
        (ProcessKind::Mold,"注塑开模",0,"防缩痕筋厚 ≤ 0.6×壁厚",1.5,3.5),
        (ProcessKind::Fdm,"FDM 0°",0,"0° 卧放",1.6,6.),
        (ProcessKind::Fdm,"FDM 90°",90,"90° 竖放",1.6,6.),
        (ProcessKind::Sla,"SLA 光敏树脂",35,"长期静载折减",1.5,5.),
    ]{
        let m=setup.materials.base(process)?;
        let (strength,stiffness)=mechanics::factors(process,angle);
        specs.push(SizingProcessSpec{process,process_label_zh:title,
            material_id:m.material_id,material_label_zh:m.display_name_zh,
            print_orientation_deg:angle as f64,orientation_label_zh:label,
            constitutive_strength_factor:strength,constitutive_modulus_factor:stiffness,
            base_modulus_mpa:m.modulus_mpa,base_yield_mpa:m.yield_mpa,
            density_g_cm3:m.density_g_cm3,wall_min_mm:lo,wall_max_mm:hi,allow_ribs:process!=ProcessKind::Cnc});
    }

    let (mut options,fdm_original_fos,fdm_original_deflection_mm)=physical_sizing::evaluate(&specs,&grid,req,setup,&base_fea)?;
    if !fdm_original_fos.iter().all(|f|f.is_finite() && *f>0.){return Err("Missing FDM orientation comparison".into())}
    let fdm_flat_vs_vertical_fos_ratio=fdm_original_fos[0]/fdm_original_fos[1];

    // Select optimal passing option (prefer best balanced cost & isotropic reliability; fallback to highest FoS)
    let best_idx = options
        .iter()
        .enumerate()
        .filter(|(_,o)|o.passed && (o.process!=ProcessKind::Fdm || o.print_orientation_deg==b.fdm_orientation_deg as f64))
        .min_by(|(_, a), (_, b)| {
            // Balance cost + light mass + isotropic preference (SLS/CNC/Mold over orientation-sensitive FDM)
            let score = |o: &FeaProcessSizingOption| -> f64 {
                let iso_bonus = match o.process {
                    ProcessKind::SlsMjf => 0.78,
                    ProcessKind::Mold => 0.85,
                    ProcessKind::Cnc => 0.92,
                    ProcessKind::Fdm if o.print_orientation_deg < 45.0 => 1.05,
                    _ => 1.35,
                };
                o.unit_cost_cny * iso_bonus + o.mass_g * 0.08
            };
            score(a)
                .partial_cmp(&score(b))
                .unwrap_or(std::cmp::Ordering::Equal)
        })
        .map(|(i, _)| i)
        .unwrap_or_else(|| {
            options
                .iter()
                .enumerate()
                .max_by(|(_, a), (_, b)| {
                    a.safety_factor
                        .partial_cmp(&b.safety_factor)
                        .unwrap_or(std::cmp::Ordering::Equal)
                })
                .map(|(i, _)| i)
                .unwrap_or(0)
        });

    if let Some(best) = options.get_mut(best_idx) {
        best.recommended = best.passed && (best.process!=ProcessKind::Fdm || best.print_orientation_deg==b.fdm_orientation_deg as f64);
    }
    let rec = &options[best_idx];
    let dial_gauge_deflection_mm = rec.max_deflection_mm;
    let dial_gauge_pass = rec.recommended && rec.safety_factor>=target_fos && dial_gauge_deflection_mm <= max_def_limit;

    let passed_cnt = options.iter().filter(|o| o.passed).count();
    let summary_zh = format!(
        "零件 `{}` 在 {} 工况（{:.1} N，目标 FoS ≥ {:.1}×，变形 ≤ {:.2} mm）下完成 6 组工艺本构反算：{}/6 达标，推荐 **{}（{}）** —— 壁厚 {:.1} mm，FoS {:.2}×，千分表下垂读数 {:.3} mm，单件 ¥{:.2}（原件 FDM 0° 与 90° 安全系数比 {:.2}）。",
        req.part_id,
        scenario,
        load_n,
        target_fos,
        max_def_limit,
        passed_cnt,
        rec.process_label_zh,
        rec.material_id,
        rec.min_wall_mm,
        rec.safety_factor,
        dial_gauge_deflection_mm,
        rec.unit_cost_cny,
        fdm_flat_vs_vertical_fos_ratio
    );

    let summary_zh=if !rec.recommended {
        format!("{} · {:.2} N · 没有满足安全系数与变形约束的工艺",req.part_id,load_n)
    } else {summary_zh};
    Ok(FeaSizeWallAnisotropicReport {
        part_id: req.part_id.to_string(),
        mesh_path: req.mesh_path.display().to_string(),
        scenario_template: scenario.to_string(),
        load_n,
        target_fos,
        max_deflection_mm:max_def_limit,
        original_est_wall_mm: options.iter().find_map(|o|o.verification.as_ref().map(|v|v.geometry.before_mm as f64)).unwrap_or(round2(orig_wall_mm)),
        original_span_mm: [round2(span[0]), round2(span[1]), round2(span[2])],
        fixed_face_used: base_fea.fixed_end,
        load_face_used:base_fea.load_face,
        force_axis:base_fea.load_axis,
        print_orientation_deg:b.fdm_orientation_deg,
        fixed_node_count:base_fea.fixed_node_count,
        loaded_node_count:base_fea.loaded_node_count,
        moment_nmm:base_fea.moment_nmm,
        pcg_residual:base_fea.pcg_residual,
        batch_qty:batch,
        has_feasible_option:rec.recommended,
        recommended_process:rec.recommended.then_some(rec.process),
        recommended_material_id:if rec.recommended{rec.material_id.clone()}else{String::new()},
        dial_gauge_deflection_mm,
        dial_gauge_limit_mm: round3(max_def_limit),
        dial_gauge_pass,
        fdm_original_fos,fdm_original_deflection_mm,
        fdm_flat_vs_vertical_fos_ratio,
        options,
        summary_zh,
        solve_time_ms: t0.elapsed().as_millis() as u64,
    })
}

fn normalize_scenario(raw: &str) -> Result<&'static str,String> {
    Ok(match raw.trim().to_ascii_lowercase().as_str() {
        "drop_enclosure" | "drop" | "enclosure" | "impact" => "drop_enclosure",
        "fastener_clamp" | "clamp" | "bolt" => "fastener_clamp",
        "torque" | "torque_drive" | "torsion" => "torque",
        "internal_pressure" | "pressure" => "internal_pressure",
        "custom" => "custom",
        "cantilever"|"cantilever_load" => "cantilever_load",
        _ => return Err(format!("Unknown load case {raw}")),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::bvh_undercut::append_box_tris;

    #[test]
    fn load_templates_conserve_their_resultant_and_bind_the_solved_field() {
        let mut tris=Vec::new();
        append_box_tris(&mut tris,[0.;3],[40.,24.,12.]);
        let grid=prepare_hex_grid(&TriMeshMm::from_tris(tris).unwrap()).unwrap();
        let mat=lookup_material_50("al6061").unwrap();
        let mut seen=std::collections::BTreeSet::new();
        for name in ["cantilever_load","drop_enclosure","fastener_clamp","internal_pressure","torque","custom"] {
            let mut case=Case{scenario:name.into(),..Case::default()};
            if name=="internal_pressure" {case.force_axis="+z".into();}
            if name=="custom" {
                let face=grid.triangles.iter().position(|t|t.iter().all(|p|p[0]==40.)).unwrap();
                case.loaded=Face::Pick{face,point_mm:grid.triangles[face][0]};
            }
            let (_,direction)=parse_load_axis(&case.force_axis);
            let applied=mechanics::loads(&grid.triangles,&grid.elements,&grid.nodes,[grid.dx,grid.dy,grid.dz],
                [grid.bmin,grid.bmax],&case,direction,24.).unwrap();
            let nodal=applied.loaded.iter().zip(&applied.vectors)
                .map(|(i,f)|(*i,f.map(|v|(v*1e8).round() as i64))).collect::<Vec<_>>();
            assert!(seen.insert(nodal),"{name} reused a different load model");
            let d=&applied.distribution;
            if name=="torque" {
                assert!(applied.moment_nmm>0.);
                assert!(d.resultant_n.iter().all(|f| f.abs()<1e-8));
                let torque=applied.loaded.iter().zip(&applied.vectors).map(|(&i,f)|
                    grid.nodes[i][0]*f[1]-grid.nodes[i][1]*f[0]).sum::<f64>();
                assert!((torque+applied.moment_nmm).abs()<1e-6);
            } else {
                for k in 0..3 {assert!((d.resultant_n[k]-24.*direction[k]).abs()<1e-8);}
            }
            if name=="internal_pressure" {
                assert!((d.traction_mpa.unwrap()-24./(40.*24.)).abs()<1e-8);
                let least=applied.vectors.iter().map(|v|v[2]).fold(f64::INFINITY,f64::min);
                assert!((d.peak_node_n/least-4.).abs()<1e-6);
            }
            let mut field=solve_structural_fea_on_grid(&grid,"pad","pad",&mat,24.,&case.force_axis,
                "auto",false,None,0,Some(&case),2.).unwrap();
            assert!(case.matches_field(&grid.triangles,&field),"{name}");
            field.distribution.as_mut().unwrap().scenario="other".into();
            assert!(!case.matches_field(&grid.triangles,&field));
        }
        assert!(normalize_scenario("unknown").is_err());
    }

    #[test]
    fn slender_cantilever_recovers_bending_without_shear_locking(){
        for height in [1.,2.,4.]{
            let mut tris=Vec::new();
            crate::bvh_undercut::append_box_tris(&mut tris,[0.;3],[80.,14.,height]);
            let grid=prepare_hex_grid(&TriMeshMm::from_tris(tris).unwrap()).unwrap();
            let mat=lookup_material_50("al_6061_t6_ref").unwrap();
            let result=solve_structural_fea_on_grid(&grid,"bar","bar",&mat,0.25,"-z","min_x",false,
                None,0,None,2.5).unwrap();
            let theory=4.*0.25*80.0f64.powi(3)/(mat.modulus_mpa*14.*height.powi(3));
            assert!((result.max_disp_mm/theory-1.).abs()<0.12,
                "h={height}, endpoint {} mm, Euler Bernoulli {theory} mm",result.max_disp_mm);
            let sigma=6.*0.25*80./(14.*height.powi(2));
            assert!((result.max_von_mises_mpa/sigma-1.).abs()<0.25,"bending stress {sigma} vs {}",result.max_von_mises_mpa);
        }
    }

    #[test]
    fn structural_fea_separates_pla_pa66gf30_and_al6061_monotonically_under_cantilever_load() {
        let tmp = std::env::temp_dir().join(format!("solid_fea_v23_test_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&tmp);
        std::fs::create_dir_all(&tmp).unwrap();

        // Slender 140 x 14 x 10 mm robot arm link cantilevered along X, loaded at tip along -Z
        let stl = tmp.join("arm_link.stl");
        let mut tris = Vec::new();
        append_box_tris(&mut tris, [0.0, 0.0, 0.0], [140.0, 14.0, 10.0]);
        let mut ascii = String::from("solid arm_link\n");
        for [a, b, c] in &tris {
            ascii.push_str("  facet normal 0 0 1\n    outer loop\n");
            for p in [a, b, c] {
                ascii.push_str(&format!("      vertex {:.4} {:.4} {:.4}\n", p[0], p[1], p[2]));
            }
            ascii.push_str("    endloop\n  endfacet\n");
        }
        ascii.push_str("endsolid arm_link\n");
        std::fs::write(&stl, ascii).unwrap();

        let pla = fea_analyze_load(&FeaLoadRequest {
            mesh_path: &stl,
            part_id: "arm_link",
            material_id: Some("pla_plus"),
            load_n: 19.62, // 2 kg tip load
            load_axis: "-z",
            fixed_end: "min_x",
            export_calculix_inp: true,
            out_dir: Some(&tmp),
        })
        .unwrap();

        let gf30 = fea_analyze_load(&FeaLoadRequest {
            mesh_path: &stl,
            part_id: "arm_link",
            material_id: Some("pa66_gf30"),
            load_n: 19.62,
            load_axis: "-z",
            fixed_end: "min_x",
            export_calculix_inp: false,
            out_dir: None,
        })
        .unwrap();

        let al6061 = fea_analyze_load(&FeaLoadRequest {
            mesh_path: &stl,
            part_id: "arm_link",
            material_id: Some("al_6061_t6"),
            load_n: 19.62,
            load_axis: "-z",
            fixed_end: "min_x",
            export_calculix_inp: false,
            out_dir: None,
        })
        .unwrap();

        assert!(pla.pcg_residual < 1e-5, "PCG res={}", pla.pcg_residual);
        assert!(pla.max_disp_mm > gf30.max_disp_mm && gf30.max_disp_mm > al6061.max_disp_mm);
        assert!(al6061.min_fos > gf30.min_fos && gf30.min_fos > pla.min_fos);
        assert!(!pla.stress_samples.is_empty());
        assert!(Path::new(pla.calculix_inp_path.as_ref().unwrap()).is_file());

        // Verify Tool 53 multi-material comparison
        let cmp = fea_compare_materials(&stl, "arm_link", None, 19.62, "-z", "auto_root", 200, 2.0)
            .unwrap();
        assert_eq!(cmp.rows.len(), 5);
        assert!(cmp.rows[0].meets_fos_req);
        assert_eq!(cmp.recommended_material_id, cmp.rows[0].material_id);

        // Verify Tool 60 (`ADR-21`): anisotropic & creep reverse wall/rib sizing
        let sized = fea_size_wall_anisotropic(&FeaSizeWallAnisotropicRequest {
            mesh_path: &stl,
            part_id: "arm_link",
            scenario_template: "cantilever_load",
            load_n: 14.7, // 1.5 kg tip load
            target_fos: 2.5,
            max_deflection_mm: 1.0,
            fixed_face_hint: Some("min_x"),
            load_face_hint: Some("-z"),
            batch_qty: 200,
        })
        .expect("fea_size_wall_anisotropic must succeed");
        assert_eq!(sized.options.len(), 6);
        let mut setup=Spec::default();
        setup.materials.filament="PA12-CF".into();
        setup.boundary.fixed=Face::endpoint("min_x");
        for (i,deg) in [0,90].into_iter().enumerate(){
            setup.boundary.fdm_orientation_deg=deg;
            let actual=solve_member(&stl,"arm_link",ProcessKind::Fdm,&setup,14.7,2.5).unwrap();
            assert!(actual.valid_strength("fdm",[140.,14.,10.],deg));
            assert!((actual.min_fos-sized.fdm_original_fos[i]).abs()<1e-6);
            assert!((actual.max_disp_mm-sized.fdm_original_deflection_mm[i]).abs()<1e-6);
        }
        let [flat,vertical]=sized.fdm_original_fos;
        assert!(flat>vertical && (sized.fdm_flat_vs_vertical_fos_ratio-flat/vertical).abs()<1e-8,"{flat} vs {vertical}");
        let fdm_flat = sized
            .options
            .iter()
            .find(|o| o.process == ProcessKind::Fdm && o.print_orientation_deg < 45.0)
            .unwrap();
        let fdm_vert = sized
            .options
            .iter()
            .find(|o| o.process == ProcessKind::Fdm && o.print_orientation_deg >= 45.0)
            .unwrap();
        assert!(fdm_flat.safety_factor > fdm_vert.safety_factor || fdm_flat.min_wall_mm <= fdm_vert.min_wall_mm);
        let mold_opt = sized
            .options
            .iter()
            .find(|o| o.process == ProcessKind::Mold)
            .unwrap();
        assert!((1.5..=3.5).contains(&mold_opt.min_wall_mm));
        if let Some(ref r) = mold_opt.recommended_ribs {
            assert!(r.anti_sink_ratio <= 0.61, "Mold rib anti-sink violated: {}", r.anti_sink_ratio);
        }
        assert!(sized.options.iter().any(|o| o.recommended));

        let _ = std::fs::remove_dir_all(&tmp);
    }
}

/// For a fixed force and the same normalized constitutive matrix K/E,
/// displacements scale inversely with E. An FDM build direction always
/// requires its own matrix, even when Poisson ratios coincide.
pub fn compare_processes(path:&Path,id:&str,spec:&Spec,force:f64,target:f64,
   choices:&[ProcessKind])->Result<std::collections::BTreeMap<ProcessKind,FeaLoadReport>,String>{
    let mesh=load_tri_mesh_mm(path)?;
    compare_on_mesh(&mesh,path,id,spec,force,target,choices,None)
}

/// Reuse the normalized stiffness for this exact mesh and load.
/// A surface capture is optional because a dense scan may contain millions
/// of vertices. The display and measured maximum use the same modulus ratio.
#[allow(clippy::too_many_arguments)]
pub fn compare_on_mesh(mesh:&TriMeshMm,path:&Path,id:&str,spec:&Spec,force:f64,target:f64,
    choices:&[ProcessKind],trace:Option<Vec<solid_geometry::Triangle>>)
    ->Result<std::collections::BTreeMap<ProcessKind,FeaLoadReport>,String>{
    let start=std::time::Instant::now();
    let mut grid=prepare_hex_grid(mesh)?;
    grid.capture_surface=trace.is_some();
    grid.trace=trace;
    let mut solved:HashMap<(u8,bool),FeaLoadReport>=HashMap::new();
    let mut reports=std::collections::BTreeMap::new();
    let boundary=&spec.boundary;
    for &kind in choices{
        let Ok(material)=spec.materials.structural(kind)else{continue;};
        let nu=match material.category.as_str(){"metal_ref"=>33,"elastomer"=>44,_=>36};
        let law=(nu,kind==ProcessKind::Fdm);
        if !solved.contains_key(&law){
            let mut reference=material.clone();
            reference.modulus_mpa=10000.;
            let result=solve_structural_fea_on_grid(&grid,&path.display().to_string(),id,&reference,force,
                &boundary.force_axis,"auto_root",false,None,start.elapsed().as_millis()as u64,Some(boundary),target)?;
            solved.insert(law,result);
        }
        let mut report=solved[&law].clone();
        let ratio=report.modulus_mpa/material.modulus_mpa;
        report.material_id=material.material_id;
        report.material_name_zh=material.display_name_zh;
        report.recommended_process=kind.as_str().into();
        report.yield_mpa=material.yield_mpa;
        report.modulus_mpa=material.modulus_mpa;
        report.mass_g=grid.vol_mesh_mm3*material.density_g_cm3/1000.;
        report.min_fos=report.safety_factor();
        report.max_disp_mm*=ratio;
        for q in &mut report.stress_samples{q.disp_mm=q.disp_mm.map(|x|x*ratio as f32);}
        for tri in &mut report.vertex_displacements_mm {
            for v in tri {*v=v.map(|x|x*ratio as f32);}
        }
        report.verdict=if report.min_fos<1.{"FRACTURE_RISK"}else if report.min_fos<target ||
            report.max_disp_mm>boundary.max_deflection_mm{"WARNING"}else{"PASS"}.into();
        reports.insert(kind,report);
    }
    Ok(reports)
}
