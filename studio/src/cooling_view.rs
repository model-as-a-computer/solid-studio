//! Map thermal channels, ejection positions and complete HEX8 displacements into
//! the very same frame as the selected part. No geometry is synthesized on error.
use super::{push_oval_bead_tube, BvhEjectorPin, MoldComputedMetrics, WarpageDisplayMode};
use crate::state::CoolingReport;
use serde_json::Value;
fn n(v: &Value, id: &str) -> f32 {
    v[id].as_f64().unwrap_or_default() as f32
}
fn xyz(a: &Value) -> [f32; 3] {
    [0, 1, 2].map(|i: usize| a[i].as_f64().unwrap_or_default() as f32)
}
fn world(p: [f32; 3], origin: [f32; 3], scale: f32) -> [f32; 3] {
    [
        (p[0] - origin[0]) / scale,
        (p[2] - origin[2]) / scale,
        (origin[1] - p[1]) / scale,
    ]
}

pub(super) fn solved_metrics(r: &CoolingReport<'_>) -> MoldComputedMetrics {
    MoldComputedMetrics {
        coolant_in_c: n(r.cycle, "coolant_inlet_c"),
        coolant_out_c: n(r.cycle, "coolant_outlet_c"),
        hotspot_temp_c: n(r.cycle, "mold_wall_max_c"),
        straight_cycle_s: n(&r.packing["straight"], "total_cycle_s"),
        conformal_cycle_s: n(&r.packing["conformal"], "total_cycle_s"),
        cycle_saved_pct: n(r.packing, "cycle_reduction_pct").round() as i32,
        tolerance_mm: n(r.warp, "tolerance_mm"),
        warpage_pass: r.warp["pass"] == true,
        warpage_mm: n(r.warp, "max_warpage_mm"),
        undercut_area_mm2: n(r.pins, "projected_undercut_area_mm2"),
        demold_force_kn: n(r.pins, "demold_force_kn"),
        max_pin_stress_mpa: r.pins["ejector_pins"]
            .as_array()
            .into_iter()
            .flatten()
            .map(|p| n(p, "stress_mpa"))
            .fold(0.0_f32, f32::max),
        whitening_risk_count: n(r.pins, "whitening_risk_count") as u32,
        punching_risk_count: n(r.pins, "punching_risk_count") as u32,
        pin_layout_pass: r.pins["pin_layout_pass"] == true,
        direct_pull_clear: r.pins["direct_pull_clear"] == true,
    }
}

pub(super) fn solved_ejectors(r: &CoolingReport<'_>, origin: [f32; 3], scale: f32) -> Vec<BvhEjectorPin> {
    r.pins["ejector_pins"]
        .as_array()
        .into_iter()
        .flatten()
        .map(|p| BvhEjectorPin {
            pos_world: world([n(p, "x"), n(p, "y"), n(p, "z")], origin, scale),
            stress_mpa: n(p, "stress_mpa"),
            whitening_risk: p["whitening_risk"] == true || p["punching_risk"] == true,
        })
        .collect()
}

pub(super) fn solved_channels(c: &Value, origin: [f32; 3], scale: f32) -> (Vec<f32>, Vec<u32>, [f32; 3]) {
    let mut v = Vec::new();
    let mut i = Vec::new();
    let mut anchor = [0.; 3];
    let inlet = n(c, "coolant_inlet_c");
    let delta = (n(c, "coolant_outlet_c") - inlet).max(0.01);
    for channel in c["channels"].as_array().into_iter().flatten() {
        let r = n(channel, "diameter_mm") * 0.5 / scale;
        let Some(points) = channel["points"].as_array() else {
            continue;
        };
        for pair in points.windows(2) {
            let a = world(xyz(&pair[0]["pos_mm"]), origin, scale);
            let b = world(xyz(&pair[1]["pos_mm"]), origin, scale);
            if a[1] > anchor[1] {
                anchor = a;
            }
            let t = ((n(&pair[0], "temp_c") + n(&pair[1], "temp_c")) * 0.5 - inlet) / delta;
            if a != b {
                push_oval_bead_tube(&mut v, &mut i, a, b, r, r, 0., t.clamp(0., 1.));
            }
        }
    }
    (v, i, anchor)
}

// Interpolate the same converged HEX8 field used in assembly fit. A
// reversed vector visualizes a correction direction only.
pub(super) fn warped_part(
    raw: &[f32],
    indices: &[u32],
    warp: &Value,
    origin: [f32; 3],
    scale: f32,
    display: WarpageDisplayMode,
) -> Option<(Vec<f32>, Vec<u32>, [f32; 3])> {
    let grid: solid_domain::fit_field::ThermalGrid =
        serde_json::from_value(warp["displacement_field"].clone()).ok()?;
    if !grid.valid() || !(scale > 0.) || raw.is_empty() || raw.len() % 8 != 0 {
        return None;
    }
    let factor = match display {
        WarpageDisplayMode::Actual1x => 1.,
        WarpageDisplayMode::Amplified5x => 5.,
        WarpageDisplayMode::Compensated => -1.,
    };
    let mut out = raw.to_vec();
    let mut anchor = [0.; 3];
    let mut peak = -1.;
    let max = n(warp, "max_warpage_mm").max(1e-8);
    for vertex in out.chunks_exact_mut(8) {
        let p = [
            origin[0] + scale * vertex[0],
            origin[1] - scale * vertex[2],
            origin[2] + scale * vertex[1],
        ];
        let u = grid.displacement(p.map(f64::from))?.map(|x| x as f32);
        let d = world(u, [0.; 3], scale);
        for j in 0..3 {
            vertex[j] += d[j] * factor;
        }
        let mag = (u[0] * u[0] + u[1] * u[1] + u[2] * u[2]).sqrt();
        vertex[7] = (mag / max).clamp(0., 1.);
        if mag > peak {
            peak = mag;
            anchor = [vertex[0], vertex[1], vertex[2]];
        }
    }
    Some((out, indices.to_vec(), anchor))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn viewport_and_fit_have_identical_thermal_displacements() {
        use solid_domain::fit_field::ThermalGrid;
        let grid = ThermalGrid {
            origin: [12., 24., -4.],
            pitch: [2., 4., 8.],
            dimensions: [1; 3],
            active: vec![true],
            vectors: (0..8)
                .map(|i| {
                    [
                        0.02 * (i % 2) as f64,
                        0.1 * ((i >> 1) % 2) as f64,
                        0.04 * (i / 4) as f64,
                    ]
                })
                .collect(),
            residual: 1e-8,
            cooling: "straight".into(),
        };
        let mut data = serde_json::json!({"max_warpage_mm":0.12,"displacement_field":grid});
        let raw = [0.25, 1.5, -0.5, 0., 0., 1., 0., 0.];
        for (mode, mult) in [
            (WarpageDisplayMode::Actual1x, 1.),
            (WarpageDisplayMode::Amplified5x, 5.),
            (WarpageDisplayMode::Compensated, -1.),
        ] {
            let (v, _, _) = warped_part(&raw, &[0], &data, [12., 24., -4.], 2., mode).unwrap();
            let d = grid.displacement([12.5, 25., -1.]).unwrap();
            for (i, x) in [d[0], d[2], -d[1]].iter().enumerate() {
                assert!((v[i] - raw[i] - mult * (*x as f32) / 2.).abs() < 1e-6);
            }
        }
        data["displacement_field"]["active"][0] = serde_json::json!(false);
        assert!(warped_part(
            &raw,
            &[0],
            &data,
            [12., 24., -4.],
            2.,
            WarpageDisplayMode::Actual1x
        )
        .is_none());
    }
}
