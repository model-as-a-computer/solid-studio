use crate::EngineSession;
use solid_domain::{
    FeaCompareMaterialsReport, FeaLoadReport, FeaSizeWallAnisotropicReport,
    MaterialLibraryResponse, PackingCoolingReport, UndercutEjectorReport, WarpageFeaReport,
};
use solid_moldflow::bvh_undercut::analyze_undercut_and_ejector;
use solid_moldflow::materials_db::query_material_library;
use solid_moldflow::packing_cooling::{simulate_packing_and_cooling, PackingCoolingRequest};
use solid_moldflow::structural_fea::{
    fea_analyze_load, fea_compare_materials, fea_size_wall_anisotropic, FeaLoadRequest,
    FeaSizeWallAnisotropicRequest,
};
use solid_moldflow::warpage_fea::{simulate_warpage_fea, WarpageFeaRequest};
use std::path::Path;

impl EngineSession {
    /// Tool 46: `mold_material_library` — query/filter/recommend across 50 real engineering materials.
    #[allow(clippy::too_many_arguments)]
    pub fn mold_material_library(
        &self,
        action: &str,
        material_id: Option<&str>,
        category: Option<&str>,
        query: Option<&str>,
        min_yield_mpa: Option<f64>,
        max_cost_cny_kg: Option<f64>,
        process: Option<&str>,
    ) -> Result<MaterialLibraryResponse, String> {
        query_material_library(
            action,
            material_id,
            category,
            query,
            min_yield_mpa,
            max_cost_cny_kg,
            process,
        )
    }

    /// Tool 47: `mold_simulate_packing_cooling` — real packing, sink marks & conformal vs straight cooling.
    #[allow(clippy::too_many_arguments)]
    pub fn mold_simulate_packing_cooling(
        &self,
        mesh_path: Option<&Path>,
        part_id: Option<&str>,
        material_id: Option<&str>,
        packing_pressure_mpa: Option<f64>,
        coolant_inlet_c: Option<f64>,
        coolant_flow_lpm: Option<f64>,
        batch_qty: u32,
        write_openfoam_case: bool,
        run_openfoam: bool,
        out_dir: Option<&Path>,
        mold_inputs: solid_domain::mold_inputs::MoldInputs,
    ) -> Result<PackingCoolingReport, String> {
        let (mp, resolved_pid) = self.resolve_mesh_path_for_tool(mesh_path, part_id)?;
        let pid = resolved_pid.unwrap_or_else(|| "part".to_string());
        simulate_packing_and_cooling(&PackingCoolingRequest {
            mold_inputs,
            mesh_path: &mp,
            part_id: &pid,
            material_id,
            packing_pressure_mpa,
            coolant_inlet_c,
            coolant_flow_lpm,
            batch_qty,
            write_openfoam_case,
            run_openfoam,
            out_dir,
        })
    }

    /// Tool 48: `mold_simulate_warpage_fea` — pure-Rust 3D Hex8 thermo-elastic FEM + Jacobi-PCG warpage solver.
    #[allow(clippy::too_many_arguments)]
    pub fn mold_simulate_warpage_fea(
        &self,
        mesh_path: Option<&Path>,
        part_id: Option<&str>,
        material_id: Option<&str>,
        cooling_layout: &str,
        tolerance_mm: Option<f64>,
        export_calculix_inp: bool,
        out_dir: Option<&Path>,
    ) -> Result<WarpageFeaReport, String> {
        let (mp, resolved_pid) = self.resolve_mesh_path_for_tool(mesh_path, part_id)?;
        let pid = resolved_pid.unwrap_or_else(|| "part".to_string());
        simulate_warpage_fea(&WarpageFeaRequest {
            mesh_path: &mp,
            part_id: &pid,
            material_id,
            cooling_layout,
            tolerance_mm,
            export_calculix_inp,
            out_dir,
        })
    }

    /// Tool 49: `mold_verify_undercut_ejector` — real BVH dual-raycast undercut & ejector whitening stress audit.
    pub fn mold_verify_undercut_ejector(
        &self,
        mesh_path: Option<&Path>,
        part_id: Option<&str>,
        pull_axis: &str,
        material_id: Option<&str>,
        pin_diameter_mm: Option<f64>,
    ) -> Result<UndercutEjectorReport, String> {
        let (mp, resolved_pid) = self.resolve_mesh_path_for_tool(mesh_path, part_id)?;
        let pid = resolved_pid.unwrap_or_else(|| "part".to_string());
        analyze_undercut_and_ejector(&mp, &pid, pull_axis, material_id, pin_diameter_mm)
    }

    /// Tool 52: `fea_analyze_load` — Pure-Rust 3D Hex8 linear elastic structural load FEA.
    #[allow(clippy::too_many_arguments)]
    pub fn fea_analyze_load(
        &self,
        mesh_path: Option<&Path>,
        part_id: Option<&str>,
        material_id: Option<&str>,
        load_n: f64,
        load_axis: &str,
        fixed_end: &str,
        export_calculix_inp: bool,
        out_dir: Option<&Path>,
    ) -> Result<FeaLoadReport, String> {
        let (mp, resolved_pid) = self.resolve_mesh_path_for_tool(mesh_path, part_id)?;
        let pid = resolved_pid.unwrap_or_else(|| "part".to_string());
        fea_analyze_load(&FeaLoadRequest {
            mesh_path: &mp,
            part_id: &pid,
            material_id,
            load_n,
            load_axis,
            fixed_end,
            export_calculix_inp,
            out_dir,
        })
    }

    /// Tool 53: `fea_compare_materials` — Multi-material structural strength-vs-cost comparison.
    #[allow(clippy::too_many_arguments)]
    pub fn fea_compare_materials(
        &self,
        mesh_path: Option<&Path>,
        part_id: Option<&str>,
        materials: Option<&[String]>,
        load_n: f64,
        load_axis: &str,
        fixed_end: &str,
        batch_qty: u32,
        min_fos_req: f64,
    ) -> Result<FeaCompareMaterialsReport, String> {
        let (mp, resolved_pid) = self.resolve_mesh_path_for_tool(mesh_path, part_id)?;
        let pid = resolved_pid.unwrap_or_else(|| "part".to_string());
        fea_compare_materials(
            &mp,
            &pid,
            materials,
            load_n,
            load_axis,
            fixed_end,
            batch_qty,
            min_fos_req,
        )
    }

    /// Tool 60 (`ADR-21`): `fea_size_wall_anisotropic` — Reverse anisotropic & creep wall/rib sizing FEA.
    #[allow(clippy::too_many_arguments)]
    pub fn fea_size_wall_anisotropic(
        &self,
        mesh_path: Option<&Path>,
        part_id: Option<&str>,
        scenario_template: &str,
        load_n: f64,
        target_fos: f64,
        max_deflection_mm: f64,
        fixed_face_hint: Option<&str>,
        load_face_hint: Option<&str>,
        batch_qty: u32,
    ) -> Result<FeaSizeWallAnisotropicReport, String> {
        let (mp, resolved_pid) = self.resolve_mesh_path_for_tool(mesh_path, part_id)?;
        let pid = resolved_pid.unwrap_or_else(|| "part".to_string());
        fea_size_wall_anisotropic(&FeaSizeWallAnisotropicRequest {
            mesh_path: &mp,
            part_id: &pid,
            scenario_template,
            load_n,
            target_fos,
            max_deflection_mm,
            fixed_face_hint,
            load_face_hint,
            batch_qty,
        })
    }
}
