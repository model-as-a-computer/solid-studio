//! Packing estimates and transient polymer cooling in a voxelised part.
//! The optional OpenFOAM dictionaries are inputs for external case preparation.

use crate::bvh_undercut::{load_tri_mesh_mm, sample_wall_thickness_bvh, MeshBvh, TriMeshMm};
use crate::materials_db::{cross_wlf_eta_50, resolve_mold_grade, tait_specific_vol_50};
use crate::volume_cooling::Grid;
use crate::charging::{Charge,PointLoad,Projection};
use crate::surface_fill::{Solution,Surface};
use solid_domain::coolant::{self, WaterCircuit};
use solid_domain::mold_inputs::{MoldInputs,ThermalStart};
use solid_domain::{
    CoolingChannelLoop, CoolingChannelPoint, CoolingStrategySummary, MaterialEntry50,
    PackingCoolingReport,
};
use std::path::{Path, PathBuf};


#[derive(Debug, Clone)]
pub struct PackingCoolingRequest<'a> {
    pub mesh_path: &'a Path,
    pub mold_inputs: MoldInputs,
    pub part_id: &'a str,
    pub material_id: Option<&'a str>,
    pub packing_pressure_mpa: Option<f64>,
    pub coolant_inlet_c: Option<f64>,
    pub coolant_flow_lpm: Option<f64>,
    pub batch_qty: u32,
    pub write_openfoam_case: bool,
    pub run_openfoam: bool,
    pub out_dir: Option<&'a Path>,
}

fn round2(v: f64) -> f64 {
    (v * 100.0).round() / 100.0
}

fn round3(v: f64) -> f64 {
    (v * 1000.0).round() / 1000.0
}

/// Tool 47 entry point: load any mesh and solve packing, sink marks, and conformal vs straight cooling.
#[allow(clippy::disallowed_types, clippy::disallowed_methods)]
pub fn simulate_packing_and_cooling(
    req: &PackingCoolingRequest<'_>,
) -> Result<PackingCoolingReport, String> {
    let t0 = std::time::Instant::now();
    let mesh = load_tri_mesh_mm(req.mesh_path)?;
    simulate_packing_and_cooling_mesh(
        &mesh,
        &req.mesh_path.display().to_string(),
        req,
        t0.elapsed().as_millis() as u64,
    )
}

/// Pure-Rust core solver on an in-memory `TriMeshMm`.
#[allow(clippy::disallowed_types, clippy::disallowed_methods)]
pub fn simulate_packing_and_cooling_mesh(
    mesh: &TriMeshMm,
    mesh_path_label: &str,
    req: &PackingCoolingRequest<'_>,
    load_elapsed_ms: u64,
) -> Result<PackingCoolingReport, String> {
    Ok(solve_cooling(mesh,mesh_path_label,req,load_elapsed_ms)?.0)
}

pub(super) struct Fields{
    pub fill:Vec<f64>,
    pub load:Vec<Option<PointLoad>>,
    pub straight:Vec<Option<f64>>,
    pub conformal:Vec<Option<f64>>,
}

pub(super) fn solve_cooling(mesh:&TriMeshMm,mesh_path_label:&str,req:&PackingCoolingRequest<'_>,
    load_elapsed_ms:u64)->Result<(PackingCoolingReport,Fields),String>{
    let input=&req.mold_inputs;
    let solved=if let Some(feed)=&input.feed{
        let surface=Surface::new(mesh.tris.iter().map(|t|t.map(|p|p.map(|v|v as f32))).collect())?;
        if feed.mesh_sha256!=surface.mesh_sha256{return Err("Gate positions belong to a different mesh".into())}
        let grade=resolve_mold_grade(req.material_id)?;
        let sol=surface.solve(&grade.material_id,input.cavities,feed.candidate,&feed.gates)?;
        Some((surface,sol))
    }else{None};
    solve_bound(mesh,mesh_path_label,req,load_elapsed_ms,solved.as_ref().map(|(s,v)|(s,v)))
}

