use crate::EngineSession;
use solid_deliver::iso_drawing_pdf::{drawing_export_iso_2d_pdf, Iso2dDrawingRequest};
use solid_domain::{
    CadApplyDfmBrepReport, CadImportStepReport, Iso2dDrawingPdfReport, OcctDfmEditRequest,
    OcctDfmEditResult, OcctInspectReport, ProcessKind, Stage,
};
use solid_occt::{cad_apply_dfm_brep, import_step_assembly, CadApplyDfmBrepRequest};
use std::path::{Path, PathBuf};

impl EngineSession {
    /// ADR-10 Part A: Inspect real STEP B-Rep via native OCCT CLI.
    pub fn run_occt_inspect(&self, step_path: &str) -> Result<OcctInspectReport, String> {
        solid_occt::inspect_step_brep(Path::new(step_path)).map_err(|e| e.to_string())
    }

    /// ADR-10 Part A: Apply real Open CASCADE B-Rep DFM edits.
    pub fn run_occt_dfm_edit(
        &mut self,
        req: &OcctDfmEditRequest,
    ) -> Result<OcctDfmEditResult, String> {
        let res = solid_occt::apply_dfm_edit(req).map_err(|e| e.to_string())?;
        self.active_stage = Stage::Tune;
        self.sync_active_project_dirty(&format!("OCCT B-Rep 修改 {}", req.output_step), true);
        Ok(res)
    }

    /// Tool 50: `cad_import_step` — Native OCCT STEP import with verified content and converter identities,
    /// per-part `.meshbin` baking, and universal `AssemblyGraph` activation.
    pub fn cad_import_step(
        &mut self,
        step_path: &Path,
        deflection_mm: f64,
        batch_qty: u32,
        out_dir: Option<&Path>,
    ) -> Result<CadImportStepReport, String> {
        let (rep, asm_opt) = import_step_assembly(step_path, deflection_mm, batch_qty, out_dir)
            .map_err(|e| e.to_string())?;
        if let Some(asm) = asm_opt {
            self.issued_edits.clear();
            self.assembly = Some(asm);
            self.assembly_out_dir = Some(PathBuf::from(&rep.out_dir));
            self.active_stage = Stage::Brief;
            self.sync_assembly_to_project(&format!(
                "原生 OCCT 导入 STEP ({} 件, {:.2} cm³, cache_hit={})",
                rep.part_count, rep.total_volume_cm3, rep.cache_hit
            ))?;
        }
        Ok(rep)
    }

    /// Tool 51: `cad_apply_dfm_brep` — True OCCT B-Rep DFM export + lossless STEP round-trip
    /// re-read (for `.stp`/`.step`) OR pure-Rust mesh DFM transform (for `.stl`/`.meshbin`).
    #[allow(clippy::too_many_arguments)]
    pub fn cad_apply_dfm_brep(
        &mut self,
        input_path: &Path,
        process: &str,
        draft_deg: f64,
        fillet_mm: f64,
        shell_wall_mm: f64,
        shrinkage_pct: f64,
        cnc_corner_r_mm: f64,
        out_dir: Option<&Path>,
    ) -> Result<CadApplyDfmBrepReport, String> {
        let rep = cad_apply_dfm_brep(&CadApplyDfmBrepRequest {
            input_path,
            process,
            draft_deg,
            fillet_mm,
            shell_wall_mm,
            shrinkage_pct,
            cnc_corner_r_mm,
            out_dir,
        })
        .map_err(|e| e.to_string())?;
        Ok(rep)
    }

    /// Tool 65 (`ADR-24`): `drawing_export_iso_2d_pdf` — Real vector ISO 128 3-view + Section A-A 2D PDF drawing.
    #[allow(clippy::too_many_arguments)]
    pub fn drawing_export_iso_2d_pdf(
        &self,
        input_path: Option<&Path>,
        part_id: Option<&str>,
        out_pdf_path: Option<&Path>,
        material_label: Option<&str>,
        finish_spec: Option<&str>,
        batch_qty: u32,
        process_hint: Option<ProcessKind>,
    ) -> Result<Iso2dDrawingPdfReport, String> {
        let (mut mp, resolved_pid) = self.resolve_mesh_path_for_tool(input_path, part_id)?;
        let pid = resolved_pid.unwrap_or_else(|| "part".to_string());
        if input_path.is_some()
            && part_id.is_some()
            && mp
                .extension()
                .and_then(|s| s.to_str())
                .is_some_and(|s| s.eq_ignore_ascii_case("stp") || s.eq_ignore_ascii_case("step"))
        {
            let inspection = solid_occt::inspect_step_brep(&mp).map_err(|e| e.to_string())?;
            if inspection.solid_count != 1 {
                mp = solid_occt::dfm_input(&mp, part_id, None, self.assembly.as_ref())
                    .map_err(|e| e.to_string())?;
            }
        }
        let out_pdf = out_pdf_path.map(|p| p.to_path_buf()).unwrap_or_else(|| {
            let slug: String = pid
                .chars()
                .map(|c| {
                    if c.is_alphanumeric() || c == '-' {
                        c
                    } else {
                        '_'
                    }
                })
                .take(80)
                .collect();
            solid_domain::resolve_solidworks_home()
                .join("out/drawings")
                .join(format!("{slug}_iso_drawing.pdf"))
        });
        drawing_export_iso_2d_pdf(&Iso2dDrawingRequest {
            input_path: &mp,
            part_id: Some(&pid),
            out_pdf_path: &out_pdf,
            material_label,
            finish_spec,
            batch_qty,
            process_hint,
        })
    }
}
