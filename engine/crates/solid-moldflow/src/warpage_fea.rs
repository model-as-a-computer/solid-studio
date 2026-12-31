//! Tool 48. HEX8 thermoelastic displacement for the selected mold material,
//! with an optional independent CalculiX solution of the same load case.

use crate::bvh_undercut::{load_tri_mesh_mm, TriMeshMm};
use crate::materials_db::{resolve_mold_grade,tait_specific_vol_50};
use crate::packing_cooling::{solve_cooling, PackingCoolingRequest};
use solid_domain::{WarpageFeaReport, WarpageSamplePoint};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use crate::calculix;

fn round2(v: f64) -> f64 {
    (v * 100.0).round() / 100.0
}

fn round3(v: f64) -> f64 {
    (v * 1000.0).round() / 1000.0
}

#[derive(Debug, Clone)]
pub struct WarpageFeaRequest<'a> {
    pub mesh_path: &'a Path,
    pub part_id: &'a str,
    pub material_id: Option<&'a str>,
    pub cooling_layout: &'a str,
    pub tolerance_mm: Option<f64>,
    pub export_calculix_inp: bool,
    pub out_dir: Option<&'a Path>,
}

/// Tool 48 entry point: load mesh from disk and execute 3D Hex8 thermo-elastic FEM warpage solve.
#[allow(clippy::disallowed_types, clippy::disallowed_methods)]
pub fn simulate_warpage_fea(req: &WarpageFeaRequest<'_>) -> Result<WarpageFeaReport, String> {
    let t0 = std::time::Instant::now();
    let mesh = load_tri_mesh_mm(req.mesh_path)?;
    simulate_warpage_fea_mesh(
        &mesh,
        &req.mesh_path.display().to_string(),
        req,
        t0.elapsed().as_millis() as u64,
    )
}

/// Core pure-Rust 3D Hex8 thermo-elastic FEM + SSOR-PCG solver on an in-memory `TriMeshMm`.
#[allow(clippy::disallowed_types, clippy::disallowed_methods)]
pub fn simulate_warpage_fea_mesh(
    mesh: &TriMeshMm,
    mesh_path_label: &str,
    req: &WarpageFeaRequest<'_>,
    load_elapsed_ms: u64,
) -> Result<WarpageFeaReport, String> {
    Ok(solve_field(mesh,mesh_path_label,req,load_elapsed_ms)?.0)
}

pub(crate) fn solve_field(
    mesh:&TriMeshMm,mesh_path_label:&str,req:&WarpageFeaRequest<'_>,load_elapsed_ms:u64
)->Result<(WarpageFeaReport,solid_domain::fit_field::ThermalGrid),String>{
    solve_controlled(mesh,mesh_path_label,req,load_elapsed_ms,&WarpageControls::default())
}

#[derive(Clone,Debug,Default)]
pub struct WarpageControls{
    pub mold_inputs:solid_domain::mold_inputs::MoldInputs,
    pub run_calculix:Option<bool>,
    pub packing_pressure_mpa:Option<f64>,
    pub coolant_inlet_c:Option<f64>,
    pub coolant_flow_lpm:Option<f64>,
}

