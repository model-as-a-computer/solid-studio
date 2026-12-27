//! Axis-aligned transverse isotropy in a small-strain engineering Voigt
//! basis. Rotate the material with the very same quarter turn as the slicer.
//! In-plane properties are unchanged. Scale shear terms on the two planes
//! containing the print normal. This is a fully dense continuum screen.
use super::isotropic_d_matrix;
use solid_domain::layer_strength::{LayerModel, TRACTION};

/// D = Q D_iso Q preserves symmetry and positive strain energy.
/// Thus S = Q^-1 S_iso Q^-1, so E_i = E q_i^2 and nu_ij = nu q_i/q_j.
/// The same six coefficients are used for the CalculiX deck.
fn scales(model: &LayerModel) -> [f64; 6] {
    let [axis, u, v] = TRACTION[model.build_axis];
    let mut q = [1.; 6];
    q[axis] = model.modulus_ratio.sqrt();
    q[u] = model.shear_ratio.sqrt();
    q[v] = q[u];
    q
}
pub(super) fn stiffness(e: f64, nu: f64, model: Option<&LayerModel>) -> [[f64; 6]; 6] {
    let mut d = isotropic_d_matrix(e, nu);
    if let Some(m) = model {
        let q = scales(m);
        for (i, row) in d.iter_mut().enumerate() {
            for (j, a) in row.iter_mut().enumerate() {
                *a *= q[i] * q[j];
            }
        }
    }
    d
}

