//! Move mesh vertices in the assembly frame and rebuild the contact BVHs.
//! These are declared engineering estimates, not measured factory capability.
use super::{process_tolerance_3sigma_and_warp_mm, TriMeshMm};
use crate::datum_lock::detect_cylinders_from_mesh;
use crate::mechanics::{Programs, Spec};
use crate::warpage_fea::{solve_controlled, WarpageControls, WarpageFeaRequest};
use solid_domain::{
    fit_field::{BoreBias, ManufacturingField},
    AssemblyGraph, PartNode, ProcessKind,
};
use std::{collections::BTreeMap, path::Path};

pub(super) type Fields = BTreeMap<String, ManufacturingField>;

fn predict(
    p: &PartNode,
    m: &TriMeshMm,
    spec: &Spec,
    cooling: &str,
    f: &mut ManufacturingField,
) -> Result<TriMeshMm, String> {
    if !p.metrics.is_watertight || m.signed_volume_mm3() <= 0. {
        return Err("An open or misoriented surface cannot support manufactured fit".into());
    }
    if p.assigned_process == ProcessKind::StandardHardware {
        f.model = "purchased_nominal".into();
        f.material = "supplier".into();
        return Ok(m.clone());
    }
    let mat = spec.materials.base(p.assigned_process)?;
    f.material = mat.grade_code.clone();
    let span = m.span_mm();
    match p.assigned_process {
        ProcessKind::Cnc => {
            f.model = "machined_nominal_with_xyz_tolerance".into();
            return Ok(m.clone());
        }
        ProcessKind::Mold => {
            let req = WarpageFeaRequest {
                mesh_path: Path::new(&p.meshbin_path),
                part_id: &p.part_id,
                material_id: Some(&spec.materials.resin),
                cooling_layout: cooling,
                tolerance_mm: None,
                export_calculix_inp: false,
                out_dir: None,
            };
            let (report, grid) = solve_controlled(
                m,
                &p.meshbin_path,
                &req,
                0,
                &WarpageControls {
                    mold_inputs: spec.mold.clone(),
                    ..Default::default()
                },
            )?;
            if !grid.valid() {
                return Err(format!(
                    "HEX8 displacement field did not converge ({})",
                    report.pcg_residual
                ));
            }
            f.model = "hex8_differential_warp_after_bulk_allowance".into();
            f.thermal = Some(grid);
        }
        ProcessKind::Sla => {
            f.model = "isotropic_cure_shrink_estimate".into();
            f.shrink_pct = [(mat.shrink_flow_pct * 2. + mat.shrink_trans_pct) / 3.; 3];
        }
        ProcessKind::SlsMjf => {
            // The PA12 material card's injection shrink is not a powder
            // profile. Use only the residual dimensional estimate from the
            // powder process, centered on the as-built part.
            let length = m.max_span_mm();
            let (_, end) = process_tolerance_3sigma_and_warp_mm(p.assigned_process, length);
            f.material = spec.materials.powder.clone();
            f.model = "powder_residual_span_estimate".into();
            f.shrink_pct = [(200. * end / length).min(0.15); 3];
        }
        ProcessKind::Fdm => {
            let vertical = match spec.boundary.fdm_orientation_deg {
                0 => 2,
                90 => usize::from(span[1] > span[0]),
                _ => return Err("Unsupported build orientation".into()),
            };
            f.model = "orthotropic_print_shrink_and_bore_loss".into();
            f.shrink_pct = [mat.shrink_flow_pct; 3];
            f.shrink_pct[vertical] = mat.shrink_trans_pct;
            for c in detect_cylinders_from_mesh(m) {
                if c.is_internal_bore && c.diameter_mm >= 7.5 {
                    f.bores.push(BoreBias {
                        axis: c.axis_idx,
                        center_mm: c.center_mm,
                        span_mm: c.axial_span_mm,
                        diameter_mm: c.diameter_mm,
                        loss_mm: 0.2,
                    });
                }
            }
        }
        ProcessKind::StandardHardware => unreachable!(),
    }
    let (tris, peak) = f.surface(&m.tris, 1.)?;
    let body = TriMeshMm::from_tris(tris)?;
    if body.signed_volume_mm3() <= 0. || body.areas.iter().any(|a| *a <= 1e-14) {
        return Err("Process prediction produced collapsed faces".into());
    }
    f.max_motion_mm = peak;
    Ok(body)
}

pub(super) fn solve(
    asm: &AssemblyGraph,
    meshes: &[TriMeshMm],
    programs: Option<&Programs>,
    cooling: &str,
) -> Result<(Vec<TriMeshMm>, Fields), String> {
    if !matches!(cooling, "straight" | "conformal") {
        return Err("Invalid cooling configuration".into());
    }
    let manufactured = asm.parts.iter().filter(|p| !p.metrics.is_tiny_hardware);
    if programs.is_some_and(|s| {
        s.len() != manufactured.clone().count() || manufactured.clone().any(|p| !s.contains_key(&p.part_id))
    }) {
        return Err("Fit study needs matching material settings for every manufactured member".into());
    }
    let mut finished = Vec::new();
    let mut fields = Fields::new();
    let default = Spec::default();
    for (p, m) in asm.parts.iter().zip(meshes) {
        let spec = programs.and_then(|s| s.get(&p.part_id)).unwrap_or(&default);
        let mut field = ManufacturingField {
            process: p.assigned_process,
            material: String::new(),
            model: "unavailable".into(),
            center_mm: m.center_mm(),
            shrink_pct: [0.; 3],
            bores: vec![],
            thermal: None,
            tolerance_3sigma_mm: process_tolerance_3sigma_and_warp_mm(p.assigned_process, m.max_span_mm()).0,
            max_motion_mm: 0.,
            issue: None,
        };
        let body = predict(p, m, spec, cooling, &mut field).unwrap_or_else(|e| {
            // Preserve the nominal inspection and record the missing study.
            // Never use nominal geometry as positive manufacturing evidence.
            field.issue = Some(e);
            m.clone()
        });
        finished.push(body);
        fields.insert(p.part_id.clone(), field);
    }
    Ok((finished, fields))
}