pub(super) fn solve_bound(mesh:&TriMeshMm,mesh_path_label:&str,req:&PackingCoolingRequest<'_>,
    load_elapsed_ms:u64,bound:Option<(&Surface,&Solution)>)->Result<(PackingCoolingReport,Fields),String>{
    let input=&req.mold_inputs;
    if !input.valid() || input.feed.is_some()!=bound.is_some(){return Err("Invalid cavity or gate settings".into())}
    if req.run_openfoam{
        return Err("Native OpenFOAM CHT execution is unavailable. Use write_openfoam_case for a mesh and dictionary template or run the built-in estimate.".into())
    }
    let t_solve = std::time::Instant::now();
    let mat = resolve_mold_grade(req.material_id)?;
    let bvh = MeshBvh::build(mesh);

    let (wall_min_mm, wall_mean_mm, wall_max_mm, thick_spots) =
        sample_wall_thickness_bvh(mesh, &bvh);

    if wall_min_mm<=0. || thick_spots.is_empty(){return Err("Insufficient opposing wall measurements for thermal analysis".into());}
    let p_pack_mpa = req.packing_pressure_mpa.unwrap_or(coolant::DEFAULT_PACKING_MPA);
    let t_inlet_c = req.coolant_inlet_c.unwrap_or(coolant::DEFAULT_INLET_C);
    let flow_lpm = req.coolant_flow_lpm.unwrap_or(coolant::DEFAULT_FLOW_LPM);
    let batch_qty = req.batch_qty;
    if !(15.0..=160.0).contains(&p_pack_mpa){return Err("Packing pressure must be in 15..160 MPa".into())}
    if !(8.0..=90.0).contains(&t_inlet_c){return Err("Coolant inlet must be in 8..90 C".into())}
    if !(1.0..=30.0).contains(&flow_lpm){return Err("Coolant flow must be in 1..30 L/min".into())}
    if !(1..=1_000_000).contains(&batch_qty){return Err("Invalid batch quantity".into())}

    // 1. Thermal diffusivity alpha = k / (rho * cp) [m^2/s]
    let rho_kg_m3 = mat.density_g_cm3 * 1000.0;
    let alpha_m2_s = (mat.k_w_mk / (rho_kg_m3 * mat.cp_j_kgk)).clamp(4.0e-8, 8.0e-5);

    // The last feeding gate to freeze bounds the hold time. Keep
    // unlocated-gate assumptions explicit for standalone cooling studies.
    let span=mesh.span_mm();
    let (gate_diameter_mm,travel_mm,fill_time_s,h_mean_mm,press_rate_cny_hr,projection)=
        if let (Some((surface,sol)),Some(feed))=(bound,&input.feed){
            let m=&sol.metrics;
            if m.material_id!=mat.material_id || surface.mesh_sha256!=feed.mesh_sha256 ||
                m.cavities!=input.cavities || m.candidate!=feed.candidate {
                return Err("Fill conditions differ from the cooled component".into())
            }
            let diameter=feed.gates.iter().map(|v|v.diameter_mm as f64).fold(0.,f64::max);
            (diameter,m.travel_mm,m.arrival_max_s,surface.thickness_mm,
                m.press_cny_hr,Some(Projection::new(surface,sol,&feed.gates)))
        }else{
            let travel=(0.70*mesh.max_span_mm()).clamp(20.,650.);
            let projected=(span[0]*span[1]/100.).max(12.);
            ((wall_mean_mm*0.72).clamp(0.65,4.),travel,round2((0.65+travel*0.0042).clamp(0.7,5.5)),
                wall_mean_mm,(95.+projected*0.12*input.cavities as f64).clamp(95.,320.),None)
        };
    let h_gate_m=gate_diameter_mm*1e-3;
    let t_freeze_c = mat.eject_temp_c + 0.30 * (mat.melt_temp_c - mat.eject_temp_c).max(15.0);
    let temp_ratio_gate = ((mat.melt_temp_c - mat.mold_temp_c).max(20.0)
        / (t_freeze_c - mat.mold_temp_c).max(8.0))
        .max(1.15);
    let gate_freeze_time_s = round2(
        ((h_gate_m * h_gate_m) / (std::f64::consts::PI.powi(2) * alpha_m2_s)
            * ((4.0 / std::f64::consts::PI) * temp_ratio_gate).ln())
        .max(0.01),
    );

    // 2. Packing pressure drop along cavity flow length via Cross-WLF rheology
    let flow_len_m=travel_mm*1e-3;
    let h_mean_m=h_mean_mm*1e-3;
    let eta_pack = cross_wlf_eta_50(&mat, mat.melt_temp_c - 12.0, 120.0);
    let q_pack_vel = 0.015_f64; // slow packing compensation melt velocity (m/s)
    let dp_pa = 12.0 * eta_pack * flow_len_m * q_pack_vel / (h_mean_m * h_mean_m);
    let packing_pressure_drop_mpa = round2((dp_pa / 1e6).clamp(2.5, p_pack_mpa * 0.68));
    let grid=Grid::new(mesh,&mat)?;
    let charge=grid.charge(ThermalStart{mold_inputs:input.clone(),gate_diameter_mm,travel_mm,fill_time_s,
        initial_temperature_c:[0.;3],packing_mpa:[0.;3]},mat.melt_temp_c,p_pack_mpa,
        packing_pressure_drop_mpa,projection)?;
    let eff_pack_pa=charge.start.packing_mpa[1]*1e6;

    // 3. Volumetric shrinkage via 2-Domain Tait PVT + material anisotropic baseline
    let v_melt_pack = tait_specific_vol_50(&mat, mat.eject_temp_c + 22.0, eff_pack_pa);
    let v_solid_amb = tait_specific_vol_50(&mat, 25.0, 101_325.0);
    let pvt_vol_pct = (((v_melt_pack - v_solid_amb) / v_melt_pack) * 100.0).clamp(0.4, 8.5);
    let lin_vol_pct = (mat.shrink_flow_pct + 2.0 * mat.shrink_trans_pct).max(0.2);
    let volumetric_shrinkage_pct = round2(0.55 * pvt_vol_pct + 0.45 * lin_vol_pct);

    // Both channel paths see the same occupied cells and initial melt.
    let open_close_s = round2((3.5 + 0.006 * mesh.max_span_mm()).clamp(3.8, 9.0));
    let run=|layout:&str|solve_cooling_strategy(mesh,&bvh,&grid,&mat,layout,wall_max_mm,
        t_inlet_c,flow_lpm,fill_time_s,gate_freeze_time_s,open_close_s,t_freeze_c,&charge);
    let (conformal,c)=run("conformal")?;
    let (straight,s)=run("straight")?;
    let sink_mark_spots=conformal.sink_mark_spots.clone();
    let max_sink_mark_mm=sink_mark_spots.first().ok_or("Missing hot-core screening data")?.sink_depth_mm;
    let sink_mark_pass=max_sink_mark_mm<=0.08;
    let fields=Fields{fill:grid.mechanical_fill(),conformal:c,straight:s,load:charge.parent};
    let cycle_time_saved_s = round2(straight.total_cycle_s - conformal.total_cycle_s);
    let cycle_reduction_pct = if straight.total_cycle_s > 0.1 {
        round2(100.0 * cycle_time_saved_s / straight.total_cycle_s)
    } else {
        0.0
    };

    // One cycle makes one part per cavity.
    let unit_cost_savings_cny=cycle_time_saved_s*press_rate_cny_hr/(3600.*input.cavities as f64);
    let batch_cost_savings_cny = round2(unit_cost_savings_cny * batch_qty as f64);
    let mut openfoam_cht_case_dir: Option<String> = None;
    let openfoam_native_ran = false;
    let solver_backend = "rust_fvm_3d_tool_paths".to_string();
    let mut provenance = "Single-cycle estimate. Occupied polymer cells with explicit diffusion, lumped tool paths and a series water circuit. Nominal interface conductance 2000 W/m²K. Packing uses a section model. Sink screening divides the unfeedable hot-core PVT volume loss between two constrained skins. Voids and lateral relaxation are omitted. No three-region CFD solve.".to_string();
    provenance.push_str(if bound.is_some(){
        " End-of-fill estimate from the nearest geodesic front temperature and normalized cavity pressure. Hold extends to the largest gate freeze estimate. Flow tangent is a proxy for orientation."
    }else{
        " No gate selected. Uniform melt, assumed gate 72% of mean wall (0.65 to 4 mm), lengthwise packing."
    });

    if req.write_openfoam_case {
        let base_dir = req
            .out_dir
            .map(PathBuf::from)
            .unwrap_or_else(|| solid_domain::resolve_solidworks_home().join("out/moldflow_3d"));
        let case_dir=crate::case_directory(&base_dir,"cht-template")?;
        write_cht_multi_region_case(&case_dir,&mat,t_inlet_c,&conformal)?;
        write_template_mesh(&case_dir,mesh,req,&mat,&straight,&conformal)?;
        openfoam_cht_case_dir=Some(case_dir.display().to_string());
        provenance.push_str(" Exported mesh and dictionary templates require meshing and boundary conditions.");
    }

    Ok((PackingCoolingReport {
        batch_qty,coolant_flow_lpm:flow_lpm,fill_time_s,open_close_s,
        part_id: req.part_id.to_string(),
        mesh_path: mesh_path_label.to_string(),
        material_id: mat.material_id,
        material_name_zh: mat.display_name_zh,
        solver_backend,
        provenance: format!("{} · {}",provenance,mat.summary_zh),
        solve_time_ms: load_elapsed_ms + t_solve.elapsed().as_millis() as u64,
        wall_min_mm,
        wall_mean_mm,
        wall_max_mm,
        gate_freeze_time_s,
        packing_pressure_mpa: p_pack_mpa,
        packing_pressure_drop_mpa,
        volumetric_shrinkage_pct,
        max_sink_mark_mm,
        sink_layout:"conformal".into(),freeze_temperature_c:t_freeze_c,
        sink_mark_pass,
        sink_mark_spots,
        conformal,
        straight,
        cycle_time_saved_s,
        cycle_reduction_pct,
        unit_cost_savings_cny,
        batch_cost_savings_cny,
        openfoam_cht_case_dir,
        openfoam_native_ran,
    },fields))
}

