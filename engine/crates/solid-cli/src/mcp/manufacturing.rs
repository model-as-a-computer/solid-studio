use super::*;

// These three tools also accept a mesh without an active Studio project.
// Reject malformed or unused settings before resolving or writing files.
fn mold_inputs(args: &Value) -> Result<solid_domain::mold_inputs::MoldInputs, String> {
    let Some(v) = args.get("mold_inputs") else {
        return Ok(Default::default());
    };
    let m: solid_domain::mold_inputs::MoldInputs =
        serde_json::from_value(v.clone()).map_err(|e| format!("Invalid mold_inputs: {e}"))?;
    if !m.valid() {
        return Err("Invalid gate or cavity setting".into());
    }
    Ok(m)
}

fn check_mold_inputs(args: &Value, additional: &[&str]) -> Result<(), String> {
    for (key, value) in args
        .as_object()
        .ok_or("Expected an object of mold settings")?
    {
        let k = key.as_str();
        if !["mesh_path", "part_id", "material_id"].contains(&k) && !additional.contains(&k) {
            return Err(format!("Unknown mold setting {key}"));
        }
        let valid = match k {
            "mesh_path" | "part_id" | "material_id" | "out_dir" => {
                value.as_str().is_some_and(|v| !v.trim().is_empty())
            }
            "run_openfoam" | "write_openfoam_case" | "export_calculix_inp" | "run_calculix" => {
                value.is_boolean()
            }
            "batch_qty" => value.as_u64().is_some_and(|n| (1..=1_000_000).contains(&n)),
            "cooling_layout" => matches!(value.as_str(), Some("conformal" | "straight")),
            "mold_inputs" => value.is_object(),
            "pull_axis" => matches!(value.as_str(), Some("x" | "y" | "z")),
            _ => value.as_f64().is_some_and(f64::is_finite),
        };
        if !valid {
            return Err(format!("Invalid mold setting {key}"));
        }
    }
    Ok(())
}

#[derive(Deserialize)]
struct MoldAnalyzeDemold<'a> {
    mesh_path: Option<PathBuf>,
    part_id: Option<&'a str>,
    pull_axis: Option<&'a str>,
    batch_qty: Option<u32>,
    mold_steel: Option<&'a str>,
    cavities: Option<u32>,
}
#[derive(Deserialize)]
struct MoldSimulateDfmMorph<'a> {
    mesh_path: Option<PathBuf>,
    part_id: Option<&'a str>,
    step_path: Option<PathBuf>,
    batch_qty: Option<u32>,
    apply_fillet_mm: Option<f64>,
    apply_draft_deg: Option<f64>,
    remove_undercuts: Option<bool>,
    uniform_wall_mm: Option<f64>,
    commit_step: Option<bool>,
    out_dir: Option<PathBuf>,
}
#[derive(Deserialize)]
struct CncAnalyzeToolpath<'a> {
    mesh_path: Option<PathBuf>,
    part_id: Option<&'a str>,
    batch_qty: Option<u32>,
    material: Option<&'a str>,
    cutter_diameter_mm: Option<f64>,
    enlarge_fillet_mm: Option<f64>,
}
#[derive(Deserialize)]
struct SlaAnalyzeOrientation<'a> {
    mesh_path: Option<PathBuf>,
    part_id: Option<&'a str>,
    batch_qty: Option<u32>,
    layer_thickness_mm: Option<f64>,
    wall_thickness_mm: Option<f64>,
    resin_type: Option<&'a str>,
}

impl McpServer {
    pub(super) fn mold_analyze_demold(&mut self, args: &Value) -> Result<Value, ToolError> {
        let MoldAnalyzeDemold {
            mesh_path,
            part_id,
            pull_axis,
            batch_qty,
            mold_steel,
            cavities,
        } = input(args)?;
        let batch_qty = batch_qty.unwrap_or(200);
        let mold_steel = mold_steel.unwrap_or("al7075");
        let cavities = cavities.unwrap_or(1);
        if !(1..=2).contains(&cavities) {
            return Err("Unsupported cavity count".into());
        }
        let rep = self.session.mold_analyze_demold(
            mesh_path.as_deref(),
            part_id,
            pull_axis,
            batch_qty,
            mold_steel,
            cavities,
        )?;
        Ok(serde_json::to_value(&rep).map_err(|e| e.to_string())?)
    }

