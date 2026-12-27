//! Discrete resizing on a measured extrusion or panel. Every selectable option is
//! solved on the finished solid with the submitted load case. Unsupported
//! topology can still be inspected, but produces no selectable option.
use super::*;
use solid_domain::WallVerification;
use solid_geometry::dfm::wall::{self, Form, Recipe};

/// Geometry and reference field are shared only for the very same cross
/// section, boundary and normalized constitutive matrix. E scales displacements inversely.
#[derive(Clone)]
struct Trial {
    geometry: wall::Measurement,
    reference: FeaLoadReport,
    area: f64,
    span: [f64; 3],
}
fn solve(
    raw: &PreparedHexGrid,
    recipe: Recipe,
    spec: &Spec,
    req: &FeaSizeWallAnisotropicRequest<'_>,
    mut reference: MaterialEntry50,
    base: &FeaLoadReport,
) -> Result<Trial, String> {
    let (next, geometry) = wall::build(&raw.triangles, recipe)?;
    let boundary = mechanics::rebind(&raw.triangles, &next, &geometry, &spec.boundary)?;
    let part = TriMeshMm::from_tris(next.iter().map(|t| t.map(|p| p.map(f64::from))).collect())?;
    let mut grid = prepare_hex_grid(&part)?;
    grid.capture_surface = next.len() <= 4096;
    reference.modulus_mpa = 10000.;
    let field = solve_structural_fea_on_grid(
        &grid,
        &geometry.finished_sha256,
        req.part_id,
        &reference,
        req.load_n,
        &boundary.force_axis,
        "auto_root",
        false,
        None,
        0,
        Some(&boundary),
        req.target_fos,
    )?;
    if (boundary.fixed == Face::Auto && field.fixed_end != base.fixed_end)
        || (boundary.loaded == Face::Auto && field.load_face != base.load_face)
    {
        return Err("自动约束端随改形改变，请指定固定端和施力端".into());
    }
    Ok(Trial {
        geometry,
        reference: field,
        area: part.surface_area_mm2(),
        span: part.span_mm(),
    })
}

