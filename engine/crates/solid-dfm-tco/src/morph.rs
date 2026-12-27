//! Four reproducible geometry states. All prices use the same material, batch,
//! pull axis and slider model. A geometric preview cannot certify a load case.
use crate::process_stages::{analyze_demold_mesh, load_triangles_mm};
use solid_domain::{MoldDfmMorphReport, MorphStageDescriptor};
use solid_geometry::dfm::{self, Method, Recipe};
use solid_geometry::Triangle;
use std::path::Path;

pub type Mesh = Vec<[[f64; 3]; 3]>;

fn two(v: f64) -> f64 {
    (v * 100.).round() / 100.
}

pub fn preview(
    path: &Path,
    batch: u32,
    radius: f64,
    draft: f64,
    through: bool,
    wall: f64,
) -> Result<(MoldDfmMorphReport, Option<Mesh>), String> {
    preview_for_tool(path, batch, radius, draft, through, wall, false)
}

pub fn preview_for_tool(
    path: &Path,
    batch: u32,
    radius: f64,
    draft: f64,
    through: bool,
    wall: f64,
    steel: bool,
) -> Result<(MoldDfmMorphReport, Option<Mesh>), String> {
    if !(1..=1_000_000).contains(&batch)
        || !(0.0..=15.).contains(&radius)
        || !(0.0..=10.).contains(&draft)
        || !(0.0..=20.).contains(&wall)
    {
        return Err("Invalid mold quantity, radius, draft or shell thickness".into());
    }
    let tris = load_triangles_mm(path)?;
    let mesh: Vec<Triangle> = tris.iter().map(|t| t.map(|p| p.map(|c| c as f32))).collect();
    let screen = |t: &[[[f64; 3]; 3]]| {
        analyze_demold_mesh(
            path,
            t,
            Some("z"),
            batch,
            if steel { "s718h" } else { "al7075" },
            1,
        )
    };
    let before = screen(&tris)?;
    let original = dfm::digest(&mesh);
    let mut stages = Vec::new();
    let mut blocked = None;
    let mut verified = None;
    for (i, title) in ["原始零件", "轮廓圆角", "侧壁拔模", "抽壳与插穿复核"]
        .iter()
        .enumerate()
    {
        let recipe = Recipe {
            method: Method::Mold,
            target: None,
            radius_mm: if i >= 1 { radius as f32 } else { 0. },
            draft_deg: if i >= 2 { draft as f32 } else { 0. },
            through: i == 3 && through,
            shell_mm: if i == 3 { wall as f32 } else { 0. },
        };
        let mut stage = MorphStageDescriptor {
            step_index: i + 1,
            code: format!("{:02}", i + 1),
            label: title.to_string(),
            progress: i as f32 / 3.,
            geometry_verified: false,
            mesh_sha256: None,
            volume_cm3: None,
            exterior_delta_mm: 0.,
            active_sliders: before.slider_count,
            safe_draft_pct: before.safe_draft_pct,
            summary: String::new(),
        };
        if blocked.is_none() {
            let result = dfm::manufacture(&mesh, recipe).and_then(|(out, m)| {
                let delta = dfm::rim_displacement(&mesh, &out)?;
                let finished: Mesh = out.iter().map(|t| t.map(|p| p.map(f64::from))).collect();
                let after = screen(&finished)?;
                Ok((finished, m, delta, after))
            });
            match result {
                Ok((finished, m, delta, after)) => {
                    let volume = m.volume_after_mm3 / 1000.;
                    stage.geometry_verified = true;
                    stage.exterior_delta_mm = delta;
                    stage.mesh_sha256 = Some(m.finished_sha256.clone());
                    stage.volume_cm3 = Some(volume);
                    stage.active_sliders = after.slider_count;
                    stage.safe_draft_pct = after.safe_draft_pct;
                    stage.summary = format!(
                        "{volume:.3} cm³ · 轮廓采样偏移 {delta:.3} mm · 预计滑块 {} · ¥{:.2}/件",
                        after.slider_count, after.options[0].unit_tco_cny
                    );
                    if i == 3 {
                        verified = Some((finished, m, delta, after));
                    }
                }
                Err(e) => blocked = Some(e),
            }
        }
        if let Some(reason) = blocked.as_ref() {
            stage.summary = format!("未通过几何复核 · {reason}");
        }
        stages.push(stage);
    }
    let mut report = MoldDfmMorphReport {
        mesh_path: path.to_string_lossy().into_owned(),
        batch_qty: batch,
        geometry_verified: false,
        blocked_reason: blocked,
        source_mesh_sha256: original,
        finished_mesh_sha256: None,
        apply_fillet_mm: radius,
        apply_draft_deg: draft,
        remove_undercuts: through,
        uniform_wall_mm: wall,
        before_volume_cm3: before.volume_cm3,
        after_volume_cm3: None,
        measured_floor_mm: None,
        through_open: false,
        fillet_edge_count: 0,
        sliders_before: before.slider_count,
        sliders_after: before.slider_count,
        safe_draft_before_pct: before.safe_draft_pct,
        safe_draft_after_pct: before.safe_draft_pct,
        max_exterior_delta_mm: 0.,
        visually_invisible: None,
        before_mold_cny: before.options[0].mold_cost_cny,
        after_mold_cny: before.options[0].mold_cost_cny,
        mold_savings_cny: 0.,
        before_unit_cny: before.options[0].unit_tco_cny,
        after_unit_cny: before.options[0].unit_tco_cny,
        unit_savings_cny: 0.,
        cooling_speedup_pct: None,
        material_savings_pct: 0.,
        safety_factor_before: None,
        safety_factor_after: None,
        strength_evaluated: false,
        strength_pass: false,
        committed_step_path: None,
        occt_verified: false,
        morph_preview: stages,
    };
    if let Some((finished, m, delta, after)) = verified {
        report.geometry_verified = true;
        report.finished_mesh_sha256 = Some(m.finished_sha256);
        report.before_volume_cm3 = m.volume_before_mm3 / 1000.;
        report.after_volume_cm3 = Some(m.volume_after_mm3 / 1000.);
        report.measured_floor_mm = m.wall_after_mm;
        report.through_open = m.through_open;
        report.fillet_edge_count = m.radii.len();
        report.sliders_after = after.slider_count;
        report.safe_draft_after_pct = after.safe_draft_pct;
        report.max_exterior_delta_mm = delta;
        report.after_mold_cny = after.options[0].mold_cost_cny;
        report.mold_savings_cny = two(report.before_mold_cny - report.after_mold_cny);
        report.after_unit_cny = after.options[0].unit_tco_cny;
        report.unit_savings_cny = two(report.before_unit_cny - report.after_unit_cny);
        report.material_savings_pct = two(100. * (1. - m.volume_after_mm3 / m.volume_before_mm3));
        return Ok((report, Some(finished)));
    }
    Ok((report, None))
}