    pub(super) fn mold_simulate_dfm_morph(&mut self, args: &Value) -> Result<Value, ToolError> {
        let MoldSimulateDfmMorph {
            mesh_path,
            part_id,
            step_path,
            batch_qty,
            apply_fillet_mm,
            apply_draft_deg,
            remove_undercuts,
            uniform_wall_mm,
            commit_step,
            out_dir,
        } = input(args)?;
        let batch_qty = batch_qty.unwrap_or(1000);
        let apply_fillet_mm = apply_fillet_mm.unwrap_or(2.5);
        let apply_draft_deg = apply_draft_deg.unwrap_or(1.5);
        let remove_undercuts = remove_undercuts.unwrap_or(true);
        let uniform_wall_mm = uniform_wall_mm.unwrap_or(2.2);
        let commit_step = commit_step.unwrap_or(false);

        let rep = self.session.mold_simulate_dfm_morph(
            mesh_path.as_deref(),
            part_id,
            step_path.as_deref(),
            batch_qty,
            apply_fillet_mm,
            apply_draft_deg,
            remove_undercuts,
            uniform_wall_mm,
            commit_step,
            out_dir.as_deref(),
        )?;
        Ok(serde_json::to_value(&rep).map_err(|e| e.to_string())?)
    }

    pub(super) fn cnc_analyze_toolpath(&mut self, args: &Value) -> Result<Value, ToolError> {
        let CncAnalyzeToolpath {
            mesh_path,
            part_id,
            batch_qty,
            material,
            cutter_diameter_mm,
            enlarge_fillet_mm,
        } = input(args)?;
        let batch_qty = batch_qty.unwrap_or(200);
        let material = material.unwrap_or("al6061");
        let cutter_diameter_mm = cutter_diameter_mm.unwrap_or(6.0);
        let enlarge_fillet_mm = enlarge_fillet_mm.unwrap_or(3.0);

        let rep = self.session.cnc_analyze_toolpath(
            mesh_path.as_deref(),
            part_id,
            batch_qty,
            material,
            cutter_diameter_mm,
            enlarge_fillet_mm,
        )?;
        Ok(serde_json::to_value(&rep).map_err(|e| e.to_string())?)
    }

    pub(super) fn sla_analyze_orientation(&mut self, args: &Value) -> Result<Value, ToolError> {
        let SlaAnalyzeOrientation {
            mesh_path,
            part_id,
            batch_qty,
            layer_thickness_mm,
            wall_thickness_mm,
            resin_type,
        } = input(args)?;
        let batch_qty = batch_qty.unwrap_or(200);
        let layer_thickness_mm = layer_thickness_mm.unwrap_or(0.05);
        let wall_thickness_mm = wall_thickness_mm.unwrap_or(2.0);
        let resin_type = resin_type.unwrap_or("tough_engineering");

        let rep = self.session.sla_analyze_orientation(
            mesh_path.as_deref(),
            part_id,
            batch_qty,
            layer_thickness_mm,
            wall_thickness_mm,
            resin_type,
        )?;
        Ok(serde_json::to_value(&rep).map_err(|e| e.to_string())?)
    }