pub(super) fn evaluate(
    specs: &[SizingProcessSpec],
    raw: &PreparedHexGrid,
    req: &FeaSizeWallAnisotropicRequest<'_>,
    setup: &Spec,
    base: &FeaLoadReport,
) -> Result<(Vec<FeaProcessSizingOption>, [f64; 2], [f64; 2]), String> {
    let mut cache = HashMap::new();
    let mut baseline = HashMap::from([((36, None), (base.max_disp_mm, base.min_fos))]);
    let mut original_fos = [0.; 2];
    let mut original_deflection = [0.; 2];
    let supported = wall::form(&raw.triangles);
    let mut options = vec![];
    for sp in specs {
        let target = req.target_fos;
        let limit = req.max_deflection_mm;
        let material = setup
            .materials
            .base(sp.process)
            .expect("grade checked when assembling sizing specs");
        let nu = match material.category.as_str() {
            "metal_ref" => 33,
            "elastomer" => 44,
            _ => 36,
        };
        let angle = (sp.process == ProcessKind::Fdm).then_some(sp.print_orientation_deg as u16);
        let key = (nu, angle);
        let mut trial_setup = setup.clone();
        if let Some(deg) = angle {
            trial_setup.boundary.fdm_orientation_deg = deg;
        }
        if !baseline.contains_key(&key) {
            let mut reference = material.clone();
            reference.modulus_mpa = 10000.;
            let f = solve_structural_fea_on_grid(
                raw,
                "input",
                req.part_id,
                &reference,
                req.load_n,
                &trial_setup.boundary.force_axis,
                "auto_root",
                false,
                None,
                0,
                Some(&trial_setup.boundary),
                req.target_fos,
            )?;
            baseline.insert(key, (f.max_disp_mm, f.min_fos));
        }
        let (original_disp, original_factor) = baseline[&key];
        let strength = sp.base_yield_mpa
            * if angle.is_some() {
                1.
            } else {
                sp.constitutive_strength_factor
            };
        let modulus = sp.base_modulus_mpa
            * if angle.is_some() {
                1.
            } else {
                sp.constitutive_modulus_factor
            };
        if let Some(deg) = angle {
            let i = usize::from(deg != 0);
            original_fos[i] = original_factor;
            original_deflection[i] = original_disp * 10000. / modulus;
        }
        let mut selected = None;
        let mut last_problem = String::new();
        // Search in increasing 0.2 mm increments, testing the unreinforced
        // solid first. At most two webs, 58% width, using the available depth.
        let lo = (sp.wall_min_mm * 10.).round() as u32;
        let hi = (sp.wall_max_mm * 10.).round() as u32;
        let mut values = (lo..hi).step_by(2).chain([hi]);
        let form = supported.as_ref();
        if let Err(e) = form {
            last_problem = e.clone();
        }
        'search: while let (Ok(f), Some(x)) = (form, values.next()) {
            let t = x as f32 * 0.1;
            for reinforce in [false, true] {
                if reinforce && (!sp.allow_ribs || f.panel()) {
                    continue;
                }
                let n = if !reinforce {
                    0
                } else if raw.span_mm[0].max(raw.span_mm[1]) > 90. {
                    2
                } else {
                    1
                };
                let mut h = if n == 0 { 0. } else { 2.5 * t };
                if *f == Form::OpenPocket {
                    h = h.min(raw.span_mm[2] as f32 - t - 0.2);
                }
                let w = if n == 0 { 0. } else { (t * 58.).round() / 100. };
                if n > 0 && h < 0.5 {
                    continue;
                }
                let r = Recipe {
                    thickness_mm: t,
                    ribs: n,
                    rib_width_mm: w,
                    rib_height_mm: h,
                };
                let trial = cache
                    .entry((x, n, key))
                    .or_insert_with(|| solve(raw, r, &trial_setup, req, material.clone(), base));
                match trial {
                    Err(e) => {
                        last_problem = e.clone();
                        continue;
                    }
                    Ok(item) => {
                        let factor = if angle.is_some() {
                            item.reference.min_fos
                        } else {
                            strength / item.reference.max_von_mises_mpa
                        };
                        let displacement = item.reference.max_disp_mm * 10000. / modulus;
                        let passes = factor >= target && displacement <= limit;
                        let rank = (factor / target).min(limit / displacement);
                        if passes || selected.as_ref().is_none_or(|(best, _)| rank > *best) {
                            selected = Some((rank, item.clone()));
                        }
                        if passes {
                            break 'search;
                        }
                    }
                }
            }
        }
        let mut result = FeaProcessSizingOption {
            verification: None,
            process: sp.process,
            process_label_zh: sp.process_label_zh.into(),
            material_id: sp.material_id.clone(),
            material_label_zh: sp.material_label_zh.clone(),
            print_orientation_deg: sp.print_orientation_deg,
            orientation_label_zh: sp.orientation_label_zh.into(),
            constitutive_factor: sp.constitutive_strength_factor,
            min_wall_mm: 0.,
            recommended_ribs: None,
            mass_g: 0.,
            safety_factor: 0.,
            max_deflection_mm: 0.,
            max_von_mises_mpa: 0.,
            unit_cost_cny: 0.,
            passed: false,
            recommended: false,
            elimination_reason: Some(last_problem.clone()),
            rationale_zh: last_problem,
        };
        if let Some((_, trial)) = selected {
            let mut field = trial.reference;
            let geometry = trial.geometry;
            let r = geometry.recipe;
            let volume = geometry.finished_volume_mm3 / 1000.;
            let mass = volume * sp.density_g_cm3;
            field.material_id = sp.material_id.clone();
            field.material_name_zh = sp.material_label_zh.clone();
            field.recommended_process = sp.process.as_str().into();
            field.yield_mpa = strength;
            field.modulus_mpa = modulus;
            field.mass_g = mass;
            field.min_fos = field.safety_factor();
            field.max_disp_mm *= 10000. / modulus;
            for d in field.vertex_displacements_mm.iter_mut().flatten().flatten() {
                *d *= (10000. / modulus) as f32;
            }
            for sample in &mut field.stress_samples {
                sample.disp_mm = sample.disp_mm.map(|x| x * (10000. / modulus) as f32);
            }
            result.passed = field.min_fos >= target && field.max_disp_mm <= limit;
            field.verdict = if field.min_fos < 1. {
                "FRACTURE_RISK"
            } else if result.passed {
                "PASS"
            } else {
                "WARNING"
            }
            .into();
            result.min_wall_mm = round2(geometry.after_mm as f64);
            result.safety_factor = field.min_fos;
            result.max_von_mises_mpa = field.max_von_mises_mpa;
            result.max_deflection_mm = field.max_disp_mm;
            result.mass_g = mass;
            result.unit_cost_cny = estimate_sized_process_cost_cny(
                sp.process,
                volume,
                trial.span.iter().product::<f64>() / 1000.,
                trial.area / 100.,
                mass,
                sp.cost_cny_per_kg,
                req.batch_qty,
            );
            let mode = geometry.form.label();
            if r.ribs > 0 {
                let c = &geometry.rib_centers;
                let spacing = if c.len() > 1 {
                    (c[0][0] - c[1][0]).hypot(c[0][1] - c[1][1])
                } else {
                    0.
                };
                result.recommended_ribs = Some(FeaRibSpec {
                    count: r.ribs as usize,
                    thickness_mm: r.rib_width_mm as f64,
                    height_mm: r.rib_height_mm as f64,
                    spacing_mm: spacing as f64,
                    anti_sink_ratio: (r.rib_width_mm / r.thickness_mm) as f64,
                });
            }
            result.rationale_zh = format!(
                "{mode} {:.2} mm · {} 条筋 · 静载 {:.2}× / 目标 {:.2}× · 变形 {:.3} / {:.3} mm",
                r.thickness_mm, r.ribs, field.min_fos, target, field.max_disp_mm, limit
            );
            result.elimination_reason = (!result.passed).then(|| result.rationale_zh.clone());
            result.verification = Some(WallVerification {
                geometry,
                response: field,
                original_max_disp_mm: original_disp * (10000. / modulus),
            });
        }
        options.push(result);
    }
    Ok((options, original_fos, original_deflection))
}