#[allow(clippy::too_many_arguments)]
fn solve_cooling_strategy(
    mesh: &TriMeshMm,
    bvh: &MeshBvh<'_>,
    grid:&Grid,
    mat: &MaterialEntry50,
    layout: &str,
    wall_max_mm: f64,
    t_inlet_c: f64,
    flow_lpm: f64,
    fill_time_s: f64,
    gate_freeze_time_s: f64,
    open_close_s: f64,
    freeze_c:f64,
    charge:&Charge,
) -> Result<(CoolingStrategySummary,Vec<Option<f64>>),String> {
    let is_conformal = layout == "conformal";
    let water = WaterCircuit::new(layout, flow_lpm).ok_or("Unknown water circuit or invalid flow")?;
    let mut channels = build_cooling_channel_loops(mesh, bvh, grid, is_conformal, water.diameter_mm as f32);
    let thermal = grid.solve(mat, &mut channels, t_inlet_c, water.film_w_m2_k,
        water.capacity_rate_w_k, gate_freeze_time_s, charge)?;
    let cooling_time_s=round2(thermal.time_s);
    let coolant_outlet_c=round3(channels.last().and_then(|c|c.points.last()).ok_or("No coolant outlet")?.temp_c as f64);
    let (sink_mark_spots,hot_core_pct_at_gate_freeze)=grid.sink_spots(&thermal,mat,freeze_c,charge);
    Ok((CoolingStrategySummary {
        sink_mark_spots,hot_core_pct_at_gate_freeze,
        thermal:Some(thermal.balance),
        after_pack_s:round2(cooling_time_s-gate_freeze_time_s),
        center_temperature_c:thermal.peak_c,
        ejection_temperature_c:mat.eject_temp_c,
        section_mm:wall_max_mm,
        layout:layout.to_string(),
        cooling_time_s,
        total_cycle_s:fill_time_s+cooling_time_s+open_close_s,
        mold_wall_max_c:round2(thermal.wall_peak_c),
        mold_wall_delta_c:round2(thermal.wall_delta_c),
        coolant_inlet_c:t_inlet_c,
        coolant_outlet_c,
        coolant_reynolds: round2(water.reynolds),
        turbulent_flow: water.turbulent,
        channels,
    },thermal.temperatures))
}