    pub(super) fn assembly_optimize_process_mix(
        &mut self,
        name: &str,
        args: &Value,
    ) -> Result<Value, ToolError> {
        let path = |k: &str| {
            args.get(k)
                .map(|v| {
                    v.as_str()
                        .filter(|s| !s.is_empty())
                        .map(PathBuf::from)
                        .ok_or_else(|| format!("Expected a nonempty {k}"))
                })
                .transpose()
        };
        let number = |k: &str| {
            args.get(k)
                .map(|v| {
                    v.as_f64()
                        .filter(|x| x.is_finite())
                        .ok_or_else(|| format!("Expected a finite number for {k}"))
                })
                .transpose()
        };
        let file = path("assembly_json_path")?;
        let project = path("project_dir")?;
        let batch = args
            .get("batch_qty")
            .or_else(|| args.get("batch_volume"))
            .map(|v| {
                v.as_u64()
                    .filter(|n| (1..=1_000_000).contains(n))
                    .map(|n| n as u32)
                    .ok_or("Invalid batch quantity")
            })
            .transpose()?;
        let target = number("min_safety_factor")?.unwrap_or(1.8);
        let load = number("load_kg")?.unwrap_or(1.);
        if !(f64::from(0.01_f32)..=20.).contains(&load) || !(1.0..=10.).contains(&target) {
            return Err("Expected 0.01–20 kg and a safety target of 1–10".into());
        }
        let programs = args
            .get("mechanical_by_part")
            .map(|v| serde_json::from_value(v.clone()))
            .transpose()
            .map_err(|e| e.to_string())?;
        if name == "assembly_optimize_process_mix" {
            let strategy = args
                .get("strategy")
                .map(|v| v.as_str().ok_or("Invalid strategy"))
                .transpose()?
                .unwrap_or("balanced_optimal");
            let budget = number("target_unit_budget_cny")?;
            let report = self.session.allocate_checked(
                file.as_deref(),
                project.as_deref(),
                batch.unwrap_or(200),
                strategy,
                budget,
                target,
                load,
                programs.as_ref(),
            )?;
            Ok(serde_json::to_value(&report).map_err(|e| e.to_string())?)
        } else {
            if args.get("applied_part_ids").is_some() {
                return Err("Supply geometry_changes, not a list of part IDs".into());
            }
            let edits = args
                .get("geometry_changes")
                .map(|v| serde_json::from_value(v.clone()))
                .transpose()
                .map_err(|e| e.to_string())?
                .unwrap_or_default();
            let report = self.session.evaluate_changes(
                file.as_deref(),
                project.as_deref(),
                batch,
                load,
                target,
                programs.as_ref(),
                &edits,
            )?;
            Ok(serde_json::to_value(&report).map_err(|e| e.to_string())?)
        }
    }

    pub(super) fn mold_material_library(&mut self, args: &Value) -> Result<Value, ToolError> {
        let action = args
            .get("action")
            .and_then(|v| v.as_str())
            .unwrap_or("list");
        let material_id = args.get("material_id").and_then(|v| v.as_str());
        let category = args.get("category").and_then(|v| v.as_str());
        let query = args.get("query").and_then(|v| v.as_str());
        let min_yield_mpa = args.get("min_yield_mpa").and_then(|v| v.as_f64());
        let max_cost_cny_kg = args.get("max_cost_cny_kg").and_then(|v| v.as_f64());
        let process = args.get("process").and_then(|v| v.as_str());
        let rep = self.session.mold_material_library(
            action,
            material_id,
            category,
            query,
            min_yield_mpa,
            max_cost_cny_kg,
            process,
        )?;
        Ok(serde_json::to_value(&rep).map_err(|e| e.to_string())?)
    }

    pub(super) fn mold_simulate_packing_cooling(
        &mut self,
        args: &Value,
    ) -> Result<Value, ToolError> {
        check_mold_inputs(
            args,
            &[
                "mold_inputs",
                "packing_pressure_mpa",
                "coolant_inlet_c",
                "coolant_flow_lpm",
                "cooling_layout",
                "batch_qty",
                "write_openfoam_case",
                "run_openfoam",
                "out_dir",
            ],
        )?;
        let mesh_path = args
            .get("mesh_path")
            .and_then(|v| v.as_str())
            .map(PathBuf::from);
        let part_id = args.get("part_id").and_then(|v| v.as_str());
        let material_id = args.get("material_id").and_then(|v| v.as_str());
        let packing_pressure_mpa = args.get("packing_pressure_mpa").and_then(|v| v.as_f64());
        let coolant_inlet_c = args.get("coolant_inlet_c").and_then(|v| v.as_f64());
        let coolant_flow_lpm = args.get("coolant_flow_lpm").and_then(|v| v.as_f64());
        let batch_qty = args
            .get("batch_qty")
            .and_then(|v| v.as_u64())
            .unwrap_or(1000) as u32;
        let write_openfoam_case = args
            .get("write_openfoam_case")
            .and_then(|v| v.as_bool())
            .unwrap_or(false);
        let run_openfoam = args
            .get("run_openfoam")
            .and_then(|v| v.as_bool())
            .unwrap_or(false);
        let out_dir = args
            .get("out_dir")
            .and_then(|v| v.as_str())
            .map(PathBuf::from);
        let mut rep = self.session.mold_simulate_packing_cooling(
            mesh_path.as_deref(),
            part_id,
            material_id,
            packing_pressure_mpa,
            coolant_inlet_c,
            coolant_flow_lpm,
            batch_qty,
            write_openfoam_case,
            run_openfoam,
            out_dir.as_deref(),
            mold_inputs(args)?,
        )?;
        let layout = args["cooling_layout"].as_str().unwrap_or("conformal");
        rep.select_layout(layout)?;
        if !rep.complete() {
            return Err("Incomplete cooling study".into());
        }
        let mut response = serde_json::to_value(&rep).map_err(|e| e.to_string())?;
        response["selected_layout"] = json!(layout);
        response["selected_cycle_s"] = response[layout]["total_cycle_s"].clone();
        Ok(response)
    }