/// Evaluate the trilinear nodal displacement at each rendered vertex. If a
/// surface lies outside the resolved cells, omit the deformation drawing.
pub(super) fn sample_surface(grid: &PreparedHexGrid, u: &[f64]) -> Option<Vec<solid_geometry::Triangle>> {
    let step = [grid.dx, grid.dy, grid.dz];
    let surface = grid.trace.as_ref().unwrap_or(&grid.triangles);
    let mut out = Vec::with_capacity(surface.len());
    let mut values = HashMap::new();
    for tri in surface {
        let mut deltas = [[0.; 3]; 3];
        for (v, &p) in tri.iter().enumerate() {
            let key = p.map(f32::to_bits);
            if let Some(prior) = values.get(&key) {
                deltas[v] = *prior;
                continue;
            }
            let cell = grid.elements.iter().find(|c| {
                (0..3).all(|i| {
                    let t = (p[i] as f64 - grid.nodes[c[0]][i]) / step[i];
                    (-1e-5..=1.00001).contains(&t)
                })
            })?;
            let mut disp = [0.; 3];
            for &node in cell {
                let weight = (0..3)
                    .map(|i| 1. - ((p[i] as f64 - grid.nodes[node][i]) / step[i]).abs().min(1.))
                    .product::<f64>();
                for j in 0..3 {
                    disp[j] += weight * u[node * 3 + j];
                }
            }
            deltas[v] = disp.map(|x| x as f32);
            values.insert(key, deltas[v]);
        }
        out.push(deltas);
    }
    Some(out)
}
