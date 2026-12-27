//! Compare the same mask jobs that can be inspected in Studio. A label
//! naming a customer resin does not supply calibration or a supplier quote.
use super::{compute_part_metrics, round1, round2};
use solid_domain::{SlaOrientationOption, SlaOrientationReport};
use solid_geometry::printing::Usage;
use solid_moldflow::{
    bvh_undercut::load_tri_mesh_mm,
    sla_slicer::{slice_sla_tiles_mesh, SlaSliceTilesRequest, SUPPORTED_TILTS},
};
use std::path::Path;

pub fn analyze_sla_orientation(
    mesh_path: &Path,
    batch_qty: u32,
    layer_thickness_mm: f64,
    wall_thickness_mm: f64,
    resin_type: &str,
) -> Result<SlaOrientationReport, String> {
    if !(1..=1_000_000).contains(&batch_qty)
        || !(0.01..=0.50).contains(&layer_thickness_mm)
        || !(0.5..=10.).contains(&wall_thickness_mm)
    {
        return Err("Invalid SLA batch, layer height or wall thickness".into());
    }
    let mesh = load_tri_mesh_mm(mesh_path)?;
    let id = mesh_path
        .file_stem()
        .and_then(|x| x.to_str())
        .unwrap_or("part");
    let path = mesh_path.display().to_string();
    let metrics = compute_part_metrics(&mesh.tris, id, &path);
    if !metrics.is_watertight || !(metrics.volume_cm3 > 0.) {
        return Err("SLA orientation requires a closed, positive-volume mesh".into());
    }
    let mut options = vec![];
    let mut excluded_orientations = vec![];
    for (key, tilt) in ["S-A", "S-B", "S-C"].into_iter().zip(SUPPORTED_TILTS) {
        let hollowed = tilt != 0.;
        let result = slice_sla_tiles_mesh(
            &mesh,
            id,
            &SlaSliceTilesRequest {
                tilt_deg: tilt,
                layer_height_mm: layer_thickness_mm,
                hollow_enabled: hollowed,
                wall_thickness_mm,
                lattice_infill: hollowed,
                drain_holes_enabled: hollowed,
                ..Default::default()
            },
        );
        let report = match result {
            Ok(report) => report,
            Err(e) => {
                excluded_orientations.push(format!("{key} · {e}"));
                continue;
            }
        };
        let resin_ml = report.cured_resin_cm3();
        let usage = Usage::Sla {
            resin_cm3: resin_ml,
        };
        if !usage.valid() {
            excluded_orientations.push(format!("{key} · insufficient exposed resin"));
            continue;
        }
        let trapped = report.suction_cups_after_drain;
        let risk = if trapped > 0 {
            "high"
        } else if report.island_count > 0 {
            "review"
        } else {
            "low"
        };
        options.push(SlaOrientationOption{
            option_id:key.into(),
            label:if hollowed {format!("{tilt}° · {wall_thickness_mm} mm 抽壳与晶格")} else {"0° · 实心平放".into()},
            tilt_deg:tilt,hollowed,recommended:false,
            tilted_height_mm:report.oriented_height_mm,
            total_layers:report.physical_layer_count,
            max_slice_area_cm2:report.peak_area_cm2,
            support_count:report.support_tips_mm.len(),
            support_tip_mm:if report.support_tips_mm.is_empty(){0.}else{0.24},
            hollow_savings_pct:report.resin_savings_pct,
            drain_holes_mm:report.drain_holes_mm,
            trapped_sections:trapped,
            resin_ml,
            // The mask analysis counts layers. Timing still uses the
            // planning assumption of 5.8 seconds/layer and 12 min handling.
            print_time_min:round1(report.physical_layer_count as f64*5.8/60.+12.),
            unit_cost_cny:usage.unit_cny(metrics.surface_area_cm2,batch_qty),
            flat_comparison_available:false,
            savings_vs_flat_cny:0.,
            batch_savings_cny:0.,
            suction_risk:risk.into(),
            rationale:format!("逐层掩膜 · 峰值 {:.2} cm² · 残余负压截面 {trapped} · 孤岛 {} · 含支撑 {resin_ml:.3} mL · 按工程树脂估价，支撑和曝光需复核",report.peak_area_cm2,report.island_count),
        });
    }
    if options.is_empty() {
        return Err(format!(
            "No sliceable SLA pose · {}",
            excluded_orientations.join(" / ")
        ));
    }
    if let Some(flat) = options
        .iter()
        .find(|p| !p.hollowed)
        .map(|p| p.unit_cost_cny)
    {
        for p in &mut options {
            p.flat_comparison_available = true;
            p.savings_vs_flat_cny = round2(flat - p.unit_cost_cny);
            p.batch_savings_cny = round2(p.savings_vs_flat_cny * batch_qty as f64);
        }
    }
    // Prefer a geometrically clear job. Never recommend an unvented one.
    let mut recommended_option_id = String::new();
    let mut drain_holes_mm = vec![];
    if let Some(best) = options
        .iter_mut()
        .filter(|o| o.trapped_sections == 0)
        .min_by(|a, b| {
            (a.suction_risk != "low")
                .cmp(&(b.suction_risk != "low"))
                .then(a.unit_cost_cny.total_cmp(&b.unit_cost_cny))
                .then(a.max_slice_area_cm2.total_cmp(&b.max_slice_area_cm2))
        })
    {
        best.recommended = true;
        recommended_option_id = best.option_id.clone();
        drain_holes_mm = best.drain_holes_mm.clone();
    }
    Ok(SlaOrientationReport {
        mesh_path: path,
        batch_qty,
        resin_type: if resin_type.trim().is_empty() {
            "tough_engineering"
        } else {
            resin_type.trim()
        }
        .into(),
        layer_thickness_mm,
        wall_thickness_mm,
        part_vol_cm3: metrics.volume_cm3,
        surface_area_cm2: metrics.surface_area_cm2,
        recommended_option_id,
        excluded_orientations,
        drain_hole_diameter_mm: if drain_holes_mm.is_empty() { 0. } else { 4. },
        drain_holes_mm,
        options,
    })
}