pub(super) fn elastic(e: f64, nu: f64, model: Option<&LayerModel>) -> String {
    let Some(m) = model else {
        return format!("*ELASTIC\n{e:.10}, {nu:.6}\n");
    };
    let q = scales(m);
    let g = e / (2. * (1. + nu));
    let v = [
        e * q[0] * q[0],
        e * q[1] * q[1],
        e * q[2] * q[2],
        nu * q[0] / q[1],
        nu * q[0] / q[2],
        nu * q[1] / q[2],
        g * q[3] * q[3],
        g * q[5] * q[5],
        g * q[4] * q[4],
    ];
    let row = v[..8]
        .iter()
        .map(|a| format!("{a:.10}"))
        .collect::<Vec<_>>()
        .join(", ");
    format!("*ELASTIC, TYPE=ENGINEERING CONSTANTS\n{row}\n{:.10}\n", v[8])
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::bvh_undercut::append_box_tris;
    use crate::structural_fea::*;
    use solid_domain::layer_strength::{STIFFNESS, STRENGTH};

    #[test]
    fn uniaxial_and_shear_patch_tests_in_all_three_build_directions() {
        for (axis, angle, span) in [
            (0, 90, [80., 14., 4.]),
            (1, 90, [14., 80., 4.]),
            (2, 0, [80., 14., 4.]),
        ] {
            let model = LayerModel::new(span, angle).unwrap();
            assert_eq!(model.build_axis, axis);
            let e = 2300.;
            let nu = 0.36;
            let matrix = stiffness(e, nu, Some(&model));
            for i in 0..6 {
                for j in 0..6 {
                    assert_eq!(matrix[i][j], matrix[j][i]);
                }
                let mut strain = [0.; 6];
                let mut sigma = [0.; 6];
                sigma[i] = 1.;
                let normal = i < 3;
                let layer = TRACTION[axis].contains(&i);
                if normal {
                    let modulus = |j| if axis == j { e * STIFFNESS } else { e };
                    for j in 0..3 {
                        strain[j] = if j == i {
                            1. / modulus(i)
                        } else {
                            -nu / (modulus(i) * modulus(j)).sqrt()
                        };
                    }
                } else {
                    strain[i] = 2. * (1. + nu) / e / if layer { STIFFNESS } else { 1. };
                }
                for (row, target) in matrix.iter().zip(sigma) {
                    let actual = row.iter().zip(strain).map(|(a, b)| a * b).sum::<f64>();
                    assert!((actual - target).abs() < 1e-10, "axis {axis} column {i}");
                }
                let traction = if !layer {
                    0.
                } else if normal {
                    1.
                } else {
                    3f64.sqrt()
                };
                assert!((model.equivalent(&sigma) - traction).abs() < 1e-10);
            }
        }
    }

    #[test]
    fn orthotropic_beams_follow_the_slicer_and_the_load_axis() {
        let dir = crate::case_directory(&std::env::temp_dir(), "orthotropic").unwrap();
        let mut long = None;
        let mat = Spec::default().materials.base(ProcessKind::Fdm).unwrap();
        for (i, (span, fixed)) in [([80., 14., 4.], "min_x"), ([14., 80., 4.], "min_y")]
            .into_iter()
            .enumerate()
        {
            let mut tris = vec![];
            append_box_tris(&mut tris, [0.; 3], span);
            let grid = prepare_hex_grid(&TriMeshMm::from_tris(tris).unwrap()).unwrap();
            let mut values = [0.; 4];
            for (index, deg) in [0, 90].into_iter().enumerate() {
                let load = 0.25;
                let case = Case {
                    fdm_orientation_deg: deg,
                    fixed: Face::endpoint(fixed),
                    ..Case::default()
                };
                let mut result = solve_structural_fea_on_grid(
                    &grid,
                    "beam",
                    "beam",
                    &mat,
                    load,
                    "-z",
                    fixed,
                    true,
                    Some(&dir),
                    0,
                    Some(&case),
                    2.5,
                )
                .unwrap();
                assert!(result.valid_strength("fdm", span, deg));
                assert!(!result.valid_strength("fdm", span, 90 - deg));
                let layers = result.layer_model.as_ref().unwrap();
                assert_eq!(layers.build_axis, if deg == 0 { 2 } else { i });
                let stiffness_factor = if deg == 0 { 1. } else { STIFFNESS };
                let beam =
                    4. * load * 80f64.powi(3) / (mat.modulus_mpa * stiffness_factor * 14. * 4f64.powi(3));
                assert!(
                    (result.max_disp_mm / beam - 1.).abs() < 0.12,
                    "{span:?} {deg} deg deflection {} vs theory {beam}",
                    result.max_disp_mm
                );
                let sigma = 6. * load * 80. / (14. * 4. * 4.);
                assert!(
                    (result.max_von_mises_mpa / sigma - 1.).abs() < 0.26,
                    "stress {} vs theory {sigma}",
                    result.max_von_mises_mpa
                );
                if deg == 90 {
                    assert!(layers.max_traction_mpa > result.max_von_mises_mpa * STRENGTH);
                    assert!(
                        (result.min_fos * layers.max_traction_mpa / mat.yield_mpa - STRENGTH).abs() < 1e-7
                    );
                }
                if crate::calculix::configured().is_some() {
                    let ccx = result.displacement_check.as_ref().unwrap();
                    assert_eq!(ccx.nodes_checked, result.node_count);
                    assert!(ccx.max_vector_error_mm <= ccx.comparison_limit_mm);
                    eprintln!("axis {} · {deg}° · {:.6} mm · theory {beam:.6} mm · FoS {:.4} · CCX {} nodes · max delta {:.4e} mm",
                        layers.build_axis,result.max_disp_mm,result.min_fos,ccx.nodes_checked,ccx.max_vector_error_mm);
                }
                values[index] = result.max_disp_mm;
                values[index + 2] = result.min_fos;
                result.layer_model.as_mut().unwrap().strength_ratio = 0.90;
                assert!(!result.valid_strength("fdm", span, deg));
            }
            assert!(values[1] > 1.50 * values[0]);
            if let Some(prior) = long {
                let prior: [f64; 4] = prior;
                assert!(
                    (0..4).all(|k| (values[k] / prior[k] - 1.).abs() < 0.005),
                    "{prior:?} vs {values:?}"
                );
            }
            long = Some(values);
        }
        std::fs::remove_dir_all(dir).unwrap();
    }
}
