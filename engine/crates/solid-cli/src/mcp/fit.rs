use super::*;

#[derive(Deserialize)]
struct MdoRecommendProcessMix<'a> {
    project_dir: Option<PathBuf>,
    #[serde(alias = "path")]
    assembly_path: Option<PathBuf>,
    initial_batch: Option<u32>,
    batch_qty: Option<u32>,
    scale_batch: Option<u32>,
    scenario_template: Option<&'a str>,
    load_kg: Option<f64>,
    min_fos: Option<f64>,
    surface_grade: Option<&'a str>,
    budget_cap_cny: Option<f64>,
    locked_part_ids: Option<Vec<String>>,
}
#[derive(Deserialize)]
struct FeaSizeWallAnisotropic<'a> {
    #[serde(alias = "path")]
    mesh_path: Option<PathBuf>,
    part_id: Option<&'a str>,
    scenario_template: Option<&'a str>,
    load_n: Option<f64>,
    target_fos: Option<f64>,
    max_deflection_mm: Option<f64>,
    fixed_face_hint: Option<&'a str>,
    load_face_hint: Option<&'a str>,
    batch_qty: Option<u32>,
}
#[derive(Deserialize)]
struct DrawingExportIso2dPdf<'a> {
    #[serde(alias = "mesh_path")]
    #[serde(alias = "path")]
    input_path: Option<PathBuf>,
    part_id: Option<&'a str>,
    out_pdf_path: Option<PathBuf>,
    material_label: Option<&'a str>,
    finish_spec: Option<&'a str>,
    batch_qty: Option<u32>,
    process_hint: Option<&'a str>,
}

impl McpServer {
    pub(super) fn mdo_recommend_process_mix(&mut self, args: &Value) -> Result<Value, ToolError> {
        let MdoRecommendProcessMix {
            project_dir,
            assembly_path,
            initial_batch,
            batch_qty,
            scale_batch,
            scenario_template,
            load_kg,
            min_fos,
            surface_grade,
            budget_cap_cny,
            locked_part_ids,
        } = input(args)?;
        let scale_batch = scale_batch.unwrap_or(5000);
        let scenario_template = scenario_template.unwrap_or("general");
        let min_fos = min_fos.unwrap_or(2.0);
        let surface_grade = surface_grade.unwrap_or("industrial");
        let locked_part_ids = locked_part_ids.unwrap_or_default();
        let initial_batch = initial_batch.or(batch_qty).unwrap_or(100);
        if args.get("mechanical_by_part").is_some() || args.get("process_pool").is_some() {
            use solid_deliver::mdo_advisor::{recommend_with_pool, MdoRecommendRequest};
            let settings = args
                .get("mechanical_by_part")
                .map(|v| serde_json::from_value(v.clone()))
                .transpose()
                .map_err(|e| e.to_string())?;
            let report = recommend_with_pool(
                &MdoRecommendRequest {
                    project_dir: project_dir.as_deref(),
                    assembly_path: assembly_path.as_deref(),
                    active_assembly: self.session.assembly.as_ref(),
                    initial_batch,
                    scale_batch,
                    scenario_template,
                    load_kg,
                    min_fos,
                    surface_grade,
                    budget_cap_cny,
                    locked_part_ids: &locked_part_ids,
                },
                settings.as_ref(),
                &args["studio_quotes"],
                &args["process_pool"],
            )?;
            return Ok(json!(report));
        }
        let rep = self.session.mdo_recommend_process_mix(
            project_dir.as_deref(),
            assembly_path.as_deref(),
            initial_batch,
            scale_batch,
            scenario_template,
            load_kg,
            min_fos,
            surface_grade,
            budget_cap_cny,
            &locked_part_ids,
        )?;
        Ok(serde_json::to_value(&rep).map_err(|e| e.to_string())?)
    }

