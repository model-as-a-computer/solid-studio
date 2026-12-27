//! Mold opening screen and cost comparison.
use super::{load_triangles_mm, norm3, round1, round2};
use solid_domain::{
    MoldCavityOption, MoldDemoldOption, MoldDemoldReport, MoldSteelOption, PartGeometryMetrics,
    SliderCluster,
};
use solid_ingest::assembly::compute_part_metrics;
use solid_moldflow::bvh_undercut::{MeshBvh, TriMeshMm};
use std::path::Path;

// =============================================================================
// Tool 40: `mold_analyze_demold` (ADR-17 View A)
// =============================================================================

struct AxisDemoldEval {
    axis_name: &'static str,
    safe_pct: f64,
    risk_pct: f64,
    undercut_pct: f64,
    parting_coord_mm: f32,
    sliders: Vec<SliderCluster>,
    ejectors_xy_mm: Vec<[f32; 2]>,
}

fn eval_axis_demold(
    mesh: &TriMeshMm,
    bvh: &MeshBvh<'_>,
    metrics: &PartGeometryMetrics,
    axis_idx: usize,
    steel_mult: f64,
) -> AxisDemoldEval {
    let axis_name = match axis_idx {
        0 => "x",
        1 => "y",
        _ => "z",
    };
    let u_idx = (axis_idx + 1) % 3;
    let v_idx = (axis_idx + 2) % 3;
    let bmin = [
        metrics.bbox_min_mm[0] as f64,
        metrics.bbox_min_mm[1] as f64,
        metrics.bbox_min_mm[2] as f64,
    ];
    let bmax = [
        metrics.bbox_max_mm[0] as f64,
        metrics.bbox_max_mm[1] as f64,
        metrics.bbox_max_mm[2] as f64,
    ];
    let h_span = bmax[axis_idx] - bmin[axis_idx];
    let mut pull = [0.; 3];
    pull[axis_idx] = 1.;
    let blocked = bvh.pull_obstruction(pull);
    let total_area = mesh.surface_area_mm2();
    let mut safe_area = 0.;
    let mut undercut_area = 0.;

    // 4 radial quadrants in the (u, v) plane around part centroid for spatial undercut slider clustering
    let mut quad_area = [0.0_f64; 4];
    let mut quad_cen = [[0.0_f64; 3]; 4];
    let mut quad_dir = [[0.0_f64; 3]; 4];
    let part_cen = [
        metrics.centroid_mm[0] as f64,
        metrics.centroid_mm[1] as f64,
        metrics.centroid_mm[2] as f64,
    ];
    for (i, patch) in blocked.iter().enumerate() {
        let normal = mesh.normals[i];
        let draft = normal[axis_idx].abs().clamp(0., 1.).asin().to_degrees();
        if draft >= 1.5 {
            safe_area += mesh.areas[i] - patch.area_mm2;
        }
        if patch.area_mm2 > 0. {
            undercut_area += patch.area_mm2;
            let du = patch.center_mm[u_idx] - part_cen[u_idx];
            let dv = patch.center_mm[v_idx] - part_cen[v_idx];
            let q = if du.abs() >= dv.abs() {
                if du >= 0.0 {
                    0
                } else {
                    1
                }
            } else if dv >= 0.0 {
                2
            } else {
                3
            };
            quad_area[q] += patch.area_mm2;
            for k in 0..3 {
                quad_cen[q][k] += patch.center_mm[k] * patch.area_mm2;
                quad_dir[q][k] += normal[k] * patch.area_mm2;
            }
        }
    }

    let denom = total_area.max(1e-6);
    let safe_pct = round1((safe_area / denom) * 100.0);
    let undercut_pct = round1((undercut_area / denom) * 100.0);
    let risk_pct = round1((100.0 - safe_pct - undercut_pct).max(0.0));

    let min_cluster_mm2 = 1e-8;
    let mut sliders = Vec::new();
    for q in 0..4 {
        if quad_area[q] >= min_cluster_mm2 {
            let a_cm2 = round2(quad_area[q] / 100.0);
            let cen = [
                (quad_cen[q][0] / quad_area[q]) as f32,
                (quad_cen[q][1] / quad_area[q]) as f32,
                (quad_cen[q][2] / quad_area[q]) as f32,
            ];
            let mut dir = [quad_dir[q][0], quad_dir[q][1], quad_dir[q][2]];
            // Project slider pull perpendicular to mold pull axis
            dir[axis_idx] = 0.0;
            let dl = norm3(dir);
            let pdir = if dl > 1e-6 {
                [
                    (dir[0] / dl) as f32,
                    (dir[1] / dl) as f32,
                    (dir[2] / dl) as f32,
                ]
            } else {
                let mut fallback = [0.0_f32; 3];
                match q {
                    0 => fallback[u_idx] = 1.0,
                    1 => fallback[u_idx] = -1.0,
                    2 => fallback[v_idx] = 1.0,
                    _ => fallback[v_idx] = -1.0,
                }
                fallback
            };
            let scost = round2(((6_500.0 + a_cm2 * 165.0).clamp(7_000.0, 14_500.0)) * steel_mult);
            sliders.push(SliderCluster {
                cluster_id: sliders.len() + 1,
                centroid_mm: cen,
                pull_dir: pdir,
                area_cm2: a_cm2,
                slider_cost_cny: scost,
            });
        }
    }

    // Cross-sectional bounding rectangle at 24 interior planes. Prefer
    // the central plane when the same silhouette persists along the pull.
    const SLABS: usize = 24;
    let mut best = 0.;
    let mut at = bmin[axis_idx] + 0.5 * h_span;
    for slab in 0..SLABS {
        let z = bmin[axis_idx] + (slab as f64 + 0.5) * h_span / SLABS as f64;
        let mut lo = [f64::INFINITY; 2];
        let mut hi = [f64::NEG_INFINITY; 2];
        for t in &mesh.tris {
            for j in 0..3 {
                let (a, b) = (t[j], t[(j + 1) % 3]);
                let dz = b[axis_idx] - a[axis_idx];
                if dz.abs() < 1e-10 {
                    continue;
                }
                let r = (z - a[axis_idx]) / dz;
                if !(0.0..=1.).contains(&r) {
                    continue;
                }
                for (k, axis) in [u_idx, v_idx].into_iter().enumerate() {
                    let v = a[axis] + r * (b[axis] - a[axis]);
                    lo[k] = lo[k].min(v);
                    hi[k] = hi[k].max(v);
                }
            }
        }
        if lo[0] >= hi[0] || lo[1] >= hi[1] {
            continue;
        }
        let area = (hi[0] - lo[0]) * (hi[1] - lo[1]);
        let mid = (bmin[axis_idx] + bmax[axis_idx]) * 0.5;
        if area > best + 1e-8 || ((area - best).abs() < 1e-8 && (z - mid).abs() < (at - mid).abs())
        {
            best = area;
            at = z;
        }
    }
    let parting_coord_mm = round2(at) as f32;

    // XY candidates are meaningful only for Z opening. Discard holes
    // and empty corners. Pin diameter, force and cooling require Tool 49.
    let mut ejectors_xy_mm = Vec::with_capacity(8);
    if axis_idx == 2 {
        for fy in [0.25, 0.75] {
            for fx in [0.18, 0.40, 0.60, 0.82] {
                let x = round2(bmin[0] + fx * (bmax[0] - bmin[0]));
                let y = round2(bmin[1] + fy * (bmax[1] - bmin[1]));
                if bvh.ray_any_hit([x, y, bmin[2] - 1.], pull, 0., h_span + 2., usize::MAX) {
                    ejectors_xy_mm.push([x as f32, y as f32]);
                }
            }
        }
    }

    AxisDemoldEval {
        axis_name,
        safe_pct,
        risk_pct,
        undercut_pct,
        parting_coord_mm,
        sliders,
        ejectors_xy_mm,
    }
}

