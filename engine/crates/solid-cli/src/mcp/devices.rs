use super::*;

#[derive(Deserialize)]
struct PrinterControlStatus<'a> {
    printer_id: &'a str,
    action: &'a str,
    target_layer: Option<u32>,
}
#[derive(Deserialize)]
struct PrinterSendAndStart<'a> {
    printer_id: &'a str,
    plate_job_path: &'a str,
    ams_tray_index: Option<usize>,
    confirmed: Option<bool>,
    manifest_sha256: Option<&'a str>,
    revision: Option<&'a str>,
}
#[derive(Deserialize)]
struct PrinterSlicePlate<'a> {
    part_ids: Option<Vec<String>>,
    printer_id: Option<&'a str>,
    material: Option<&'a str>,
    layer_height_mm: Option<f64>,
    out_dir: Option<PathBuf>,
}
#[derive(Deserialize)]
struct PrinterListDevices {
    include_virtual: Option<bool>,
}

impl McpServer {
    pub(super) fn viewport_control(&mut self, args: &Value) -> Result<Value, ToolError> {
        let camera_preset = study::text(args, "camera_preset")?;
        let projection = study::text(args, "projection")?;
        let section_axis = study::text(args, "section_axis")?;
        let section_ratio = study::optional_number(args, "section_ratio")?;
        let field_mode = study::text(args, "field_mode")?;
        let playback_ratio = study::optional_number(args, "playback_ratio")?;
        let candidate_id = study::text(args, "candidate_id")?;
        let vp = self.session.viewport_control(
            camera_preset,
            projection,
            section_axis,
            section_ratio,
            field_mode,
            playback_ratio,
            candidate_id,
        )?;
        Ok(json!({
            "viewport": vp,
            "project_status": self.session.project_status(),
        }))
    }

    pub(super) fn moldflow_drag_gate(&mut self, args: &Value) -> Result<Value, ToolError> {
        let resin_id = study::text(args, "resin_id")?.unwrap_or("pc_abs_pc345k");
        let candidate_id = study::text(args, "candidate_id")?.unwrap_or("G1");
        let gate_index = args["gate_index"]
            .as_u64()
            .filter(|n| (1..=5).contains(n))
            .ok_or("Expected gate_index from 1 to 5")? as usize;
        let pos_mm = study::vector(args, "pos_mm")?;
        let delta_mm = study::vector(args, "delta_mm")?;
        let apply_decision = study::flag(args, "apply_decision")?;
        let include_fields = study::flag(args, "include_fields")?;
        let part_id = study::text(args, "part_id")?;
        let mesh_path = study::text(args, "mesh_path")?;
        // Member IDs are opaque. An imported "m02" or "m02_bottom_shell"
        // belongs to the user's assembly, just like any other member.
        let reference = self.session.require_reference().is_ok();
        let sample_name = part_id.is_none_or(|p| {
            matches!(p.to_ascii_lowercase().as_str(), "m02" | "m02_bottom_shell")
        });
        if mesh_path.is_some() || !reference || !sample_name {
            if mesh_path.is_none() && part_id.is_none() {
                return Err("Supply a member part_id or mesh_path for the surface estimate".into());
            }
            use solid_moldflow::surface_fill::{Layout, Surface, METHOD};
            if apply_decision {
                return Err("Surface estimates do not approve or modify a project".into());
            }
            let path = if let Some(mesh) = mesh_path {
                Path::new(mesh)
            } else {
                let p = self
                    .session
                    .assembly
                    .as_ref()
                    .and_then(|a| a.parts.iter().find(|p| Some(p.part_id.as_str()) == part_id))
                    .ok_or("Member not found in the active assembly")?;
                Path::new(&p.meshbin_path)
            };
            let surface = Surface::from_path(path)?;
            if args
                .get("mesh_sha256")
                .is_some_and(|v| v != &surface.mesh_sha256)
            {
                return Err("Filling mesh changed".into());
            }
            let mut layout = match args.get("layout") {
                Some(val) => {
                    serde_json::from_value::<Layout>(val.clone()).map_err(|e| e.to_string())?
                }
                None => surface.layout()?,
            };
            let i = match candidate_id {
                "G0" => 0,
                "G1" => 1,
                "G2" => 2,
                "G3" => 3,
                _ => return Err("Unsupported gate candidate".into()),
            };
            layout.selected = i;
            let g = gate_index
                .checked_sub(1)
                .and_then(|j| layout.gates[i].get_mut(j))
                .ok_or("Unknown gate number")?;
            if args.get("delta_mm").is_some() {
                return Err("Surface edits require pos_mm and face".into());
            }
            if args.get("pos_mm").is_some() || args.get("face").is_some() {
                g.face = args["face"]
                    .as_u64()
                    .ok_or("Select the triangle using face")? as usize;
                g.point_mm = pos_mm.ok_or("Missing or invalid pos_mm")?.map(|v| v as f32);
            }
            if let Some(d) = args.get("diameter_mm") {
                g.diameter_mm = d.as_f64().ok_or("Invalid diameter")? as f32;
            }
            let cavities = args
                .get("cavities")
                .map_or(Some(1), Value::as_u64)
                .filter(|n| (1..=16).contains(n))
                .ok_or("Invalid cavities")? as u8;
            let results = surface.compare(resin_id, cavities, &layout)?;
            let mut v = json!({"method":METHOD,"verified_volume_solve":false,"mesh_sha256":surface.mesh_sha256,
                "part_id":part_id,"layout":layout,"candidate_metrics":results.iter().map(|r|&r.metrics).collect::<Vec<_>>(),
                "nodes":surface.nodes.len(),"thickness_mm":surface.thickness_mm,"area_mm2":surface.area_mm2});
            if include_fields {
                v["surface"] = json!({"vertices_mm":surface.nodes,"triangles":surface.triangles,
                    "fields":["arrival_s","front_temperature_c","cavity_pressure_mpa"],"solutions":results});
            }
            return Ok(v);
        }
        if include_fields
            || ["face", "layout", "cavities", "diameter_mm", "mesh_sha256"]
                .iter()
                .any(|key| args.get(*key).is_some())
        {
            return Err("Surface options require a mesh_path or assembly member".into());
        }
        if pos_mm.is_some() == delta_mm.is_some() {
            return Err("Reference moves need either pos_mm or delta_mm".into());
        }
        let res = self.session.moldflow_drag_gate(
            resin_id,
            candidate_id,
            gate_index,
            pos_mm,
            delta_mm,
            apply_decision,
        )?;
        Ok(json!({
            "drag_result": res,
            "project_status": self.session.project_status(),
        }))
    }