pub(super) fn routes(mesh:&TriMeshMm,bvh:&MeshBvh<'_>,mat:&MaterialEntry50,layout:&str)->Result<Vec<CoolingChannelLoop>,String>{
    let grid=Grid::new(mesh,mat)?;
    let water = WaterCircuit::new(layout, coolant::DEFAULT_FLOW_LPM).ok_or("Unknown cooling layout")?;
    Ok(build_cooling_channel_loops(mesh, bvh, &grid, layout == "conformal", water.diameter_mm as f32))
}

/// Candidate centre lines. Water temperatures are assigned during the solve.
fn build_cooling_channel_loops(
    mesh:&TriMeshMm,bvh:&MeshBvh<'_>,grid:&Grid,conformal:bool,dia_mm:f32
)->Vec<CoolingChannelLoop>{
    let bmin = mesh.bbox_min;
    let bmax = mesh.bbox_max;
    let span = mesh.span_mm();
    let standoff = if conformal { 8.5 } else { 16.0 };
    // Reserve corridors for the standard 4, 6 or 8 mm pins, including
    // two 0.2 mm radial margins. A narrower mold may have fewer runs.
    let corridor=8.4;
    let n_rows=(((span[1]-corridor)/(dia_mm as f64+corridor)).floor()as usize).clamp(1,3);
    let gap=(span[1]-n_rows as f64*dia_mm as f64)/(n_rows+1)as f64;
    let n_cols = 6usize;

    let mut loops = Vec::with_capacity(2);
    for (loop_idx, (region, is_upper)) in [("cavity_upper", true), ("core_lower", false)]
        .iter()
        .enumerate()
    {
        let mut raw_pts: Vec<[f64; 3]> = Vec::with_capacity(n_rows * n_cols);
        for row in 0..n_rows {
            // Center each path in its thermal tributary area when there
            // is room. Otherwise share the available free width equally.
            let pitch=span[1]/n_rows as f64;
            let y=bmin[1]+if 0.5*(pitch-dia_mm as f64)>=corridor{
                pitch*(row as f64+0.5)
            }else{(row+1)as f64*gap+(row as f64+0.5)*dia_mm as f64};
            for col_i in 0..n_cols {
                // Serpentine path (alternating X direction per row)
                let col = if row % 2 == 0 { col_i } else { n_cols - 1 - col_i };
                let frac_x = 0.08 + 0.84 * (col as f64 / (n_cols - 1) as f64);
                let x = bmin[0] + frac_x * span[0];
                let z = if conformal {
                    if *is_upper {
                        let ray_o = [x, y, bmax[2] + 50.0];
                        match bvh.ray_closest_hit(ray_o, [0.0, 0.0, -1.0], 0.1, span[2] + 100.0, usize::MAX) {
                            Some((t, _)) => (ray_o[2] - t) + standoff,
                            None => bmax[2] + standoff,
                        }
                    } else {
                        let ray_o = [x, y, bmin[2] - 50.0];
                        match bvh.ray_closest_hit(ray_o, [0.0, 0.0, 1.0], 0.1, span[2] + 100.0, usize::MAX) {
                            Some((t, _)) => (ray_o[2] + t) - standoff,
                            None => bmin[2] - standoff,
                        }
                    }
                } else if *is_upper {
                    bmax[2] + standoff
                } else {
                    bmin[2] - standoff
                };
                raw_pts.push([x, y, z]);
            }
        }

        if conformal{grid.clear_path(mesh,&mut raw_pts,*is_upper,dia_mm as f64*0.5,standoff);}
        let points = raw_pts.into_iter().map(|p|CoolingChannelPoint{
            pos_mm:p.map(|x|x as f32),temp_c:0.,
        }).collect();

        loops.push(CoolingChannelLoop {
            loop_id: loop_idx + 1,
            region: (*region).to_string(),
            diameter_mm: dia_mm,
            points,
        });
    }
    loops
}