pub fn simulate_warpage_controlled(req:&WarpageFeaRequest<'_>,controls:&WarpageControls)
    ->Result<WarpageFeaReport,String>{
    let start=std::time::Instant::now();
    let mesh=load_tri_mesh_mm(req.mesh_path)?;
    let label=req.mesh_path.display().to_string();
    Ok(solve_controlled(&mesh,&label,req,start.elapsed().as_millis() as u64,controls)?.0)
}

pub(crate) fn solve_controlled(mesh:&TriMeshMm,mesh_path_label:&str,req:&WarpageFeaRequest<'_>,
    load_elapsed_ms:u64,controls:&WarpageControls)->Result<(WarpageFeaReport,solid_domain::fit_field::ThermalGrid),String>{
    let t_solve = std::time::Instant::now();
    let mat = resolve_mold_grade(req.material_id)?;
    let layout = match req.cooling_layout.to_ascii_lowercase().as_str(){
        "straight"=>"straight","conformal"=>"conformal",
        _=>return Err("Expected straight or conformal cooling".into()),
    };
    let tol_mm = req.tolerance_mm.unwrap_or(0.50);
    if !(0.02..=10.).contains(&tol_mm){return Err("Warpage tolerance must be in 0.02..10 mm".into())}

    // 1. Obtain real cooling ΔT from Tool 47 thermal model on the same mesh
    let pc_req = PackingCoolingRequest {
        mesh_path: req.mesh_path,
        mold_inputs:controls.mold_inputs.clone(),
        part_id: req.part_id,
        material_id: req.material_id,
        packing_pressure_mpa: controls.packing_pressure_mpa,
        coolant_inlet_c: controls.coolant_inlet_c,
        coolant_flow_lpm: controls.coolant_flow_lpm,
        batch_qty: 1000,
        write_openfoam_case: false,
        run_openfoam: false,
        out_dir: None,
    };
    let (pc_rep,fields)=solve_cooling(mesh,mesh_path_label,&pc_req,0)?;
    let (cycle,temperatures)=if layout=="straight"{(&pc_rep.straight,&fields.straight)}else{(&pc_rep.conformal,&fields.conformal)};
    let cooling_delta_t_c=cycle.mold_wall_delta_c;

    // 2. Voxelize part geometry into a structured 3D HEX8 mesh conforming to the real part triangles
    let dims=crate::hex_grid::warpage_dimensions(mesh.span_mm());
    let (nodes, elements, dx, dy, dz,fill) = occupied_bricks(mesh,dims,fields.fill)?;
    let n_nodes = nodes.len();
    let n_elems = elements.len();
    let ndof = n_nodes * 3;

    // 3. Linear elastic constitutive matrix D (isotropic 3D, E in MPa = N/mm², nu = 0.36)
    let e_mpa = mat.modulus_mpa.max(5.0);
    let nu = if mat.category == "elastomer" { 0.44 } else { 0.36 };
    let d_mat = isotropic_d_matrix(e_mpa, nu);

    // Precompute identical brick element 24x24 stiffness matrix Ke & strain-displacement B matrices
    // at 2x2x2 Gauss points for uniform brick cell (dx, dy, dz).
    let (ke_brick, b_gauss, det_j) = brick(dx, dy, dz, &d_mat, true);

    let span=mesh.span_mm();
    let thick_axis = if span[2] <= span[0] && span[2] <= span[1] {
        2
    } else if span[1] <= span[0] {
        1
    } else {
        0
    };

    let bmin = mesh.bbox_min;
    let cte = mat.cte_ppm_k * 1e-6; // 1/K
    let s_flow = mat.shrink_flow_pct / 100.0;
    let s_trans = mat.shrink_trans_pct / 100.0;
    let s_mean = (s_flow + 2.0 * s_trans) / 3.0;
    // Average the finer thermal mesh within each brick. Use the Tait
    // change in effective pressure transferred from the same packing
    // estimate. Subtract the mean so the bulk allowance is applied once.
    let mut isotropic=Vec::with_capacity(n_elems);
    let mut weighted=0.;
    let steps=[dx,dy,dz];
    let reference=mat.eject_temp_c+22.;
    let volume_at_gate=tait_specific_vol_50(&mat,reference,pc_rep.packing_pressure_mpa*1e6);
    for (elem,&weight) in elements.iter().zip(&fill) {
        let cell:[usize;3]=std::array::from_fn(|k|((nodes[elem[0]][k]-bmin[k])/steps[k]).round()as usize);
        let i=(cell[2]*dims[1]+cell[1])*dims[0]+cell[0];
        let temperature=temperatures.get(i).copied().flatten()
            .ok_or("Thermal mesh does not resolve a loaded HEX8 cell")?;
        let v=fields.load.get(i).copied().flatten().ok_or("Missing packing field at a loaded HEX8 cell")?;
        let pressure=v.pressure_mpa;
        let volume=tait_specific_vol_50(&mat,reference,pressure*1e6);
        let strain=(volume_at_gate/volume).cbrt()-1.-cte*(temperature-25.);
        weighted+=weight*strain;
        isotropic.push((strain,v.orientation));
    }
    let mean_strain=weighted/fill.iter().sum::<f64>();
    let mut rows: Vec<HashMap<usize, f64>> = vec![HashMap::new(); ndof];
    let mut f_glob = vec![0.0_f64; ndof];

    for ((elem,weight),(strain,orientation)) in elements.iter().zip(&fill).zip(isotropic) {
        let mut eps0 = [0.0_f64; 6];
        // Rotate the difference between the flow and transverse
        // contraction into the element frame. Shears use engineering units.
        for k in 0..3{
            eps0[k]=strain-mean_strain-(s_trans-s_mean)-(s_flow-s_trans)*orientation[k];
            eps0[k+3]=-2.*(s_flow-s_trans)*orientation[k+3];
        }

        // Element nodal thermal load fe = sum_gp (B^T * D * eps0 * detJ)
        let d_eps = mat6_vec6(&d_mat, &eps0);
        let mut fe = [0.0_f64; 24];
        for b in &b_gauss {
            for i in 0..24 {
                let mut acc = 0.0;
                for c in 0..6 {
                    acc += b[c][i] * d_eps[c];
                }
                fe[i] += acc * det_j;
            }
        }

        // Scatter Ke & fe into global system
        let mut dof_map = [0usize; 24];
        for (a, &ni) in elem.iter().enumerate() {
            dof_map[a * 3] = ni * 3;
            dof_map[a * 3 + 1] = ni * 3 + 1;
            dof_map[a * 3 + 2] = ni * 3 + 2;
        }
        for i in 0..24 {
            let gi = dof_map[i];
            f_glob[gi] += fe[i]*weight;
            let row = &mut rows[gi];
            for j in 0..24 {
                let val = ke_brick[i][j]*weight;
                if val.abs() > 1e-14 {
                    *row.entry(dof_map[j]).or_insert(0.0) += val;
                }
            }
        }
    }

    // 5. Apply statically-determinate 3-2-1 kinematic pins (eliminates 6 rigid-body modes cleanly)
    let long_axis=if span[0]>=span[1] && span[0]>=span[2]{0}else if span[1]>=span[2]{1}else{2};
    let fixed_dofs = select_321_kinematic_pins(&nodes, long_axis, thick_axis);
    let mut is_fixed = vec![false; ndof];
    for &d in &fixed_dofs {
        is_fixed[d] = true;
    }

    // Build compressed sparse matrix (CSR) with Dirichlet zero rows/cols on the 6 pin DOFs
    let (row_ptr, col_idx, values, diag) = build_csr_with_bc(&rows, &is_fixed, &mut f_glob);

    // 6. Solve K * u = f via real Symmetric Gauss-Seidel (SSOR) Preconditioned Conjugate Gradient (PCG)
    let (u_disp, pcg_iterations, pcg_residual) =
        solve_ssor_pcg(&row_ptr, &col_idx, &values, &diag, &f_glob, 2500, 1e-7);

    // 7. Estimate warpage & best-fit-plane flatness error
    let mut max_warpage_mm = 0.0_f64;
    let mut peak_disp = [0.0_f64; 3];
    // The constraint nodes suppress rigid modes, but their locations
    // should not determine the measured distortion in the free part.
    let node_disps=remove_rigid_motion(&nodes,&u_disp)?;
    for &d in &node_disps {
        let mag = (d[0] * d[0] + d[1] * d[1] + d[2] * d[2]).sqrt();
        if mag > max_warpage_mm {
            max_warpage_mm = mag;
            peak_disp = d;
        }
    }

    // Flatness error: peak-to-valley out-of-plane warpage distortion relative to best-fit plane
    // over the nodal displacement field (a rigid zero-warpage curved part has 0.000 mm flatness error!).
    let mut warp_surface_pts: Vec<[f64; 3]> = Vec::with_capacity(n_nodes);
    let datum_thresh = bmin[thick_axis] + [dx, dy, dz][thick_axis] * 1e-6;
    for ni in 0..n_nodes {
        if nodes[ni][thick_axis] <= datum_thresh {
            let mut pt = nodes[ni];
            // Replace normal coordinate with pure solved warpage displacement along thick_axis
            pt[thick_axis] = node_disps[ni][thick_axis];
            warp_surface_pts.push(pt);
        }
    }
    if warp_surface_pts.len() < 4 {
        warp_surface_pts.clear();
        for ni in 0..n_nodes {
            let mut pt = nodes[ni];
            pt[thick_axis] = node_disps[ni][thick_axis];
            warp_surface_pts.push(pt);
        }
    }
    let flatness_error_mm = compute_plane_flatness_mm(&warp_surface_pts, thick_axis);

    // 8. Build up to 64 evenly-spaced 5x exaggerated warpage field samples for 3D UI overlay
    let sample_step = (n_nodes / 64).max(1);
    let mut warpage_5x_samples: Vec<WarpageSamplePoint> = Vec::with_capacity(64);
    for ni in (0..n_nodes).step_by(sample_step).take(64) {
        let p = nodes[ni];
        let d = node_disps[ni];
        let mag = (d[0] * d[0] + d[1] * d[1] + d[2] * d[2]).sqrt();
        warpage_5x_samples.push(WarpageSamplePoint {
            orig_mm: [round2(p[0]) as f32, round2(p[1]) as f32, round2(p[2]) as f32],
            disp_mm: [round3(d[0]) as f32, round3(d[1]) as f32, round3(d[2]) as f32],
            warped_5x_mm: [
                round2(p[0] + 5.0 * d[0]) as f32,
                round2(p[1] + 5.0 * d[1]) as f32,
                round2(p[2] + 5.0 * d[2]) as f32,
            ],
            mag_mm: round3(mag) as f32,
        });
    }

    // Inverse camber mold compensation vector (-85% of peak deflection)
    let inverse_camber_compensation_mm = [
        round3(-0.85 * peak_disp[0]) as f32,
        round3(-0.85 * peak_disp[1]) as f32,
        round3(-0.85 * peak_disp[2]) as f32,
    ];

    if !pcg_residual.is_finite() || pcg_residual>1e-5 || !u_disp.iter().all(|x|x.is_finite()){
        return Err(format!("HEX8 did not converge (residual {pcg_residual})"))
    }
    let pass=flatness_error_mm<=tol_mm && max_warpage_mm<=tol_mm;
    let calculix_native_available=calculix::configured().is_some();
    let export=req.export_calculix_inp.then(||req.out_dir.map(PathBuf::from)
        .unwrap_or_else(||solid_domain::resolve_solidworks_home().join("out/moldflow_3d")));
    let deck=calculix::Deck{nodes:&nodes,elements:&elements,occupied:&fill,fixed:&fixed_dofs,
        force:&f_glob,modulus_mpa:e_mpa,poisson:nu};
    let (calculix_inp_path,calculix_comparison)=calculix::verify(&deck,&u_disp,controls.run_calculix,export.as_deref())?;
    let step=[dx,dy,dz];
    let field=solid_domain::fit_field::ThermalGrid::build(bmin,step,dims,&nodes,&elements,
        &node_disps,pcg_residual,layout);
    Ok((WarpageFeaReport {
        part_id: req.part_id.to_string(),
        mesh_path: mesh_path_label.to_string(),
        material_id: mat.material_id,
        material_name_zh: mat.display_name_zh,
        cooling_layout: layout.to_string(),
        solver_backend: if calculix_comparison.is_some(){solid_domain::WARP_CCX_BACKEND}else{solid_domain::WARP_BACKEND}.into(),
        calculix_comparison,
        thermal:cycle.thermal.clone(),
        displacement_field:Some(field.clone()),
        provenance: format!("C3D8I SSOR-PCG on {dims:?} cells with averaged ejection temperatures, projected packing and bulk allowance. CalculiX comparisons cover nodal displacements for identical discretized loads only. Physical warpage requires measured validation. {} · {}",if controls.mold_inputs.feed.is_some(){"Flow directions estimated from the selected gates and arrival gradient"}else{"Longest axis assumed for flow"},mat.summary_zh),
        solve_time_ms: load_elapsed_ms + t_solve.elapsed().as_millis() as u64,
        hex_element_count: n_elems,
        node_count: n_nodes,
        dof_count: ndof,
        pcg_iterations,
        pcg_residual,
        shrink_flow_pct: mat.shrink_flow_pct,
        shrink_trans_pct: mat.shrink_trans_pct,
        cooling_delta_t_c,
        max_warpage_mm,
        flatness_error_mm,
        tolerance_mm: tol_mm,
        pass,
        inverse_camber_compensation_mm,
        warpage_5x_samples,
        calculix_inp_path,
        calculix_native_available,
    },field))
}

/// Adaptive structural HEX8 grid: starts fast at Tier 1 (~300 cells), then
/// automatically refines for thin-walled / complex multi-feature solids so
/// real CAD parts resolve continuous load paths cleanly.
pub(crate) fn build_conforming_hex8_mesh(
    mesh: &TriMeshMm,
) -> Result<(Vec<[f64; 3]>, Vec<[usize; 8]>, f64, f64, f64, Vec<f64>), String> {
    let span = mesh.span_mm();
    let dims1 = crate::hex_grid::dimensions(span);
    let mut last_err = match crate::hex_grid::fractions(mesh, dims1)
        .and_then(|f| occupied_bricks_with_policy(mesh, dims1, f, 0.0001, false))
    {
        Ok(res) => return Ok(res),
        Err(e) => e,
    };
    for (target, max_ax, sliver_tol, allow_minor_islands) in [
        (16.0_f64, 18usize, 0.002_f64, false),
        (22.0_f64, 24usize, 0.005_f64, true),
    ] {
        let dims = crate::hex_grid::dimensions_for_target(span, target, max_ax);
        if dims == dims1 && !allow_minor_islands {
            continue;
        }
        match crate::hex_grid::fractions(mesh, dims)
            .and_then(|f| occupied_bricks_with_policy(mesh, dims, f, sliver_tol, allow_minor_islands))
        {
            Ok(res) => return Ok(res),
            Err(e) => last_err = e,
        }
    }
    Err(last_err)
}

fn occupied_bricks(
    mesh: &TriMeshMm,
    dims: [usize; 3],
    fill: Vec<f64>,
) -> Result<(Vec<[f64; 3]>, Vec<[usize; 8]>, f64, f64, f64, Vec<f64>), String> {
    occupied_bricks_with_policy(mesh, dims, fill, 0.0001, false)
}

fn occupied_bricks_with_policy(
    mesh: &TriMeshMm,
    [nx, ny, nz]: [usize; 3],
    mut fill: Vec<f64>,
    sliver_tol: f64,
    allow_minor_islands: bool,
) -> Result<(Vec<[f64; 3]>, Vec<[usize; 8]>, f64, f64, f64, Vec<f64>), String> {
    let bmin = mesh.bbox_min;
    let span = mesh.span_mm();
    if fill.len() != nx * ny * nz || fill.iter().any(|f| !(0.0..=1.00000001).contains(f)) {
        return Err("Invalid material occupancy".into());
    }
    // Avoid nearly singular slivers. Never inflate a weak ligament into a
    // solid cell. Bound the removed volume and test structural connectivity below.
    let volume = fill.iter().sum::<f64>();
    let mut removed = 0.;
    for f in &mut fill {
        if *f < 0.0001 {
            removed += *f;
            *f = 0.;
        }
    }
    if removed > volume * sliver_tol {
        return Err("Thin sections need a finer grid for structural analysis".into());
    }
    let dx = span[0] / nx as f64;
    let dy = span[1] / ny as f64;
    let dz = span[2] / nz as f64;

    let active: Vec<_> = fill.iter().map(|f| *f > 0.).collect();
    let active_count = active.iter().filter(|a| **a).count();
    let total_vol: f64 = fill.iter().sum();
    let cell_idx = |ix: usize, iy: usize, iz: usize| -> usize { (iz * ny + iy) * nx + ix };

    let find_best_comp = |edge_coupled: bool| -> Vec<usize> {
        let mut visited = vec![false; nx * ny * nz];
        let mut best: Vec<usize> = Vec::new();
        let mut best_vol = 0.0_f64;
        for start in 0..(nx * ny * nz) {
            if !active[start] || visited[start] {
                continue;
            }
            let mut comp = Vec::new();
            let mut comp_vol = 0.0_f64;
            let mut stack = vec![start];
            visited[start] = true;
            while let Some(c) = stack.pop() {
                comp.push(c);
                comp_vol += fill[c];
                let ix = c % nx;
                let iy = (c / nx) % ny;
                let iz = c / (nx * ny);
                let mut try_push = |nx_i: isize, ny_i: isize, nz_i: isize| {
                    if nx_i >= 0
                        && nx_i < nx as isize
                        && ny_i >= 0
                        && ny_i < ny as isize
                        && nz_i >= 0
                        && nz_i < nz as isize
                    {
                        let nid = cell_idx(nx_i as usize, ny_i as usize, nz_i as usize);
                        if active[nid] && !visited[nid] {
                            visited[nid] = true;
                            stack.push(nid);
                        }
                    }
                };
                // 6 face-sharing neighbors (4 shared HEX8 nodes = 12 coupled DOFs)
                try_push(ix as isize - 1, iy as isize, iz as isize);
                try_push(ix as isize + 1, iy as isize, iz as isize);
                try_push(ix as isize, iy as isize - 1, iz as isize);
                try_push(ix as isize, iy as isize + 1, iz as isize);
                try_push(ix as isize, iy as isize, iz as isize - 1);
                try_push(ix as isize, iy as isize, iz as isize + 1);
                if edge_coupled {
                    // 12 edge-sharing neighbors (2 shared HEX8 nodes = 6 coupled DOFs)
                    // handles thin diagonal ribs/webs on stepped voxel boundaries cleanly.
                    for (dx_i, dy_i, dz_i) in [
                        (-1, -1, 0), (-1, 1, 0), (1, -1, 0), (1, 1, 0),
                        (-1, 0, -1), (-1, 0, 1), (1, 0, -1), (1, 0, 1),
                        (0, -1, -1), (0, -1, 1), (0, 1, -1), (0, 1, 1),
                    ] {
                        try_push(ix as isize + dx_i, iy as isize + dy_i, iz as isize + dz_i);
                    }
                }
            }
            if comp_vol > best_vol || (comp_vol == best_vol && comp.len() > best.len()) {
                best_vol = comp_vol;
                best = comp;
            }
        }
        best
    };

    let mut best_comp = find_best_comp(false);
    if best_comp.len() != active_count && allow_minor_islands {
        let coupled = find_best_comp(true);
        if coupled.len() > best_comp.len() {
            best_comp = coupled;
        }
    }
    let best_vol: f64 = best_comp.iter().map(|&i| fill[i]).sum();
    let covered_ok = best_comp.len() == active_count
        || (allow_minor_islands
            && best_comp.len() >= 4
            && total_vol > 0.0
            && best_vol >= total_vol * 0.12);
    if best_comp.len() < 4 || !covered_ok {
        return Err("结构网格不能分辨连续承载路径，请分件或细化模型".into());
    }
    let fractions=best_comp.iter().map(|i|fill[*i]).collect();
    let mut node_map: HashMap<(usize, usize, usize), usize> = HashMap::new();
    let mut nodes: Vec<[f64; 3]> = Vec::new();
    let mut elements: Vec<[usize; 8]> = Vec::with_capacity(best_comp.len());

    let mut get_node = |gx: usize, gy: usize, gz: usize| -> usize {
        if let Some(&idx) = node_map.get(&(gx, gy, gz)) {
            return idx;
        }
        let idx = nodes.len();
        nodes.push([
            bmin[0] + gx as f64 * dx,
            bmin[1] + gy as f64 * dy,
            bmin[2] + gz as f64 * dz,
        ]);
        node_map.insert((gx, gy, gz), idx);
        idx
    };

    for cid in best_comp {
        let ix = cid % nx;
        let iy = (cid / nx) % ny;
        let iz = cid / (nx * ny);
        // Standard HEX8 / C3D8 node ordering:
        // 0:(0,0,0) 1:(1,0,0) 2:(1,1,0) 3:(0,1,0) 4:(0,0,1) 5:(1,0,1) 6:(1,1,1) 7:(0,1,1)
        let e = [
            get_node(ix, iy, iz),
            get_node(ix + 1, iy, iz),
            get_node(ix + 1, iy + 1, iz),
            get_node(ix, iy + 1, iz),
            get_node(ix, iy, iz + 1),
            get_node(ix + 1, iy, iz + 1),
            get_node(ix + 1, iy + 1, iz + 1),
            get_node(ix, iy + 1, iz + 1),
        ];
        elements.push(e);
    }

    Ok((nodes, elements, dx, dy, dz,fractions))
}

pub(crate) fn isotropic_d_matrix(e: f64, nu: f64) -> [[f64; 6]; 6] {
    let fac = e / ((1.0 + nu) * (1.0 - 2.0 * nu));
    let c11 = fac * (1.0 - nu);
    let c12 = fac * nu;
    let g = fac * (1.0 - 2.0 * nu) * 0.5;
    [
        [c11, c12, c12, 0.0, 0.0, 0.0],
        [c12, c11, c12, 0.0, 0.0, 0.0],
        [c12, c12, c11, 0.0, 0.0, 0.0],
        [0.0, 0.0, 0.0, g, 0.0, 0.0],
        [0.0, 0.0, 0.0, 0.0, g, 0.0],
        [0.0, 0.0, 0.0, 0.0, 0.0, g],
    ]
}

fn mat6_vec6(m: &[[f64; 6]; 6], v: &[f64; 6]) -> [f64; 6] {
    let mut out = [0.0_f64; 6];
    for i in 0..6 {
        let mut s = 0.0;
        for j in 0..6 {
            s += m[i][j] * v[j];
        }
        out[i] = s;
    }
    out
}

pub(crate) type Ke24 = [[f64; 24]; 24];
pub(crate) type BMat6x24 = [[f64; 24]; 6];

/// Axis-aligned rectangular bricks with optional incompatible displacement
/// modes. Static condensation of nine element-local amplitudes avoids locking
/// in bending without discarding shear stiffness or using one-point quadrature.
pub(crate) fn brick(dx:f64,dy:f64,dz:f64,d_mat:&[[f64;6];6],bending:bool)
    ->(Ke24,Vec<BMat6x24>,f64){
    let gp = [-1.0 / 3.0_f64.sqrt(), 1.0 / 3.0_f64.sqrt()];
    let signs: [[f64; 3]; 8] = [
        [-1.0, -1.0, -1.0],
        [1.0, -1.0, -1.0],
        [1.0, 1.0, -1.0],
        [-1.0, 1.0, -1.0],
        [-1.0, -1.0, 1.0],
        [1.0, -1.0, 1.0],
        [1.0, 1.0, 1.0],
        [-1.0, 1.0, 1.0],
    ];
    let det_j = (dx * dy * dz) / 8.0;
    let inv_jx = 2.0 / dx;
    let inv_jy = 2.0 / dy;
    let inv_jz = 2.0 / dz;

    let mut ke = [[0.0_f64; 24]; 24];
    let mut b_all: Vec<[[f64; 24]; 6]> = Vec::with_capacity(8);

    for &xi in &gp {
        for &eta in &gp {
            for &zeta in &gp {
                let mut b = [[0.0_f64; 24]; 6];
                for (a, &[sx, sy, sz]) in signs.iter().enumerate() {
                    let dndx = 0.125 * sx * (1.0 + sy * eta) * (1.0 + sz * zeta) * inv_jx;
                    let dndy = 0.125 * (1.0 + sx * xi) * sy * (1.0 + sz * zeta) * inv_jy;
                    let dndz = 0.125 * (1.0 + sx * xi) * (1.0 + sy * eta) * sz * inv_jz;
                    let c = a * 3;
                    b[0][c] = dndx;
                    b[1][c + 1] = dndy;
                    b[2][c + 2] = dndz;
                    b[3][c] = dndy;
                    b[3][c + 1] = dndx;
                    b[4][c + 1] = dndz;
                    b[4][c + 2] = dndy;
                    b[5][c] = dndz;
                    b[5][c + 2] = dndx;
                }

                b_all.push(b);
            }
        }
    }

    if bending {
        // Each local displacement varies as 1-xi_i^2. Its gradient is
        // proportional to xi_i. At the eight Gauss points, the three
        // coordinate signs are orthogonal. Each contributes one normal
        // strain and two engineering shears, uncoupled for isotropic or axis-aligned orthotropic D.
        for (dir,rows) in [[0usize,3,5],[1,3,4],[2,4,5]].into_iter().enumerate(){
            let sign=|g:usize|if g&(4>>dir)==0{-1.}else{1.};
            for r in rows {
                let mut coefficient=[0.;24];
                for (g,b) in b_all.iter().enumerate(){
                    for k in 0..6{
                        let weight=sign(g)*d_mat[r][k]/(8.*d_mat[r][r]);
                        for j in 0..24{coefficient[j]+=weight*b[k][j];}
                    }
                }
                for (g,b) in b_all.iter_mut().enumerate(){
                    for j in 0..24{b[r][j]-=sign(g)*coefficient[j];}
                }
            }
        }
    }
    for b in &b_all{
        // Accumulate Ke += B^T * D * B * detJ
        let mut db = [[0.0_f64; 24]; 6];
        for r in 0..6 {
            for col in 0..24 {
                let mut s = 0.0;
                for k in 0..6 {
                    s += d_mat[r][k] * b[k][col];
                }
                db[r][col] = s;
            }
        }
        for i in 0..24 {
            for j in 0..24 {
                let mut s = 0.0;
                for k in 0..6 {
                    s += b[k][i] * db[k][j];
                }
                ke[i][j] += s * det_j;
            }
        }
    }
    (ke, b_all, det_j)
}

/// Pick 3 non-collinear nodes for statically-determinate 3-2-1 kinematic pins (6 DOFs total).
fn select_321_kinematic_pins(
    nodes: &[[f64; 3]],
    long_axis: usize,
    thick_axis: usize,
) -> Vec<usize> {
    let third_axis = 3 - long_axis - thick_axis;
    // Node A: minimum along long_axis, tie-break by thick_axis then third_axis
    let node_a = (0..nodes.len())
        .min_by(|&i, &j| {
            nodes[i][long_axis]
                .partial_cmp(&nodes[j][long_axis])
                .unwrap_or(std::cmp::Ordering::Equal)
                .then_with(|| {
                    nodes[i][thick_axis]
                        .partial_cmp(&nodes[j][thick_axis])
                        .unwrap_or(std::cmp::Ordering::Equal)
                })
                .then_with(|| {
                    nodes[i][third_axis]
                        .partial_cmp(&nodes[j][third_axis])
                        .unwrap_or(std::cmp::Ordering::Equal)
                })
        })
        .unwrap_or(0);

    // Projected non-collinearity is essential. Independent coordinate
    // extrema can select the same corner and leave a rotation unconstrained.
    let pa=nodes[node_a];
    let dist=|i:usize,k:usize|nodes[i][k]-pa[k];
    let node_b=(0..nodes.len()).max_by(|&i,&j|
        dist(i,long_axis).abs().total_cmp(&dist(j,long_axis).abs())
        .then(dist(j,third_axis).abs().total_cmp(&dist(i,third_axis).abs()))
        .then(dist(j,thick_axis).abs().total_cmp(&dist(i,thick_axis).abs()))).unwrap();
    let area=|i:usize|(dist(node_b,long_axis)*dist(i,third_axis)-dist(node_b,third_axis)*dist(i,long_axis)).abs();
    let node_c=(0..nodes.len()).max_by(|&i,&j|area(i).total_cmp(&area(j))
        .then(dist(j,thick_axis).abs().total_cmp(&dist(i,thick_axis).abs()))).unwrap();

    let mut dofs = vec![
        node_a * 3,
        node_a * 3 + 1,
        node_a * 3 + 2,
        node_b * 3 + third_axis,
        node_b * 3 + thick_axis,
        node_c * 3 + thick_axis,
    ];
    dofs.sort_unstable();
    dofs.dedup();
    dofs
}

pub(crate) fn build_csr_with_bc(
    rows: &[HashMap<usize, f64>],
    is_fixed: &[bool],
    f_glob: &mut [f64],
) -> (Vec<usize>, Vec<usize>, Vec<f64>, Vec<f64>) {
    let n = rows.len();
    let mut row_ptr = Vec::with_capacity(n + 1);
    let mut col_idx = Vec::with_capacity(n * 24);
    let mut values = Vec::with_capacity(n * 24);
    let mut diag = vec![1.0_f64; n];

    row_ptr.push(0);
    for i in 0..n {
        if is_fixed[i] {
            f_glob[i] = 0.0;
            col_idx.push(i);
            values.push(1.0);
            diag[i] = 1.0;
        } else {
            let mut entries: Vec<(usize, f64)> = rows[i]
                .iter()
                .filter(|(&j, _)| !is_fixed[j])
                .map(|(&j, &v)| (j, v))
                .collect();
            entries.sort_unstable_by_key(|&(j, _)| j);
            for (j, v) in entries {
                if j == i {
                    diag[i] = v.abs().max(1e-9);
                }
                col_idx.push(j);
                values.push(v);
            }
        }
        row_ptr.push(col_idx.len());
    }
    (row_ptr, col_idx, values, diag)
}

fn csr_matvec(
    row_ptr: &[usize],
    col_idx: &[usize],
    values: &[f64],
    x: &[f64],
    y: &mut [f64],
) {
    for i in 0..(row_ptr.len() - 1) {
        let mut s = 0.0;
        for idx in row_ptr[i]..row_ptr[i + 1] {
            s += values[idx] * x[col_idx[idx]];
        }
        y[i] = s;
    }
}

/// Symmetric Gauss-Seidel (`omega = 1.0` SSOR) preconditioner: solves `(D + L) D^-1 (D + U) z = r`
/// directly on the sorted symmetric CSR matrix (`0` extra allocations beyond workspace `z`).
fn apply_sgs_preconditioner(
    row_ptr: &[usize],
    col_idx: &[usize],
    values: &[f64],
    diag: &[f64],
    r: &[f64],
    z: &mut [f64],
) {
    let n = r.len();
    // Forward sweep: (D + L) y = r  (stored in z)
    for i in 0..n {
        let mut s = r[i];
        for idx in row_ptr[i]..row_ptr[i + 1] {
            let j = col_idx[idx];
            if j < i {
                s -= values[idx] * z[j];
            } else {
                break;
            }
        }
        z[i] = s / diag[i];
    }
    // Scale by D: y <- D * y
    for i in 0..n {
        z[i] *= diag[i];
    }
    // Backward sweep: (D + U) z = y
    for i in (0..n).rev() {
        let mut s = z[i];
        for idx in row_ptr[i]..row_ptr[i + 1] {
            let j = col_idx[idx];
            if j > i {
                s -= values[idx] * z[j];
            }
        }
        z[i] = s / diag[i];
    }
}

/// Real Symmetric Gauss-Seidel (SSOR) Preconditioned Conjugate Gradient (`PCG`) solver
/// for symmetric positive-definite `K u = f` (converges rapidly even on thin high-aspect-ratio shells).
pub(crate) fn solve_ssor_pcg(
    row_ptr: &[usize],
    col_idx: &[usize],
    values: &[f64],
    diag: &[f64],
    b: &[f64],
    max_iter: usize,
    tol: f64,
) -> (Vec<f64>, usize, f64) {
    let n = b.len();
    let mut x = vec![0.0_f64; n];
    let mut r = b.to_vec();
    let b_norm = b.iter().map(|v| v * v).sum::<f64>().sqrt().max(1e-12);

    let mut z = vec![0.0_f64; n];
    apply_sgs_preconditioner(row_ptr, col_idx, values, diag, &r, &mut z);
    let mut p = z.clone();
    let mut ap = vec![0.0_f64; n];
    let mut rz_old: f64 = r.iter().zip(&z).map(|(a, b)| a * b).sum();
    let mut iters = 0usize;

    for it in 1..=max_iter {
        iters = it;
        csr_matvec(row_ptr, col_idx, values, &p, &mut ap);
        let pap: f64 = p.iter().zip(&ap).map(|(a, b)| a * b).sum();
        if !pap.is_finite() || pap<=0. || !rz_old.is_finite() || rz_old<=0. {
            break;
        }
        let alpha = rz_old / pap;
        let mut r_norm_sq = 0.0_f64;
        for i in 0..n {
            x[i] += alpha * p[i];
            r[i] -= alpha * ap[i];
            r_norm_sq += r[i] * r[i];
        }
        if r_norm_sq.sqrt() / b_norm <= tol {
            break;
        }
        // Periodic true residual refresh prevents orthogonality drift on ultra-slender shells
        if it % 200 == 0 {
            csr_matvec(row_ptr, col_idx, values, &x, &mut ap);
            for i in 0..n {
                r[i] = b[i] - ap[i];
            }
        }
        apply_sgs_preconditioner(row_ptr, col_idx, values, diag, &r, &mut z);
        let rz_new: f64 = r.iter().zip(&z).map(|(a, b)| a * b).sum();
        let beta = rz_new / rz_old;
        for i in 0..n {
            p[i] = z[i] + beta * p[i];
        }
        rz_old = rz_new;
    }

    // Check the computed solution, not the recursively updated residual.
    // A fixed absolute cutoff on p^T K p drops valid low-force solves.
    csr_matvec(row_ptr, col_idx, values, &x, &mut ap);
    let mut rel_res = b.iter().zip(&ap).map(|(y, z)| (y - z).powi(2)).sum::<f64>().sqrt() / b_norm;

    // Direct Cholesky (LL^T) fallback for ill-conditioned small/medium slender shells (e.g. 128:1 thin screen plates)
    if (!rel_res.is_finite() || rel_res > 1e-5) && n <= 1600 {
        if let Some(x_dir) = solve_cholesky_csr(row_ptr, col_idx, values, b) {
            csr_matvec(row_ptr, col_idx, values, &x_dir, &mut ap);
            let res_dir = b.iter().zip(&ap).map(|(y, z)| (y - z).powi(2)).sum::<f64>().sqrt() / b_norm;
            if res_dir.is_finite() && (res_dir < rel_res || !rel_res.is_finite()) {
                x = x_dir;
                rel_res = res_dir;
                iters = iters.max(1);
            }
        }
    }
    (x, iters, rel_res)
}

/// Exact dense Cholesky (`L L^T = K`) solver for small ill-conditioned SPD stiffness matrices (`n <= 1600`).
fn solve_cholesky_csr(
    row_ptr: &[usize],
    col_idx: &[usize],
    values: &[f64],
    b: &[f64],
) -> Option<Vec<f64>> {
    let n = b.len();
    // Compute half-bandwidth so Cholesky runs in O(n * bw^2) instead of O(n^3)
    let mut bw = 0usize;
    for i in 0..n {
        for idx in row_ptr[i]..row_ptr[i + 1] {
            let j = col_idx[idx];
            if j <= i {
                bw = bw.max(i - j);
            }
        }
    }
    let width = bw + 1;
    // Lower-triangular band storage: band[i * width + (i - j)] holds L_{i,j} for j <= i
    let mut band = vec![0.0_f64; n * width];
    for i in 0..n {
        for idx in row_ptr[i]..row_ptr[i + 1] {
            let j = col_idx[idx];
            if j <= i {
                band[i * width + (i - j)] = values[idx];
            }
        }
    }
    // Banded Cholesky factorization: A = L L^T
    for i in 0..n {
        let j_start = i.saturating_sub(bw);
        for j in j_start..=i {
            let mut sum = band[i * width + (i - j)];
            let k_start = i.saturating_sub(bw);
            for k in k_start..j {
                sum -= band[i * width + (i - k)] * band[j * width + (j - k)];
            }
            if i == j {
                if !sum.is_finite() || sum <= 1e-18 {
                    return None;
                }
                band[i * width] = sum.sqrt();
            } else {
                band[i * width + (i - j)] = sum / band[j * width];
            }
        }
    }
    // Forward solve: L y = b
    let mut y = vec![0.0_f64; n];
    for i in 0..n {
        let mut sum = b[i];
        let k_start = i.saturating_sub(bw);
        for k in k_start..i {
            sum -= band[i * width + (i - k)] * y[k];
        }
        y[i] = sum / band[i * width];
    }
    // Backward solve: L^T x = y
    let mut x = vec![0.0_f64; n];
    for i in (0..n).rev() {
        let mut sum = y[i];
        let k_end = (i + bw).min(n - 1);
        for k in (i + 1)..=k_end {
            sum -= band[k * width + (k - i)] * x[k];
        }
        x[i] = sum / band[i * width];
    }
    Some(x)
}

/// Compute exact peak-to-valley flatness deviation (mm) of `pts` from their least-squares best-fit plane
/// `w(u, v) = a0 + a1 * u + a2 * v`.
fn compute_plane_flatness_mm(pts: &[[f64; 3]], normal_axis: usize) -> f64 {
    if pts.len() < 4 {
        return 0.0;
    }
    let (u_ax, v_ax) = match normal_axis {
        0 => (1, 2),
        1 => (0, 2),
        _ => (0, 1),
    };

    // Normal equations for 3x3 least squares
    let mut a = [[0.0_f64; 3]; 3];
    let mut rhs = [0.0_f64; 3];
    for p in pts {
        let u = p[u_ax];
        let v = p[v_ax];
        let w = p[normal_axis];
        let basis = [1.0, u, v];
        for i in 0..3 {
            rhs[i] += basis[i] * w;
            for j in 0..3 {
                a[i][j] += basis[i] * basis[j];
            }
        }
    }
    let coeffs = solve_3x3(a, rhs).unwrap_or([0.0, 0.0, 0.0]);
    let mut min_e = f64::INFINITY;
    let mut max_e = f64::NEG_INFINITY;
    for p in pts {
        let pred = coeffs[0] + coeffs[1] * p[u_ax] + coeffs[2] * p[v_ax];
        let err = p[normal_axis] - pred;
        min_e = min_e.min(err);
        max_e = max_e.max(err);
    }
    (max_e - min_e).max(0.0)
}

/// Least-squares infinitesimal translation and rotation. Do not remove
/// dimensional strain or bending. Coordinates are in millimetres.
fn remove_rigid_motion(nodes:&[[f64;3]],u:&[f64])->Result<Vec<[f64;3]>,String>{
    type Vec3=[f64;3];
    let cross=|a:Vec3,b:Vec3|[a[1]*b[2]-a[2]*b[1],a[2]*b[0]-a[0]*b[2],a[0]*b[1]-a[1]*b[0]];
    let center:Vec3=std::array::from_fn(|k|nodes.iter().map(|p|p[k]).sum::<f64>()/nodes.len()as f64);
    let offset:Vec3=std::array::from_fn(|k|u.chunks_exact(3).map(|p|p[k]).sum::<f64>()/nodes.len()as f64);
    let local=|i:usize|->(Vec3,Vec3){(std::array::from_fn(|k|nodes[i][k]-center[k]),
        std::array::from_fn(|k|u[3*i+k]-offset[k]))};
    let mut j=[[0.;3];3];
    let mut b=[0.;3];
    for i in 0..nodes.len(){
        let (r,d)=local(i);
        let rr=r.iter().map(|x|x*x).sum::<f64>();
        let moment=cross(r,d);
        for k in 0..3{
            b[k]+=moment[k];
            j[k][k]+=rr;
            for m in 0..3{j[k][m]-=r[k]*r[m]}
        }
    }
    let rotation=solve_3x3(j,b).ok_or("Cannot align the displaced nodes")?;
    Ok((0..nodes.len()).map(|i|{
        let (r,d)=local(i);
        let spin=cross(rotation,r);
        std::array::from_fn(|k|d[k]-spin[k])
    }).collect())
}

pub(crate) fn solve_3x3(mut a: [[f64; 3]; 3], mut b: [f64; 3]) -> Option<[f64; 3]> {
    for k in 0..3 {
        let mut piv = k;
        for r in (k + 1)..3 {
            if a[r][k].abs() > a[piv][k].abs() {
                piv = r;
            }
        }
        if a[piv][k].abs() < 1e-12 {
            return None;
        }
        a.swap(k, piv);
        b.swap(k, piv);
        for r in (k + 1)..3 {
            let f = a[r][k] / a[k][k];
            for c in k..3 {
                a[r][c] -= f * a[k][c];
            }
            b[r] -= f * b[k];
        }
    }
    let mut x = [0.0_f64; 3];
    for k in (0..3).rev() {
        let mut s = b[k];
        for c in (k + 1)..3 {
            s -= a[k][c] * x[c];
        }
        x[k] = s / a[k][k];
    }
    Some(x)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::bvh_undercut::append_box_tris;

    #[test]
    fn thin_brick_reproduces_pure_bending_without_spurious_transverse_shear() {
        let d=isotropic_d_matrix(1000.,0.);
        let dims=crate::hex_grid::warpage_dimensions([160.,80.,4.]);
        assert_eq!(dims,[16,8,4]);
        assert_eq!(crate::hex_grid::warpage_dimensions([4.,160.,80.]),[4,16,8]);
        // u_x = -x*z and u_z = x²/2. For a rectangular brick with
        // Poisson's ratio zero, only epsilon_x = -z contributes energy.
        let mut u=[0.;24];
        for (i,x) in [-5.,5.,5.,-5.,-5.,5.,5.,-5.].into_iter().enumerate() {
            u[3*i]=-x*if i<4 {-0.5} else {0.5};
            u[3*i+2]=0.5*x*x;
        }
        let energy=|enhanced| {
            let (k,_,_)=brick(10.,2.,1.,&d,enhanced);
            k.iter().enumerate().map(|(i,row)|u[i]*row.iter().zip(u).map(|(k,x)|k*x).sum::<f64>()).sum::<f64>()*0.5
        };
        let exact=0.5*1000.*10.*2./12.;
        assert!((energy(true)-exact).abs()<1e-8);
        assert!(energy(false)>exact*10.);
    }

    #[test]
    fn rigid_rotation_translation_and_strain_are_separable(){
        let nodes=[[10.,5.,1.],[10.,7.,2.],[13.,5.,2.],[13.,7.,1.]];
        let mut raw=Vec::new();
        for [x,y,z] in nodes{
            raw.extend([0.21-0.002*y+0.003*(x-11.5),-0.1+0.002*x,0.04+0.*z]);
        }
        let d=remove_rigid_motion(&nodes,&raw).unwrap();
        for (p,r) in nodes.iter().zip(d){
            assert!((r[0]-0.003*(p[0]-11.5)).abs()<1e-12);
            assert!(r[1].abs()+r[2].abs()<1e-12);
        }
    }
    #[test]
    fn both_hex8_solutions_converge_and_separate_peak_motion_from_flatness() {
        let mut tris = Vec::new();
        // Thin-walled 160 x 80 x 4 mm bracket prone to cooling/fiber warpage
        append_box_tris(&mut tris, [0.0, 0.0, 0.0], [160.0, 80.0, 4.0]);
        let mesh = TriMeshMm::from_tris(tris).unwrap();

        let tmp = std::env::temp_dir().join(format!("solid_warpage_test_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&tmp);

        let req_conf = WarpageFeaRequest {
            mesh_path: Path::new("bracket.stl"),
            part_id: "bracket_a",
            material_id: Some("pa66_gf30"),
            cooling_layout: "conformal",
            tolerance_mm: Some(0.50),
            export_calculix_inp: true,
            out_dir: Some(&tmp),
        };
        let rep_conf = simulate_warpage_fea_mesh(&mesh, "bracket.stl", &req_conf, 0).unwrap();

        let req_str = WarpageFeaRequest {
            mesh_path: Path::new("bracket.stl"),
            part_id: "bracket_a",
            material_id: Some("pa66_gf30"),
            cooling_layout: "straight",
            tolerance_mm: Some(0.50),
            export_calculix_inp: false,
            out_dir: None,
        };
        let rep_str = simulate_warpage_fea_mesh(&mesh, "bracket.stl", &req_str, 0).unwrap();

        assert!(rep_conf.complete());
        assert_eq!(rep_conf.hex_element_count, 16*8*4);
        assert!(rep_conf.dof_count >= 81);
        assert!(rep_conf.pcg_residual < 1e-5, "PCG residual={}", rep_conf.pcg_residual);
        assert!(rep_conf.max_warpage_mm > 0.005);
        // The same glass-filled plate can get flatter with slightly more
        // in-plane motion. A faster cycle does not bound total displacement.
        assert!(rep_conf.flatness_error_mm<rep_str.flatness_error_mm);
        assert_ne!(rep_conf.max_warpage_mm,rep_str.max_warpage_mm);
        for r in [&rep_conf,&rep_str]{
            assert!(r.pcg_residual<1e-5);
            let t=r.thermal.as_ref().unwrap();
            assert!(t.relative_energy_error<1e-8);
            assert!((t.volume_mm3-160.*80.*4.).abs()<1e-5);
            // Bulk shrink is compensated. A uniform orthotropic plate has
            // this centre-to-end dimensional change along the flow axis.
            let nominal=80.*(r.shrink_trans_pct-r.shrink_flow_pct).abs()/150.;
            assert!((r.max_warpage_mm-nominal).abs()<nominal*0.15);
            assert!(r.displacement_field.as_ref().unwrap().valid());
        }
        // Isotropic ABS on this same geometry improves both measures.
        let mut other=req_str.clone();
        other.material_id=Some("abs_pa757");
        let baseline=simulate_warpage_fea_mesh(&mesh,"bracket.stl",&other,0).unwrap();
        other.cooling_layout="conformal";
        let improved=simulate_warpage_fea_mesh(&mesh,"bracket.stl",&other,0).unwrap();
        assert!(improved.max_warpage_mm<baseline.max_warpage_mm);
        assert!(improved.flatness_error_mm<baseline.flatness_error_mm);
        assert!(!rep_conf.warpage_5x_samples.is_empty());

        let inp = PathBuf::from(rep_conf.calculix_inp_path.as_ref().unwrap());
        assert!(inp.is_file());
        let txt = std::fs::read_to_string(&inp).unwrap();
        assert!(txt.contains("*ELEMENT, TYPE=C3D8I,"));
        assert!(txt.contains("*END STEP"));
        assert!(txt.contains("*CLOAD"));
        assert!(rep_conf.displacement_field.as_ref().unwrap().valid());
        if std::env::var_os("SOLID_CCX").is_some(){
            let proof=rep_conf.calculix_comparison.as_ref().unwrap();
            assert_eq!(proof.nodes_checked,rep_conf.node_count);
            assert!(proof.max_vector_error_mm<=proof.comparison_limit_mm);
            assert_eq!(proof.input_sha256,solid_ingest::sha256_file(&inp).unwrap().1);
            assert!(inp.with_extension("dat").is_file());
        }

        let _ = std::fs::remove_dir_all(&tmp);
    }
}