/// Tool 40: `mold_analyze_demold` — Real mesh draft-angle, parting line, sliders & closed 3-option economics.
pub fn analyze_mold_demold(
    mesh_path: &Path,
    pull_axis_opt: Option<&str>,
    batch_qty: u32,
    mold_steel: &str,
    cavities: u32,
) -> Result<MoldDemoldReport, String> {
    let tris = load_triangles_mm(mesh_path)?;
    analyze_demold_mesh(
        mesh_path,
        &tris,
        pull_axis_opt,
        batch_qty,
        mold_steel,
        cavities,
    )
}

pub(crate) fn analyze_demold_mesh(
    mesh_path: &Path,
    tris: &[[[f64; 3]; 3]],
    pull_axis_opt: Option<&str>,
    batch_qty: u32,
    mold_steel: &str,
    cavities: u32,
) -> Result<MoldDemoldReport, String> {
    let stem = mesh_path
        .file_stem()
        .map(|s| s.to_string_lossy().to_string())
        .unwrap_or_else(|| "part".to_string());
    let metrics = compute_part_metrics(&tris, &stem, &mesh_path.display().to_string());

    use solid_domain::mold_inputs::{MoldVariant, ToolMetal};
    if !(1..=1_000_000).contains(&batch_qty) || !(1..=2).contains(&cavities) {
        return Err("Unsupported batch or cavity count".into());
    }
    let batch = batch_qty;
    let cav = cavities;
    let (steel_norm, metal) = match mold_steel.trim().to_ascii_lowercase().as_str() {
        "p20" => ("p20", ToolMetal::P20),
        "s718h" | "718h" | "steel" => ("s718h", ToolMetal::Steel718H),
        "al7075" | "7075" => ("al7075", ToolMetal::Alu7075),
        _ => return Err("Unknown tooling alloy".into()),
    };
    let mesh = TriMeshMm::from_tris(tris.to_vec())?;
    let bvh = MeshBvh::build(&mesh);
    let steel_mult = metal.price_factor();
    let (auto_selected, chosen) = if let Some(ax) = pull_axis_opt {
        let idx = match ax.trim().to_ascii_lowercase().as_str() {
            "x" => 0,
            "y" => 1,
            "z" => 2,
            _ => return Err("Unknown pull direction".into()),
        };
        (
            false,
            eval_axis_demold(&mesh, &bvh, &metrics, idx, steel_mult),
        )
    } else {
        let mut evals = [
            eval_axis_demold(&mesh, &bvh, &metrics, 0, steel_mult),
            eval_axis_demold(&mesh, &bvh, &metrics, 1, steel_mult),
            eval_axis_demold(&mesh, &bvh, &metrics, 2, steel_mult),
        ];
        evals.sort_by(|a, b| {
            a.sliders
                .len()
                .cmp(&b.sliders.len())
                .then_with(|| {
                    a.undercut_pct
                        .partial_cmp(&b.undercut_pct)
                        .unwrap_or(std::cmp::Ordering::Equal)
                })
                .then_with(|| {
                    a.risk_pct
                        .partial_cmp(&b.risk_pct)
                        .unwrap_or(std::cmp::Ordering::Equal)
                })
        });
        (true, evals.into_iter().next().unwrap())
    };

    // Use the same planning schedule as Allocate and the DFM ledger.
    // Compare every alloy and cavity count on the same M-A tooling
    // basis. Do not infer a tooling credit from a mesh change alone.
    let resin = solid_ingest::resins::find_resin_by_id("pc_abs");
    let part = solid_domain::pricing::Part::from(&metrics);
    let quote = |tool: ToolMetal, n: u8, variant: MoldVariant| {
        let rates = part.mold(
            resin.density_g_cm3 as f64,
            resin.cost_cny_per_kg as f64,
            tool,
            n,
            true,
            variant,
        );
        let (total, paid) = rates.quote(batch as f64);
        (paid, rates.piece, total)
    };
    let (ma_mold, ma_piece, ma_unit) = quote(metal, cav as u8, MoldVariant::WithSliders);
    let (mb_mold, mb_piece, mb_unit) = quote(metal, cav as u8, MoldVariant::PassThrough);
    let (mc_mold, mc_piece, mc_unit) = quote(metal, cav as u8, MoldVariant::Lifter);
    let sliders_cost = ma_mold - mb_mold;
    let lifter_cost = mc_mold - mb_mold;
    let mut slider_clusters = chosen.sliders;
    let slider_count = slider_clusters.len();
    // Distribute the fixed reserve over detected side actions without
    // adding it to the total a second time. Reconcile the last cent.
    let weight = slider_clusters
        .iter()
        .map(|s| s.slider_cost_cny)
        .sum::<f64>();
    let mut remaining = sliders_cost;
    for (index, c) in slider_clusters.iter_mut().enumerate() {
        c.slider_cost_cny = if index + 1 == slider_count {
            remaining
        } else {
            round2(sliders_cost * c.slider_cost_cny / weight)
        };
        remaining = round2(remaining - c.slider_cost_cny);
    }
    let base_lead = match steel_norm {
        "p20" => 20,
        "s718h" => 26,
        _ => 12,
    };
    let options = vec![
        MoldDemoldOption {
            option_id: "M-A".to_string(),
            label: if slider_count > 0 {
                format!("保留原始侧孔 + {} 组侧滑块抽芯", slider_count)
            } else {
                "保留原形 · 含侧抽预算预留".to_string()
            },
            recommended: slider_count == 0,
            slider_count,
            lifter_count: 0,
            mold_cost_cny: ma_mold,
            piece_cost_cny: ma_piece,
            unit_tco_cny: ma_unit,
            savings_vs_ma_mold_cny: 0.0,
            savings_vs_ma_unit_cny: 0.0,
            lead_time_days: base_lead + (slider_count as u32) * 3,
            rationale: if slider_count > 0 {
                format!(
                    "外观零改动，需增加 {} 组侧向滑块（+¥{:.0} 模费）",
                    slider_count, sliders_cost
                )
            } else {
                format!("当前方向未检出侧抽需求，基线仍含 ¥{sliders_cost:.0} 预留，待模具评审")
            },
        },
        MoldDemoldOption {
            option_id: "M-B".to_string(),
            label: "无侧抽直出预算 · 插穿需另行复核".to_string(),
            recommended: slider_count > 0,
            slider_count: 0,
            lifter_count: 0,
            mold_cost_cny: mb_mold,
            piece_cost_cny: mb_piece,
            unit_tco_cny: mb_unit,
            savings_vs_ma_mold_cny: round2(ma_mold - mb_mold),
            savings_vs_ma_unit_cny: round2(ma_unit - mb_unit),
            lead_time_days: base_lead,
            rationale: format!(
                "侧抽候选 {} 组，确认能直出后可取消预留 ¥{:.0}",
                slider_count,
                round2(ma_mold - mb_mold)
            ),
        },
        MoldDemoldOption {
            option_id: "M-C".to_string(),
            label: "阶梯分型 + 1 组斜顶脱模".to_string(),
            recommended: false,
            slider_count: 0,
            lifter_count: 1,
            mold_cost_cny: mc_mold,
            piece_cost_cny: mc_piece,
            unit_tco_cny: mc_unit,
            savings_vs_ma_mold_cny: round2(ma_mold - mc_mold),
            savings_vs_ma_unit_cny: round2(ma_unit - mc_unit),
            lead_time_days: base_lead + 2,
            rationale: format!(
                "以 1 组内部斜顶（¥{:.0}）替代外置滑块，结构更紧凑",
                lifter_cost
            ),
        },
    ];

    let steel_comparison = [
        ("al7075", "7075 航空铝模", ToolMetal::Alu7075, 12_u32),
        ("p20", "P20 预硬钢模", ToolMetal::P20, 20_u32),
        ("s718h", "718H 镜面钢模", ToolMetal::Steel718H, 26_u32),
    ]
    .into_iter()
    .map(|(sid, lbl, alloy, days)| {
        let (tool, _, unit) = quote(alloy, cav as u8, MoldVariant::WithSliders);
        MoldSteelOption {
            steel_id: sid.to_string(),
            label: lbl.to_string(),
            shot_life: alloy.shots(),
            mold_multiplier: alloy.price_factor(),
            mold_cost_cny: tool,
            unit_tco_cny: unit,
            lead_time_days: days,
        }
    })
    .collect();
    let (mold_1c, base_piece_1cav, unit_1) = quote(metal, 1, MoldVariant::WithSliders);
    let (mold_2c, piece_2c, unit_2) = quote(metal, 2, MoldVariant::WithSliders);
    let cavities_comparison = vec![
        MoldCavityOption {
            cavities: 1,
            mold_cost_cny: mold_1c,
            piece_cost_cny: base_piece_1cav,
            unit_tco_cny: unit_1,
            throughput_multiplier: 1.0,
        },
        MoldCavityOption {
            cavities: 2,
            mold_cost_cny: mold_2c,
            piece_cost_cny: piece_2c,
            unit_tco_cny: unit_2,
            throughput_multiplier: 2.0,
        },
    ];

    Ok(MoldDemoldReport {
        mesh_path: mesh_path.display().to_string(),
        pull_axis: chosen.axis_name.to_string(),
        auto_selected_axis: auto_selected,
        bbox_min_mm: metrics.bbox_min_mm,
        bbox_max_mm: metrics.bbox_max_mm,
        bbox_size_mm: metrics.bbox_size_mm,
        tri_count: metrics.tri_count,
        volume_cm3: metrics.volume_cm3,
        surface_area_cm2: metrics.surface_area_cm2,
        safe_draft_pct: chosen.safe_pct,
        risk_draft_pct: chosen.risk_pct,
        undercut_pct: chosen.undercut_pct,
        parting_z_mm: chosen.parting_coord_mm,
        slider_count,
        slider_clusters,
        ejector_pins_xy_mm: chosen.ejectors_xy_mm,
        batch_qty: batch,
        mold_steel: steel_norm.to_string(),
        cavities: cav,
        options,
        steel_comparison,
        cavities_comparison,
    })
}