    pub(super) fn fea_size_wall_anisotropic(&mut self, args: &Value) -> Result<Value, ToolError> {
        let FeaSizeWallAnisotropic {
            mesh_path,
            part_id,
            scenario_template,
            load_n,
            target_fos,
            max_deflection_mm,
            fixed_face_hint,
            load_face_hint,
            batch_qty,
        } = input(args)?;
        let scenario_template = scenario_template.unwrap_or("cantilever_load");
        let load_n = load_n.unwrap_or(19.62);
        let target_fos = target_fos.unwrap_or(2.0);
        let max_deflection_mm = max_deflection_mm.unwrap_or(1.5);
        let batch_qty = batch_qty.unwrap_or(200);

        if let Some(input) = args.get("mechanical") {
            use solid_moldflow::structural_fea::{
                size_wall_with_spec, FeaSizeWallAnisotropicRequest,
            };
            let settings = serde_json::from_value(input.clone()).map_err(|e| e.to_string())?;
            if fixed_face_hint.is_some() || load_face_hint.is_some() {
                return Err(
                    "Use only the mechanical face selectors with explicit boundaries".into(),
                );
            }
            let report = size_wall_with_spec(
                &FeaSizeWallAnisotropicRequest {
                    mesh_path: mesh_path.as_deref().ok_or("Missing mesh_path")?,
                    part_id: part_id.ok_or("Missing part_id")?,
                    scenario_template,
                    load_n,
                    target_fos,
                    max_deflection_mm,
                    fixed_face_hint,
                    load_face_hint,
                    batch_qty,
                },
                &settings,
            )?;
            let mut payload = json!(report);
            payload["mechanical"] = json!(settings);
            payload["batch_qty"] = json!(batch_qty);
            return Ok(payload);
        }
        let rep = self.session.fea_size_wall_anisotropic(
            mesh_path.as_deref(),
            part_id,
            scenario_template,
            load_n,
            target_fos,
            max_deflection_mm,
            fixed_face_hint,
            load_face_hint,
            batch_qty,
        )?;
        Ok(serde_json::to_value(&rep).map_err(|e| e.to_string())?)
    }

    pub(super) fn datum_lock_and_offset(&mut self, args: &Value) -> Result<Value, ToolError> {
        let project_dir = args
            .get("project_dir")
            .and_then(|v| v.as_str())
            .map(PathBuf::from);
        let assembly_path = args
            .get("assembly_path")
            .or_else(|| args.get("path"))
            .and_then(|v| v.as_str())
            .map(PathBuf::from);
        let mut pins: Vec<SpatialPinInput> = Vec::new();
        if let Some(arr) = args.get("spatial_pins").and_then(|v| v.as_array()) {
            for (idx, item) in arr.iter().enumerate() {
                let pid = item
                    .get("part_id")
                    .and_then(|v| v.as_str())
                    .unwrap_or("")
                    .to_string();
                let comment = item
                    .get("comment")
                    .and_then(|v| v.as_str())
                    .unwrap_or("")
                    .to_string();
                let xyz = item
                    .get("xyz")
                    .and_then(|v| v.as_array())
                    .and_then(|a| {
                        if a.len() == 3 {
                            Some([a[0].as_f64()?, a[1].as_f64()?, a[2].as_f64()?])
                        } else {
                            None
                        }
                    })
                    .ok_or("Each spatial pin requires three measured coordinates")?;
                let pin_id = item
                    .get("pin_id")
                    .and_then(|v| v.as_str())
                    .map(|s| s.to_string())
                    .unwrap_or_else(|| format!("pin_{:02}", idx + 1));
                let tolerance_override = item
                    .get("tolerance_override")
                    .and_then(|v| v.as_str())
                    .map(|s| s.to_string());
                if !pid.is_empty() {
                    pins.push(SpatialPinInput {
                        pin_id,
                        part_id: pid,
                        xyz,
                        comment,
                        tolerance_override,
                    });
                }
            }
        }
        let mut rep = self.session.datum_lock_and_offset(
            project_dir.as_deref(),
            assembly_path.as_deref(),
            &pins,
        )?;
        let finished = args["studio_finished"] == true;
        if finished {
            if args.get("studio_processes").is_none() {
                return Err("Missing Studio revision".into());
            }
            solid_deliver::release::finished_datums(&mut rep, &args["geometry_changes"]);
        }
        let mut result = serde_json::to_value(&rep).map_err(|e| e.to_string())?;
        result["studio_finished"] = json!(finished);
        Ok(result)
    }