    pub(super) fn moldflow_solve_native_3d(&mut self, args: &Value) -> Result<Value, ToolError> {
        let optional = |key: &str| {
            args.get(key)
                .map(|v| {
                    v.as_str()
                        .filter(|s| !s.trim().is_empty())
                        .ok_or_else(|| format!("Expected {key} to be a nonempty string"))
                })
                .transpose()
        };
        let out_dir = optional("out_dir")?.map(PathBuf::from);
        let part_id = optional("part_id")?;
        let resin_id = optional("resin_id")?;
        if optional("mesh_level")?.is_some_and(|m| m != "standard")
            || args.get("mesh_path").is_some()
        {
            return Err("Only the standard reference mesh is supported by this study".into());
        }
        let force_rerun = args
            .get("force_rerun")
            .map(|v| v.as_bool().ok_or("Expected force_rerun to be a boolean"))
            .transpose()?
            .unwrap_or(false);
        let candidates: Option<Vec<String>> = args
            .get("candidates")
            .map(|v| serde_json::from_value(v.clone()))
            .transpose()
            .map_err(|e| e.to_string())?;
        let rep = self.session.moldflow_solve_native_3d(
            out_dir.as_deref(),
            force_rerun,
            part_id,
            resin_id,
            candidates.as_deref(),
        )?;
        Ok(json!({
            "reconciliation_3d": rep,
            "openfoam_env": solid_moldflow::detect_openfoam_environment(),
            "project_status": self.session.project_status(),
        }))
    }

    pub(super) fn printer_list_devices(&mut self, args: &Value) -> Result<Value, ToolError> {
        let PrinterListDevices { include_virtual } = input(args)?;
        let include_virtual = include_virtual.unwrap_or(true);

        let devices = self.session.printer_list_devices(include_virtual);
        Ok(json!({
            "count": devices.len(),
            "devices": devices,
        }))
    }

    pub(super) fn printer_slice_plate(&mut self, args: &Value) -> Result<Value, ToolError> {
        let PrinterSlicePlate {
            part_ids,
            printer_id,
            material,
            layer_height_mm,
            out_dir,
        } = input(args)?;
        let printer_id = printer_id.unwrap_or("bambu_x1c_virtual");
        let material = material.unwrap_or("PETG");
        let layer_height_mm = layer_height_mm.unwrap_or(0.2);

        let manifest = self.session.printer_slice_plate(
            part_ids.as_deref(),
            printer_id,
            material,
            layer_height_mm,
            out_dir.as_deref(),
        )?;
        Ok(json!({
            "plate_manifest": manifest,
            "project_status": self.session.project_status(),
        }))
    }

    pub(super) fn printer_send_and_start(&mut self, args: &Value) -> Result<Value, ToolError> {
        let PrinterSendAndStart {
            printer_id,
            plate_job_path,
            ams_tray_index,
            confirmed,
            manifest_sha256,
            revision,
        } = input(args)?;
        let ams_tray_index = ams_tray_index.unwrap_or(1);
        let confirmed = confirmed.unwrap_or(false);
        let approval = manifest_sha256.zip(revision);
        let job = self.session.printer_send_and_start(
            printer_id,
            plate_job_path,
            ams_tray_index,
            confirmed,
            approval,
        )?;
        Ok(json!({
            "job_status": job,
        }))
    }

    pub(super) fn printer_control_status(&mut self, args: &Value) -> Result<Value, ToolError> {
        let PrinterControlStatus {
            printer_id,
            action,
            target_layer,
        } = input(args)?;

        if target_layer == Some(0) {
            return Err("Expected a positive layer number".into());
        }
        let job = self
            .session
            .printer_control_status(printer_id, action, target_layer)?;
        Ok(json!({
            "job_status": job,
        }))
    }
}
