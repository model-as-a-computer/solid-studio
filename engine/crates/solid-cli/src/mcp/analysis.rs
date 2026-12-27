use super::*;

#[derive(Deserialize)]
struct CadImportStep<'a> {
    #[serde(alias = "step_path")]
    path: &'a str,
    deflection_mm: Option<f64>,
    batch_qty: Option<u32>,
    out_dir: Option<PathBuf>,
}
#[derive(Deserialize)]
struct CadApplyDfmBrep<'a> {
    #[serde(alias = "path")]
    input_path: &'a str,
    process: Option<&'a str>,
    draft_deg: Option<f64>,
    fillet_mm: Option<f64>,
    shell_wall_mm: Option<f64>,
    shrinkage_pct: Option<f64>,
    cnc_corner_r_mm: Option<f64>,
    out_dir: Option<PathBuf>,
    part_id: Option<&'a str>,
    input_sha256: Option<&'a str>,
}

impl McpServer {
    pub(super) fn cad_import_step(&mut self, args: &Value) -> Result<Value, ToolError> {
        let CadImportStep {
            path: path_str,
            deflection_mm,
            batch_qty,
            out_dir,
        } = input(args)?;
        let deflection_mm = deflection_mm.unwrap_or(0.35);
        let batch_qty = batch_qty.unwrap_or(200);

        let rep = self.session.cad_import_step(
            Path::new(path_str),
            deflection_mm,
            batch_qty,
            out_dir.as_deref(),
        )?;
        Ok(serde_json::to_value(&rep).map_err(|e| e.to_string())?)
    }

    pub(super) fn cad_apply_dfm_brep(&mut self, args: &Value) -> Result<Value, ToolError> {
        let CadApplyDfmBrep {
            input_path: input_str,
            process,
            draft_deg,
            fillet_mm,
            shell_wall_mm,
            shrinkage_pct,
            cnc_corner_r_mm,
            out_dir,
            part_id: part,
            input_sha256: sha,
        } = input(args)?;
        let process = process.unwrap_or("mold");
        let draft_deg = draft_deg.unwrap_or(0.);
        let fillet_mm = fillet_mm.unwrap_or(0.);
        let shell_wall_mm = shell_wall_mm.unwrap_or(0.);
        let shrinkage_pct = shrinkage_pct.unwrap_or(0.);
        let cnc_corner_r_mm = cnc_corner_r_mm.unwrap_or(0.);

        let input = solid_occt::dfm_input(
            Path::new(input_str),
            part,
            sha,
            self.session.assembly.as_ref(),
        )
        .map_err(|e| e.to_string())?;
        let rep = self.session.cad_apply_dfm_brep(
            &input,
            process,
            draft_deg,
            fillet_mm,
            shell_wall_mm,
            shrinkage_pct,
            cnc_corner_r_mm,
            out_dir.as_deref(),
        )?;
        Ok(serde_json::to_value(&rep).map_err(|e| e.to_string())?)
    }

    pub(super) fn fea_analyze_load(&mut self, args: &Value) -> Result<Value, ToolError> {
        if let Some(input) = args.get("mechanical_by_part") {
            if [
                "mesh_path",
                "part_id",
                "material_id",
                "load_case",
                "load_axis",
                "fixed_end",
                "export_calculix_inp",
                "out_dir",
            ]
            .iter()
            .any(|k| args.get(*k).is_some())
            {
                return Err("Do not mix standalone inputs with mechanical_by_part".into());
            }
            let settings = serde_json::from_value(input.clone()).map_err(|e| e.to_string())?;
            let g = self.session.assembly.as_ref().ok_or("No active assembly")?;
            let study = solid_deliver::structural::Study::run(
                g,
                Some(&settings),
                args["load_n"].as_f64().ok_or("Missing load_n")?,
                args["target_fos"].as_f64().ok_or("Missing target_fos")?,
                false,
            )?;
            return Ok(study.status(g));
        }
        Ok(load::analysis(&self.session, args, false)?)
    }

    pub(super) fn fea_compare_materials(&mut self, args: &Value) -> Result<Value, ToolError> {
        Ok(load::analysis(&self.session, args, true)?)
    }
}