    pub(super) fn assembly_verify_deformed_fit(
        &mut self,
        name: &str,
        args: &Value,
    ) -> Result<Value, ToolError> {
        use solid_moldflow::assembly_fit::{study, yield_from_fit};
        let project = args
            .get("project_dir")
            .and_then(Value::as_str)
            .map(PathBuf::from);
        let path = args
            .get("assembly_path")
            .or_else(|| args.get("path"))
            .and_then(Value::as_str)
            .map(PathBuf::from);
        let sampling = name == "assembly_monte_carlo_yield";
        let trials = args
            .get("trials")
            .map(|v| {
                v.as_u64()
                    .filter(|n| (100..=10000).contains(n))
                    .ok_or("Expected 100 to 10,000 assembly trials")
            })
            .transpose()?;
        let seed = args
            .get("seed")
            .map(|v| v.as_u64().ok_or("Expected a nonnegative integer seed"))
            .transpose()?
            .unwrap_or(2026_0300);
        let advise = !sampling
            && args
                .get("auto_compensate")
                .map(|v| {
                    v.as_bool()
                        .ok_or("Expected auto_compensate to be a boolean")
                })
                .transpose()?
                .unwrap_or(true);
        let programs = args
            .get("mechanical_by_part")
            .map(|v| serde_json::from_value(v.clone()))
            .transpose()
            .map_err(|e| e.to_string())?;
        let layout = args
            .get("cooling_layout")
            .map(|v| {
                v.as_str()
                    .filter(|s| matches!(*s, "straight" | "conformal"))
                    .ok_or("Unknown cooling layout")
            })
            .transpose()?
            .unwrap_or("conformal");
        let (g, source) = solid_deliver::mdo_advisor::resolve_assembly_for_v30(
            project.as_deref(),
            path.as_deref(),
            self.session.assembly.as_ref(),
            200,
            "manufactured_fit",
        )?;
        let fit = study(
            &g,
            &source,
            advise,
            programs.as_ref(),
            layout,
            trials.unwrap_or(1000) as usize,
            seed,
        )?;
        let mut result = if sampling {
            Value::Null
        } else {
            serde_json::to_value(&fit).map_err(|e| e.to_string())?
        };
        if sampling || trials.is_some() {
            let sample = yield_from_fit(&g, &fit, trials.unwrap_or(1000) as usize, seed)?;
            if !sample.matches_fit(&fit) {
                return Err("Inconsistent assembly sample report".into());
            }
            let data = serde_json::to_value(sample).map_err(|e| e.to_string())?;
            if sampling {
                return Ok(data);
            }
            result["sampling"] = data;
        }
        Ok(result)
    }

    pub(super) fn assembly_simulate_contact_fit(
        &mut self,
        args: &Value,
    ) -> Result<Value, ToolError> {
        let project_dir = args
            .get("project_dir")
            .and_then(|v| v.as_str())
            .map(PathBuf::from);
        let assembly_path = args
            .get("assembly_path")
            .or_else(|| args.get("path"))
            .and_then(|v| v.as_str())
            .map(PathBuf::from);
        let joint = args
            .get("joint_name")
            .map(|v| {
                v.as_str()
                    .filter(|s| !s.is_empty())
                    .ok_or("Expected a joint name")
            })
            .transpose()?;
        let load_kg = args
            .get("load_kg")
            .map(|v| v.as_f64().ok_or("Expected a numeric load in kg"))
            .transpose()?
            .unwrap_or(1.);
        let intermediate_frames = args
            .get("intermediate_frames")
            .map(|v| {
                v.as_u64()
                    .filter(|f| (8..=48).contains(f))
                    .ok_or("Expected 8 to 48 intermediate frames")
            })
            .transpose()?
            .unwrap_or(24) as usize;
        let translation = args
            .get("translations_mm")
            .map(|v| serde_json::from_value(v.clone()))
            .transpose()
            .map_err(|e| e.to_string())?;
        let programs = args
            .get("mechanical_by_part")
            .map(|v| serde_json::from_value(v.clone()))
            .transpose()
            .map_err(|e| e.to_string())?;
        let rep = self.session.contact_path(
            project_dir.as_deref(),
            assembly_path.as_deref(),
            load_kg,
            intermediate_frames,
            translation.as_ref(),
            programs.as_ref(),
            joint,
            args.get("cooling_layout")
                .map(|v| {
                    v.as_str()
                        .filter(|s| matches!(*s, "straight" | "conformal"))
                        .ok_or("Unknown cooling layout")
                })
                .transpose()?
                .unwrap_or("conformal"),
        )?;
        Ok(serde_json::to_value(&rep).map_err(|e| e.to_string())?)
    }

    pub(super) fn drawing_export_iso_2d_pdf(&mut self, args: &Value) -> Result<Value, ToolError> {
        let DrawingExportIso2dPdf {
            input_path,
            part_id,
            out_pdf_path,
            material_label,
            finish_spec,
            batch_qty,
            process_hint,
        } = input(args)?;
        let batch_qty = batch_qty.unwrap_or(200);
        let process_hint = process_hint
            .map(|s| {
                ProcessKind::from_str_loose(s).ok_or_else(|| format!("Invalid process hint {s}"))
            })
            .transpose()?;
        let rep = self.session.drawing_export_iso_2d_pdf(
            input_path.as_deref(),
            part_id,
            out_pdf_path.as_deref(),
            material_label,
            finish_spec,
            batch_qty,
            process_hint,
        )?;
        Ok(serde_json::to_value(&rep).map_err(|e| e.to_string())?)
    }
}