    pub(super) fn mold_simulate_warpage_fea(&mut self, args: &Value) -> Result<Value, ToolError> {
        check_mold_inputs(
            args,
            &[
                "mold_inputs",
                "packing_pressure_mpa",
                "coolant_inlet_c",
                "coolant_flow_lpm",
                "cooling_layout",
                "tolerance_mm",
                "run_calculix",
                "export_calculix_inp",
                "out_dir",
            ],
        )?;
        let mesh_path = args
            .get("mesh_path")
            .and_then(|v| v.as_str())
            .map(PathBuf::from);
        let part_id = args.get("part_id").and_then(|v| v.as_str());
        let material_id = args.get("material_id").and_then(|v| v.as_str());
        let cooling_layout = args
            .get("cooling_layout")
            .and_then(|v| v.as_str())
            .unwrap_or("conformal");
        let tolerance_mm = args.get("tolerance_mm").and_then(|v| v.as_f64());
        let export_calculix_inp = args
            .get("export_calculix_inp")
            .and_then(|v| v.as_bool())
            .unwrap_or(false);
        let out_dir = args
            .get("out_dir")
            .and_then(|v| v.as_str())
            .map(PathBuf::from);
        use solid_moldflow::warpage_fea::{
            simulate_warpage_controlled, WarpageControls, WarpageFeaRequest,
        };
        let (mesh, id) = self
            .session
            .resolve_mesh_path_for_tool(mesh_path.as_deref(), part_id)?;
        let req = WarpageFeaRequest {
            mesh_path: &mesh,
            part_id: id.as_deref().unwrap_or("part"),
            material_id,
            cooling_layout,
            tolerance_mm,
            export_calculix_inp,
            out_dir: out_dir.as_deref(),
        };
        let rep = simulate_warpage_controlled(
            &req,
            &WarpageControls {
                mold_inputs: mold_inputs(args)?,
                run_calculix: args["run_calculix"].as_bool(),
                packing_pressure_mpa: args["packing_pressure_mpa"].as_f64(),
                coolant_inlet_c: args["coolant_inlet_c"].as_f64(),
                coolant_flow_lpm: args["coolant_flow_lpm"].as_f64(),
            },
        )?;
        Ok(serde_json::to_value(&rep).map_err(|e| e.to_string())?)
    }

    pub(super) fn mold_verify_undercut_ejector(
        &mut self,
        args: &Value,
    ) -> Result<Value, ToolError> {
        check_mold_inputs(args, &["pull_axis", "pin_diameter_mm", "cooling_layout"])?;
        let mesh_path = args
            .get("mesh_path")
            .and_then(|v| v.as_str())
            .map(PathBuf::from);
        let part_id = args.get("part_id").and_then(|v| v.as_str());
        let pull_axis = args
            .get("pull_axis")
            .and_then(|v| v.as_str())
            .unwrap_or("z");
        let material_id = args.get("material_id").and_then(|v| v.as_str());
        let pin_diameter_mm = args.get("pin_diameter_mm").and_then(|v| v.as_f64());
        let rep = if let Some(layout) = args["cooling_layout"].as_str() {
            let (path, id) = self
                .session
                .resolve_mesh_path_for_tool(mesh_path.as_deref(), part_id)?;
            solid_moldflow::bvh_undercut::analyze_ejection_with_channels(
                &path,
                id.as_deref().unwrap_or("part"),
                pull_axis,
                material_id,
                pin_diameter_mm,
                layout,
            )?
        } else {
            self.session.mold_verify_undercut_ejector(
                mesh_path.as_deref(),
                part_id,
                pull_axis,
                material_id,
                pin_diameter_mm,
            )?
        };
        Ok(serde_json::to_value(&rep).map_err(|e| e.to_string())?)
    }
}