/// Emit geometry in SI units and preserve the exact study settings.
fn write_template_mesh(dir:&Path,mesh:&TriMeshMm,req:&PackingCoolingRequest<'_>,mat:&MaterialEntry50,
    straight:&CoolingStrategySummary,conformal:&CoolingStrategySummary)->Result<(),String>{
    use std::io::Write;
    let path=dir.join("constant/triSurface/part.stl");
    let write=||->std::io::Result<()>{
        std::fs::create_dir_all(path.parent().unwrap())?;
        let mut out=std::io::BufWriter::new(std::fs::File::create_new(&path)?);
        let mut header=[0;80];
        header[..12].copy_from_slice(b"SI in metres");
        out.write_all(&header)?;
        out.write_all(&(mesh.tris.len()as u32).to_le_bytes())?;
        for (tri,n) in mesh.tris.iter().zip(&mesh.normals){
            for &x in n{out.write_all(&(x as f32).to_le_bytes())?}
            for &x in tri.iter().flatten(){out.write_all(&((x*1e-3)as f32).to_le_bytes())?}
            out.write_all(&[0;2])?;
        }
        out.flush()
    };
    write().map_err(|e|e.to_string())?;
    let hash=solid_ingest::sha256_file(&path).map_err(|e|e.to_string())?.1;
    let metadata=serde_json::json!({
        "status":"template_only","executed":false,
        "remaining":["mesh the polymer, mold and water volumes","define interface and inlet/outlet conditions","complete transport and numerical dictionaries","validate the mesh and solve"],
        "part_id":req.part_id,"mesh":"constant/triSurface/part.stl","units":"m","mesh_sha256":hash,
        "triangles":mesh.tris.len(),"material":mat,"packing_pressure_mpa":req.packing_pressure_mpa.unwrap_or(65.),
        "coolant_flow_lpm":req.coolant_flow_lpm.unwrap_or(coolant::DEFAULT_FLOW_LPM),"batch_qty":req.batch_qty,
        "estimates":[straight,conformal]
    });
    let bytes=serde_json::to_vec_pretty(&metadata).map_err(|e|e.to_string())?;
    std::fs::write(dir.join("template.json"),bytes).map_err(|e|e.to_string())
}

