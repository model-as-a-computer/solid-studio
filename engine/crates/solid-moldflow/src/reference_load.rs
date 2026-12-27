//! Pressure quadrature on the legacy M02 preview. The pressure field is
//! linear in remaining flow distance at constant nominal front speed.
//! Its integral over projected area has units MPa * mm² = N.
use super::{ClampingTimePoint, ShellMesh};

/// Return filled area fraction and mean positive part of phase minus
/// arrival over a triangle. These are the exact integrals for linear
/// interpolation between its vertices. Equal arrival times are allowed.
fn positive([a, b, c]: [f64; 3], t: f64) -> (f64, f64) {
    if t >= c {
        return (1., (t - (a + b + c) / 3.).max(0.));
    }
    if t <= a {
        return (0., 0.);
    }
    if t <= b {
        let area = (t - a).powi(2) / ((b - a) * (c - a));
        (area, area * (t - a) / 3.)
    } else {
        let dry = (c - t).powi(2) / ((c - a) * (c - b));
        (1. - dry, (t - (a + b + c) / 3. + dry * (c - t) / 3.).max(0.))
    }
}

pub(super) fn history(
    mesh: &ShellMesh,
    fracs: &[f64],
    fill_time: f64,
    cavity: f64,
    runner: f64,
) -> Vec<ClampingTimePoint> {
    let mut faces = vec![];
    let mut area = 0.;
    for tri in &mesh.triangles {
        let [a, b, c] = tri.map(|i| mesh.vertices_mm[i as usize]);
        let projected = 0.5 * ((b[0] - a[0]) * (c[1] - a[1]) - (b[1] - a[1]) * (c[0] - a[0])).abs();
        // The reference STL has two skins. Its synthetic substitute is a
        // single-sided tray. Ignore faces parallel to the opening axis.
        let weight = if mesh.synthetic {
            projected
        } else {
            projected * 0.5
        };
        if weight <= 0. {
            continue;
        }
        let mut times = tri.map(|i| fracs[i as usize]);
        times.sort_unstable_by(f64::total_cmp);
        faces.push((times, weight));
        area += weight;
    }
    (0..=24)
        .map(|step| {
            let phase = step as f64 / 24.;
            let mut filled = 0.;
            let mut weighted = 0.;
            for &(times, weight) in &faces {
                let (f, p) = positive(times, phase);
                filled += f * weight;
                weighted += p * weight;
            }
            let force = cavity * weighted / 9806.65;
            let sprue = if step == 0 { 0. } else { cavity * phase + runner };
            ClampingTimePoint {
                time_s: (phase * fill_time * 1000.).round() / 1000.,
                fill_pct: (1000. * filled / area.max(1e-9)).round() / 10.,
                clamping_force_ton: (force * 100.).round() / 100.,
                sprue_pressure_mpa: (sprue * 100.).round() / 100.,
            }
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn pressure_integral_has_no_floor_and_conserves_projected_force() {
        assert_eq!(positive([0., 0., 0.], 0.5), (1., 0.5));
        let (a, p) = positive([0., 0.5, 1.], 0.5);
        assert_eq!(a, 0.5);
        assert!((p - 1. / 12.).abs() < 1e-12);
        let (a, p) = positive([0., 0., 1.], 0.5);
        assert_eq!(a, 0.75);
        assert!((p - 5. / 24.).abs() < 1e-12);
        let mesh = super::super::build_portable_m02_shell_mesh();
        let arrivals = vec![0.; mesh.vertices_mm.len()];
        for pressure in [0., 0.025, 10., 100.] {
            let curve = history(&mesh, &arrivals, 1., pressure, 1.);
            let end = curve.last().unwrap();
            let expected = pressure * mesh.dims_mm[0] * mesh.dims_mm[1] / 9806.65;
            assert!((end.clamping_force_ton - expected).abs() < 0.01);
            assert_eq!(end.fill_pct, 100.);
        }
    }
}

#[cfg(test)]
mod checks {
    use super::super::{
        build_portable_m02_shell_mesh, default_m02_gate_candidates, solve_fast_flow_with_vertex_fields,
    };

    #[test]
    fn saved_pressures_integrate_to_the_displayed_peak_and_changing_the_label_does_not_change_the_solve() {
        let mesh = build_portable_m02_shell_mesh();
        let mat = crate::materials::find_material("pc_abs").unwrap();
        for mut g in default_m02_gate_candidates() {
            let (r, fields) = solve_fast_flow_with_vertex_fields(&mesh, &mat, &g, 1680.);
            let mut force = 0.;
            for (tri, values) in mesh.triangles.iter().zip(fields.chunks_exact(3)) {
                let [a, b, c] = tri.map(|i| mesh.vertices_mm[i as usize]);
                let area = ((b[0] - a[0]) * (c[1] - a[1]) - (b[1] - a[1]) * (c[0] - a[0])).abs() / 2.;
                force += area * values.iter().map(|v| v[2] as f64).sum::<f64>() / 3.;
            }
            assert!((r.peak_clamping_force_ton - force / 9806.65).abs() < 0.006);
            assert!(r.clamping_curve.windows(2).all(
                |p| p[1].fill_pct >= p[0].fill_pct && p[1].clamping_force_ton >= p[0].clamping_force_ton
            ));
            for vent in &r.vent_locations_mm {
                assert!(mesh.vertices_mm.contains(vent));
            }
            g.id = "G1".into();
            let (other, alt) = solve_fast_flow_with_vertex_fields(&mesh, &mat, &g, 1680.);
            assert_eq!(fields, alt);
            assert_eq!(r.front_cosmetic_weld_line, other.front_cosmetic_weld_line);
            assert_eq!(r.weld_line_count, other.weld_line_count);
            assert_eq!(r.vent_locations_mm, other.vent_locations_mm);
            assert_eq!(r.peak_clamping_force_ton, other.peak_clamping_force_ton);
        }
    }
}