/// Partial dictionaries, not a runnable three-region case.
fn write_cht_multi_region_case(
    case_dir: &Path,
    mat: &MaterialEntry50,
    t_inlet_c: f64,
    conformal: &CoolingStrategySummary,
) -> Result<(), String> {
    for rel in [
        "system",
        "constant/coolant",
        "constant/mold",
        "constant/part",
        "0/coolant",
        "0/mold",
        "0/part",
    ] {
        std::fs::create_dir_all(case_dir.join(rel))
            .map_err(|e| format!("Failed creating {}: {}", rel, e))?;
    }

    let write_f = |rel: &str, body: String| -> Result<(), String> {
        let p = case_dir.join(rel);
        std::fs::write(&p, body).map_err(|e| format!("Failed writing {}: {}", p.display(), e))
    };

    write_f(
        "system/controlDict",
        format!(
            r#"FoamFile
{{
    version     2.0;
    format      ascii;
    class       dictionary;
    object      controlDict;
}}
application     chtMultiRegionFoam;
startFrom       startTime;
startTime       0;
stopAt          endTime;
endTime         {:.2};
deltaT          0.05;
writeControl    runTime;
writeInterval   2.0;
"#,
            conformal.cooling_time_s
        ),
    )?;

    write_f(
        "constant/regionProperties",
        r#"FoamFile
{
    version     2.0;
    format      ascii;
    class       dictionary;
    object      regionProperties;
}
regions
(
    fluid       (coolant)
    solid       (mold part)
);
"#
        .to_string(),
    )?;

    write_f(
        "constant/part/thermophysicalProperties",
        format!(
            r#"FoamFile
{{
    version     2.0;
    format      ascii;
    class       dictionary;
    object      thermophysicalProperties;
}}
// Material: {} ({})
thermoType
{{
    type            heSolidThermo;
    mixture         pureMixture;
    transport       constIso;
    thermo          hConst;
    equationOfState rhoConst;
    specie          specie;
    energy          sensibleEnthalpy;
}}
mixture
{{
    specie          {{ molWeight 100; }}
    transport       {{ kappa {:.4}; }}
    thermodynamics  {{ Cp {:.1}; Hf 0; }}
    equationOfState {{ rho {:.1}; }}
}}
"#,
            mat.material_id,
            mat.grade_code,
            mat.k_w_mk,
            mat.cp_j_kgk,
            mat.density_g_cm3 * 1000.0
        ),
    )?;

    let metal=conformal.thermal.as_ref().ok_or("Missing tool material")?.start.mold_inputs.tool;
    let [k,rho,cp]=metal.thermal();
    let (name,mass)=match metal{
        solid_domain::mold_inputs::ToolMetal::Alu7075=>("7075 Al","26.98"),
        solid_domain::mold_inputs::ToolMetal::P20=>("P20","55.85"),
        solid_domain::mold_inputs::ToolMetal::Steel718H=>("718H","55.85")
    };
    write_f(
        "constant/mold/thermophysicalProperties",
        r#"FoamFile
{
    version     2.0;
    format      ascii;
    class       dictionary;
    object      thermophysicalProperties;
}
// TOOL_METAL
thermoType
{
    type            heSolidThermo;
    mixture         pureMixture;
    transport       constIso;
    thermo          hConst;
    equationOfState rhoConst;
    specie          specie;
    energy          sensibleEnthalpy;
}
mixture
{
    specie          { molWeight MOLAR_MASS; }
    transport       { kappa CONDUCTIVITY; }
    thermodynamics  { Cp HEAT_CAPACITY; Hf 0; }
    equationOfState { rho DENSITY; }
}
"#
        .replace("TOOL_METAL",name).replace("MOLAR_MASS",mass)
        .replace("CONDUCTIVITY",&k.to_string()).replace("HEAT_CAPACITY",&cp.to_string())
        .replace("DENSITY",&rho.to_string()),
    )?;

    write_f(
        "0/part/T",
        format!(
            "FoamFile {{ version 2.0; format ascii; class volScalarField; object T; }}\ndimensions [0 0 0 1 0 0 0];\ninternalField uniform {:.2};\n",
            mat.melt_temp_c + 273.15
        ),
    )?;
    write_f(
        "0/mold/T",
        format!(
            "FoamFile {{ version 2.0; format ascii; class volScalarField; object T; }}\ndimensions [0 0 0 1 0 0 0];\ninternalField uniform {:.2};\n",
            mat.mold_temp_c + 273.15
        ),
    )?;
    write_f(
        "0/coolant/T",
        format!(
            "FoamFile {{ version 2.0; format ascii; class volScalarField; object T; }}\ndimensions [0 0 0 1 0 0 0];\ninternalField uniform {:.2};\n",
            t_inlet_c + 273.15
        ),
    )?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::bvh_undercut::append_box_tris;

    #[test]
    fn physical_gate_drives_both_cycles_press_charge_and_brick_loads(){
        use solid_domain::mold_inputs::{Feed,ToolMetal};
        use crate::warpage_fea::{solve_controlled,WarpageFeaRequest,WarpageControls};
        let mut tris=Vec::new();
        append_box_tris(&mut tris,[1.,0.,1.],[81.,40.,5.]);
        let mesh=TriMeshMm::from_tris(tris).unwrap();
        let surface=Surface::new(mesh.tris.iter().map(|t|t.map(|p|p.map(|v|v as f32))).collect()).unwrap();
        let layout=surface.layout().unwrap();
        let grade="pa66_gf30";
        let feed=Feed{mesh_sha256:surface.mesh_sha256.clone(),candidate:1,gates:layout.gates[1].clone()};
        let mut req=PackingCoolingRequest{mesh_path:Path::new("plate"),part_id:"plate",material_id:Some(grade),
            packing_pressure_mpa:None,coolant_inlet_c:None,coolant_flow_lpm:None,batch_qty:212,
            write_openfoam_case:false,run_openfoam:false,out_dir:None,
            mold_inputs:MoldInputs{cavities:2,tool:ToolMetal::Alu7075,feed:Some(feed.clone())}};
        let m=surface.study(grade,2,1,&feed.gates,ToolMetal::Alu7075,true).unwrap().metrics;
        let report=|r:&PackingCoolingRequest<'_>|simulate_packing_and_cooling_mesh(&mesh,"plate",r,0);
        let first=report(&req).unwrap();
        let c=&first.conformal;
        assert!(first.complete());
        assert_eq!(first.fill_time_s,m.arrival_max_s);
        let prices=m.thermal.unwrap();
        assert_eq!(c.total_cycle_s,prices.conformal.cycle_s);
        assert_eq!(first.straight.total_cycle_s,prices.straight.cycle_s);
        assert!((prices.straight.piece_cny-prices.conformal.piece_cny-first.unit_cost_savings_cny).abs()<1e-6);
        let start=&c.thermal.as_ref().unwrap().start;
        assert_eq!(start.mold_inputs,req.mold_inputs);
        assert!(start.packing_mpa[0]<start.packing_mpa[2]);
        assert!(start.initial_temperature_c[0]<start.initial_temperature_c[2]);
        let warp=|r:&PackingCoolingRequest<'_>|solve_controlled(&mesh,"plate",&WarpageFeaRequest{
            mesh_path:r.mesh_path,part_id:"plate",material_id:r.material_id,cooling_layout:"conformal",
            tolerance_mm:None,export_calculix_inp:false,out_dir:None},0,
            &WarpageControls{mold_inputs:r.mold_inputs.clone(),..Default::default()}).unwrap().0;
        let wa=warp(&req);
        assert!(wa.complete());
        assert_eq!(wa.thermal.as_ref().unwrap().start,*start);
        let f=req.mold_inputs.feed.as_mut().unwrap();
        for g in &mut f.gates {g.diameter_mm*=0.5;}
        let smaller=report(&req).unwrap();
        assert!((smaller.gate_freeze_time_s*4.-first.gate_freeze_time_s).abs()<0.031);
        assert!(smaller.conformal.hot_core_pct_at_gate_freeze>=first.conformal.hot_core_pct_at_gate_freeze);
        let mut other=feed.clone();
        other.candidate=0;
        other.gates=layout.gates[0].clone();
        req.mold_inputs.feed=Some(other);
        let wb=warp(&req);
        assert!((wa.max_warpage_mm-wb.max_warpage_mm).abs()>1e-6);
        assert_ne!(wb.thermal.as_ref().unwrap().start.travel_mm,start.travel_mm);
        req.mold_inputs.feed=Some(feed);
        req.mold_inputs.tool=ToolMetal::P20;
        let steel=report(&req).unwrap();
        assert_ne!(steel.conformal.total_cycle_s,first.conformal.total_cycle_s);
        assert_eq!(steel.fill_time_s,first.fill_time_s);
        req.mold_inputs.feed.as_mut().unwrap().mesh_sha256="0".repeat(64);
        assert!(report(&req).is_err());
        req.mold_inputs.feed.as_mut().unwrap().mesh_sha256=surface.mesh_sha256.clone();
        req.mold_inputs.feed.as_mut().unwrap().gates[0].point_mm=[900.;3];
        assert!(report(&req).is_err());
    }

    #[test]
    fn coolant_receipts_reject_discontinuities_and_inconsistent_water_energy() {
        let mut tris = Vec::new();
        append_box_tris(&mut tris, [0.; 3], [90., 60., 4.]);
        let mesh = TriMeshMm::from_tris(tris).unwrap();
        let req = PackingCoolingRequest {
            mesh_path: Path::new("plate.stl"), mold_inputs: Default::default(), part_id: "plate",
            material_id: Some("pc_abs"), packing_pressure_mpa: Some(62.),
            coolant_inlet_c: Some(23.45678), coolant_flow_lpm: Some(1.),
            batch_qty: 100, write_openfoam_case: false, run_openfoam: false, out_dir: None,
        };
        let report = simulate_packing_and_cooling_mesh(&mesh, "plate", &req, 0).unwrap();
        assert!(report.complete());
        assert!(!report.straight.turbulent_flow);
        assert!(!report.conformal.turbulent_flow);
        let reject = |edit: fn(&mut PackingCoolingReport)| {
            let mut altered = report.clone();
            edit(&mut altered);
            assert!(!altered.complete());
        };
        reject(|r| r.conformal.coolant_inlet_c += 1.);
        reject(|r| r.straight.coolant_outlet_c += 1.);
        reject(|r| r.coolant_flow_lpm = 2.);
        reject(|r| r.straight.turbulent_flow = true);
        reject(|r| r.conformal.channels[1].diameter_mm = 8.);
        reject(|r| r.straight.channels[1].points[0].temp_c += 1.);
        reject(|r| r.conformal.channels.swap(0, 1));
        // A forged but internally matching endpoint and summary must still
        // disagree with the water heat integral of the actual solution.
        reject(|r| {
            let last = r.straight.channels[1].points.last_mut().unwrap();
            last.temp_c += 1.;
            r.straight.coolant_outlet_c = round3(last.temp_c as f64);
        });
        reject(|r| {
            let t = r.conformal.thermal.as_mut().unwrap();
            t.heat_from_tool_j += 100.;
            t.heat_to_water_j += 100.;
            assert!(t.valid());
        });
    }

    #[test]
    fn packing_cooling_conformal_beats_straight_and_exports_cht_case() {
        let mut tris = Vec::new();
        // 140 x 90 x 3.2 mm plate with thick 7 mm boss
        append_box_tris(&mut tris, [0.0, 0.0, 0.0], [140.0, 90.0, 3.2]);
        append_box_tris(&mut tris, [55.0, 35.0, 3.2], [75.0, 55.0, 10.2]);
        let mesh = TriMeshMm::from_tris(tris).unwrap();
        let tmp = std::env::temp_dir().join(format!("solid_cht_test_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&tmp);

        let req = PackingCoolingRequest {
            mesh_path: Path::new("synthetic_housing.stl"),
            mold_inputs:Default::default(),
            part_id: "test_housing",
            material_id: Some("pc_abs"),
            packing_pressure_mpa: Some(68.0),
            coolant_inlet_c: Some(22.0),
            coolant_flow_lpm: Some(6.5),
            batch_qty: 1000,
            write_openfoam_case: true,
            run_openfoam: false,
            out_dir: Some(&tmp),
        };
        let rep = simulate_packing_and_cooling_mesh(&mesh, "synthetic_housing.stl", &req, 0).unwrap();

        assert!(rep.conformal.cooling_time_s < rep.straight.cooling_time_s);
        assert!(rep.conformal.mold_wall_delta_c < rep.straight.mold_wall_delta_c);
        assert!(rep.cycle_time_saved_s > 0.5);
        assert!(rep.unit_cost_savings_cny > 0.0);
        assert_eq!(rep.conformal.channels.len(), 2);
        assert_eq!(rep.straight.channels.len(), 2);
        assert!(rep.conformal.coolant_reynolds > 4000.0);
        assert!(rep.conformal.turbulent_flow);
        assert!(rep.conformal.coolant_outlet_c > rep.conformal.coolant_inlet_c);
        assert!(rep.volumetric_shrinkage_pct > 0.5);
        assert!(!rep.sink_mark_spots.is_empty());

        let case_dir = PathBuf::from(rep.openfoam_cht_case_dir.as_ref().unwrap());
        assert!(case_dir.join("system/controlDict").is_file());
        assert!(case_dir.join("constant/regionProperties").is_file());
        assert!(case_dir.join("constant/part/thermophysicalProperties").is_file());
        assert!(!case_dir.join("Allrun").exists());
        assert!(rep.complete() && !rep.openfoam_native_ran);
        let manifest:serde_json::Value=serde_json::from_slice(&std::fs::read(case_dir.join("template.json")).unwrap()).unwrap();
        assert_eq!(manifest["status"],"template_only");
        assert_eq!(manifest["material"]["material_id"],"pc_abs");
        assert_eq!(manifest["units"],"m");
        let path=case_dir.join(manifest["mesh"].as_str().unwrap());
        assert_eq!(solid_ingest::sha256_file(&path).unwrap().1,manifest["mesh_sha256"].as_str().unwrap());
        let scaled=load_tri_mesh_mm(&path).unwrap();
        assert!((scaled.span_mm()[0]-0.14).abs()<1e-6);
        let mut invalid=req.clone();
        invalid.run_openfoam=true;
        assert!(simulate_packing_and_cooling_mesh(&mesh,"test",&invalid,0).is_err());
        invalid.run_openfoam=false;
        invalid.coolant_flow_lpm=Some(0.);
        assert!(simulate_packing_and_cooling_mesh(&mesh,"test",&invalid,0).is_err());
        assert_eq!(std::fs::read_dir(&tmp).unwrap().count(),1);

        let _ = std::fs::remove_dir_all(&tmp);
    }
}
