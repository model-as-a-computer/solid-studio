//! ADR-17 & ADR-18 Universal Zero-Hardcoding Process Physics & Global Cost Allocator (`v2.1`).
//!
//! Operates purely on ANY arbitrary `.stl` or `SM3D` `.meshbin` triangle mesh and ANY universal
//! `AssemblyGraph` — ZERO product-specific string branches!
//!
//! Implements the pure-Rust physics kernels for MCP Tools 40–45:
//! - Tool 40: `analyze_mold_demold` (draft angles, depth-buffer undercut clustering, parting plane, 3 options)
//! - Tool 41: `simulate_mold_dfm_morph` (sharp dihedral edge fillet scan, draft envelope shift, 4-stage morph)
//! - Tool 42: `analyze_cnc_toolpath` (billet removal, 6-face/oblique 5-axis vs 3-axis setups, concave corners, polyline)
//! - Tool 43: `analyze_sla_orientation` (real 3D mesh tilt rotation 0°/35°/45°, closed layer count, peel area, hollowing, drain holes)
//! - Tool 44: `optimize_assembly_process_mix` (80/20 Pareto allocator, locked atomic units, strength safety redline, 3-curve crossover)
//! - Tool 45: `evaluate_assembly_dfm_delta` (before-vs-after DFM adaptation ledger & safety guardrail verification)

use solid_domain::{CncToolpathOption,CncToolpathReport,MoldCavityOption,MoldDemoldOption,
    MoldDemoldReport,MoldDfmMorphReport,MoldSteelOption,PartGeometryMetrics,
    SlaOrientationOption,SlaOrientationReport,SliderCluster};
use solid_ingest::assembly::compute_part_metrics;
#[cfg(test)]
use std::collections::HashSet;
use std::path::Path;


/// Load triangles in **millimeters (`mm`)** from ANY `SM3D` `.meshbin` (v1 meters or v2 mm) or `.stl` (binary/ASCII).
pub fn load_triangles_mm(path: &Path) -> Result<Vec<[[f64; 3]; 3]>, String> {
    solid_ingest::indexed_mesh::read_mm(path)
}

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
    tris: &[[[f64; 3]; 3]],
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
    let u_span = (bmax[u_idx] - bmin[u_idx]).max(1.0);
    let v_span = (bmax[v_idx] - bmin[v_idx]).max(1.0);
    let h_span = (bmax[axis_idx] - bmin[axis_idx]).max(1.0);

    // 40×40 depth buffer perpendicular to pull axis to detect genuinely occluded/trapped undercut pockets
    const GRID: usize = 40;
    let mut cell_min = vec![f64::MAX; GRID * GRID];
    let mut cell_max = vec![f64::MIN; GRID * GRID];

    struct TriInfo {
        centroid: [f64; 3],
        normal: [f64; 3],
        area_mm2: f64,
        draft_deg: f64,
        gx: usize,
        gy: usize,
    }

    let mut infos = Vec::with_capacity(tris.len());
    for &[a, b, c] in tris {
        let e1 = [b[0] - a[0], b[1] - a[1], b[2] - a[2]];
        let e2 = [c[0] - a[0], c[1] - a[1], c[2] - a[2]];
        let cr = cross3(e1, e2);
        let len = norm3(cr);
        if len < 1e-12 {
            continue;
        }
        let n = [cr[0] / len, cr[1] / len, cr[2] / len];
        let area_mm2 = 0.5 * len;
        let cen = [
            (a[0] + b[0] + c[0]) / 3.0,
            (a[1] + b[1] + c[1]) / 3.0,
            (a[2] + b[2] + c[2]) / 3.0,
        ];
        let gx = (((cen[u_idx] - bmin[u_idx]) / u_span) * (GRID as f64))
            .floor()
            .clamp(0.0, (GRID - 1) as f64) as usize;
        let gy = (((cen[v_idx] - bmin[v_idx]) / v_span) * (GRID as f64))
            .floor()
            .clamp(0.0, (GRID - 1) as f64) as usize;
        let ci = gy * GRID + gx;
        for p in [a, b, c] {
            cell_min[ci] = cell_min[ci].min(p[axis_idx]);
            cell_max[ci] = cell_max[ci].max(p[axis_idx]);
        }
        let draft_deg = n[axis_idx].abs().clamp(0.0, 1.0).asin().to_degrees();
        infos.push(TriInfo {
            centroid: cen,
            normal: n,
            area_mm2,
            draft_deg,
            gx,
            gy,
        });
    }

    let mut total_area = 0.0_f64;
    let mut safe_area = 0.0_f64;
    let mut risk_area = 0.0_f64;
    let mut undercut_area = 0.0_f64;

    // 4 radial quadrants in the (u, v) plane around part centroid for spatial undercut slider clustering
    let mut quad_area = [0.0_f64; 4];
    let mut quad_cen = [[0.0_f64; 3]; 4];
    let mut quad_dir = [[0.0_f64; 3]; 4];
    let part_cen = [
        metrics.centroid_mm[0] as f64,
        metrics.centroid_mm[1] as f64,
        metrics.centroid_mm[2] as f64,
    ];
    let tol_h = (h_span * 0.03).clamp(0.4, 2.0);

    for t in &infos {
        total_area += t.area_mm2;
        let ci = t.gy * GRID + t.gx;
        let ch = t.centroid[axis_idx];
        let trapped_interior = ch > cell_min[ci] + tol_h && ch < cell_max[ci] - tol_h;
        // P1-13: Pure vertical walls (`|n · pull| < 0.15`, i.e. ~0 deg draft) need draft angle (`risk_draft_pct`),
        // NOT side-action sliders! Only genuinely trapped overhanging lips (`|n · pull| >= 0.15`) are undercuts.
        let is_undercut = trapped_interior && t.normal[axis_idx].abs() >= 0.15 && t.draft_deg < 42.0;

        if is_undercut {
            undercut_area += t.area_mm2;
            let du = t.centroid[u_idx] - part_cen[u_idx];
            let dv = t.centroid[v_idx] - part_cen[v_idx];
            let q = if du.abs() >= dv.abs() {
                if du >= 0.0 { 0 } else { 1 }
            } else if dv >= 0.0 {
                2
            } else {
                3
            };
            quad_area[q] += t.area_mm2;
            for k in 0..3 {
                quad_cen[q][k] += t.centroid[k] * t.area_mm2;
                quad_dir[q][k] += t.normal[k] * t.area_mm2;
            }
        } else if t.draft_deg >= 1.5 {
            safe_area += t.area_mm2;
        } else {
            risk_area += t.area_mm2;
        }
    }

    let denom = total_area.max(1e-6);
    let safe_pct = round1((safe_area / denom) * 100.0);
    let undercut_pct = round1((undercut_area / denom) * 100.0);
    let risk_pct = round1((100.0 - safe_pct - undercut_pct).max(0.0));
    let _ = risk_area;

    let min_cluster_mm2 = (total_area * 0.004).max(25.0);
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
                [(dir[0] / dl) as f32, (dir[1] / dl) as f32, (dir[2] / dl) as f32]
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

    // Real parting plane coordinate at max perpendicular silhouette slab across 24 slices
    const SLABS: usize = 24;
    let mut slab_bounds = vec![[f64::MAX, f64::MIN, f64::MAX, f64::MIN]; SLABS];
    for t in &infos {
        let si = (((t.centroid[axis_idx] - bmin[axis_idx]) / h_span) * (SLABS as f64))
            .floor()
            .clamp(0.0, (SLABS - 1) as f64) as usize;
        slab_bounds[si][0] = slab_bounds[si][0].min(t.centroid[u_idx]);
        slab_bounds[si][1] = slab_bounds[si][1].max(t.centroid[u_idx]);
        slab_bounds[si][2] = slab_bounds[si][2].min(t.centroid[v_idx]);
        slab_bounds[si][3] = slab_bounds[si][3].max(t.centroid[v_idx]);
    }
    let mut best_slab = SLABS / 2;
    let mut best_sil = -1.0_f64;
    for (si, sb) in slab_bounds.iter().enumerate() {
        if sb[1] > sb[0] && sb[3] > sb[2] {
            let sil = (sb[1] - sb[0]) * (sb[3] - sb[2]);
            if sil > best_sil {
                best_sil = sil;
                best_slab = si;
            }
        }
    }
    let parting_coord_mm =
        round2(bmin[axis_idx] + ((best_slab as f64 + 0.5) / SLABS as f64) * h_span) as f32;

    // 8 ejector pin candidate XY locations on bottom core faces (4×2 inset grid inside real XY bbox)
    let x_min = bmin[0];
    let x_span = (bmax[0] - bmin[0]).max(1.0);
    let y_min = bmin[1];
    let y_span = (bmax[1] - bmin[1]).max(1.0);
    let mut ejectors_xy_mm = Vec::with_capacity(8);
    for &fy in &[0.25_f64, 0.75] {
        for &fx in &[0.18_f64, 0.40, 0.60, 0.82] {
            ejectors_xy_mm.push([
                round2(x_min + fx * x_span) as f32,
                round2(y_min + fy * y_span) as f32,
            ]);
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
    analyze_demold_mesh(mesh_path,&tris,pull_axis_opt,batch_qty,mold_steel,cavities)
}

pub(crate) fn analyze_demold_mesh(
    mesh_path:&Path,tris:&[[[f64;3];3]],pull_axis_opt:Option<&str>,
    batch_qty:u32,mold_steel:&str,cavities:u32
) -> Result<MoldDemoldReport,String>{
    let stem = mesh_path
        .file_stem()
        .map(|s| s.to_string_lossy().to_string())
        .unwrap_or_else(|| "part".to_string());
    let metrics = compute_part_metrics(&tris, &stem, &mesh_path.display().to_string());

    use solid_domain::mold_inputs::{ToolMetal,MoldVariant,base_tool,budget_piece,sets,tool_price};
    if !(1..=1_000_000).contains(&batch_qty) || !(1..=2).contains(&cavities) {
        return Err("Unsupported batch or cavity count".into())
    }
    let batch=batch_qty;
    let cav=cavities;
    let (steel_norm,metal)=match mold_steel.trim().to_ascii_lowercase().as_str(){
        "p20"=>("p20",ToolMetal::P20),
        "s718h"|"718h"|"steel"=>("s718h",ToolMetal::Steel718H),
        "al7075"|"7075"=>("al7075",ToolMetal::Alu7075),
        _=>return Err("Unknown tooling alloy".into()),
    };
    let steel_mult=metal.price_factor();
    let (auto_selected, chosen) = if let Some(ax) = pull_axis_opt {
        let idx = match ax.trim().to_ascii_lowercase().as_str() {
            "x" => 0,
            "y" => 1,
            "z" => 2,
            _ => return Err("Unknown pull direction".into()),
        };
        (false, eval_axis_demold(&tris, &metrics, idx, steel_mult))
    } else {
        let mut evals = [
            eval_axis_demold(&tris, &metrics, 0, steel_mult),
            eval_axis_demold(&tris, &metrics, 1, steel_mult),
            eval_axis_demold(&tris, &metrics, 2, steel_mult),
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
    let resin=solid_ingest::resins::find_resin_by_id("pc_abs");
    let material=resin.density_g_cm3 as f64*resin.cost_cny_per_kg as f64*0.001;
    let blank=base_tool(metrics.bbox_size_mm,metrics.surface_area_cm2);
    let quote=|tool:ToolMetal,n:u8,variant:MoldVariant|{
        let piece=budget_piece(metrics.volume_cm3,material,n);
        let tooling=tool_price(blank,tool,n,true,variant)*sets(tool.capacity(n),batch as f64);
        let (total,paid)=solid_geometry::machining::quote(true,piece,tooling,batch as f64);
        (paid,piece,total)
    };
    let (ma_mold,ma_piece,ma_unit)=quote(metal,cav as u8,MoldVariant::WithSliders);
    let (mb_mold,mb_piece,mb_unit)=quote(metal,cav as u8,MoldVariant::PassThrough);
    let (mc_mold,mc_piece,mc_unit)=quote(metal,cav as u8,MoldVariant::Lifter);
    let sliders_cost=ma_mold-mb_mold;
    let lifter_cost=mc_mold-mb_mold;
    let mut slider_clusters=chosen.sliders;
    let slider_count=slider_clusters.len();
    // Distribute the fixed reserve over detected side actions without
    // adding it to the total a second time. Reconcile the last cent.
    let weight=slider_clusters.iter().map(|s|s.slider_cost_cny).sum::<f64>();
    let mut remaining=sliders_cost;
    for (index,c) in slider_clusters.iter_mut().enumerate(){
        c.slider_cost_cny=if index+1==slider_count{remaining}
            else{round2(sliders_cost*c.slider_cost_cny/weight)};
        remaining=round2(remaining-c.slider_cost_cny);
    }
    let base_lead=match steel_norm{"p20"=>20,"s718h"=>26,_=>12};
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
    ].into_iter().map(|(sid,lbl,alloy,days)|{
        let (tool,_,unit)=quote(alloy,cav as u8,MoldVariant::WithSliders);
        MoldSteelOption {
            steel_id:sid.to_string(), label:lbl.to_string(), shot_life:alloy.shots(),
            mold_multiplier:alloy.price_factor(),mold_cost_cny:tool,unit_tco_cny:unit,lead_time_days:days,
        }
    }).collect();
    let (mold_1c,base_piece_1cav,unit_1)=quote(metal,1,MoldVariant::WithSliders);
    let (mold_2c,piece_2c,unit_2)=quote(metal,2,MoldVariant::WithSliders);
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

// =============================================================================
// Tool 41: `mold_simulate_dfm_morph` (ADR-17 View B)
// =============================================================================

/// Screen a mesh without accepting a caller-provided approval as proof of export.
#[allow(clippy::too_many_arguments)]
pub fn simulate_mold_dfm_morph(
    mesh_path:&Path,batch_qty:u32,apply_fillet_mm:f64,apply_draft_deg:f64,
    remove_undercuts:bool,uniform_wall_mm:f64,committed_step_path:Option<String>,occt_verified:bool,
)->Result<MoldDfmMorphReport,String>{
    if committed_step_path.is_some() || occt_verified{
        return Err("STEP verification requires the selected mesh and a round-trip read".into());
    }
    crate::morph::preview(mesh_path,batch_qty,apply_fillet_mm,apply_draft_deg,remove_undercuts,uniform_wall_mm)
        .map(|(r,_)|r)
}

// =============================================================================
// Tool 42: `cnc_analyze_toolpath` (ADR-17 Standalone 5-Axis vs 3-Axis CNC)
// =============================================================================

/// Tool 42: `cnc_analyze_toolpath` — Real billet removal, 6-face/oblique setup count,
/// concave sharp internal corner scan, 3 closed CNC options, and 3D contour toolpath polyline.
pub fn analyze_cnc_toolpath(
    mesh_path: &Path,
    batch_qty: u32,
    material: &str,
    cutter_diameter_mm: f64,
    enlarge_fillet_mm: f64,
) -> Result<CncToolpathReport, String> {
    let tris = load_triangles_mm(mesh_path)?;
    let stem = mesh_path
        .file_stem()
        .map(|s| s.to_string_lossy().to_string())
        .unwrap_or_else(|| "part".to_string());
    let metrics = compute_part_metrics(&tris, &stem, &mesh_path.display().to_string());

    if !(1..=1_000_000).contains(&batch_qty) || !(1.0..=20.).contains(&cutter_diameter_mm)
        || !(0.0..=10.).contains(&enlarge_fillet_mm) {
        return Err("Invalid quantity, cutter diameter or corner radius".into());
    }
    let batch=batch_qty;
    let cutter_d=cutter_diameter_mm;
    let target_r=enlarge_fillet_mm;
    let mat_norm = match material.trim().to_ascii_lowercase().as_str() {
        "al7075" | "7075" => "al7075",
        "sus304" | "304" | "steel" | "stainless" => "sus304",
        "al6061"|"6061" => "al6061",
        _ => return Err("Unknown CNC material".into()),
    };
    let mat_mult = match mat_norm {
        "al7075" => 1.28,
        "sus304" => 1.85,
        _ => 1.00,
    };

    use solid_geometry::{dfm::{self,Method,Recipe},machining::{estimate,quantity_factor}};
    let base=estimate(Method::FiveAxis,metrics.bbox_size_mm,metrics.volume_cm3,metrics.surface_area_cm2,0,mat_mult);
    let billet_size_mm=base.stock_mm;
    let billet_vol_cm3=base.stock_cm3;
    let part_vol_cm3=metrics.volume_cm3;
    let removal_pct=round1(base.removed_percent);

    // Report the surface-area share oblique to the three principal axes.
    // A/C angles come from the measured approach, never an area average.
    let mut area=0.;
    let mut oblique=0.;
    for &[a,b,c] in &tris{
        let cr=cross3([b[0]-a[0],b[1]-a[1],b[2]-a[2]],[c[0]-a[0],c[1]-a[1],c[2]-a[2]]);
        let size=norm3(cr);
        area+=size;
        if cr.iter().all(|v|v.abs()<size*15_f64.to_radians().cos()){oblique+=size;}
    }
    let oblique_area_pct=round1(100.*oblique/area.max(1e-9));
    let setups_3axis=2;
    let cutter_r = cutter_d * 0.5;
    let mesh=tris.iter().map(|t|t.map(|p|p.map(|x|x as f32))).collect::<Vec<_>>();
    let features=dfm::corners(&mesh)?;
    let sharp_corner_count=features.sharp.len();
    let smallest=features.fillets.iter().chain(&features.holes)
        .min_by(|a,b|a.radius_mm.total_cmp(&b.radius_mm));
    let min_corner_radius_mm=if sharp_corner_count>0{0.}else{smallest.map_or(0.,|r|r.radius_mm as f64)};
    let worst_xyz=features.sharp.first().map(|e|e[0])
        .or_else(||smallest.map(|r|r.center_mm)).unwrap_or([0.;3]);
    let radius_measurement_available=sharp_corner_count>0 || smallest.is_some();
    let mut options=Vec::new();
    for (method,id,label) in [
        (Method::FiveAxis,"C-A","五轴联动 · 保留原角"),
        (Method::ThreeAxisR3,"C-B","三轴翻面 · 扩至 R3"),
        (Method::ThreeAxisPreserve,"C-C","三轴翻面 · 保留原角")
    ]{
        let recipe=Recipe::cnc(method);
        let run=if method==Method::ThreeAxisR3 && (target_r-3.).abs()>0.001{
            Err("未请求 R3，保留原角".into())
        }else{ dfm::manufacture(&mesh,recipe) };
        let mut rate=estimate(method,metrics.bbox_size_mm,metrics.volume_cm3,metrics.surface_area_cm2,
            features.undersize(cutter_r as f32),mat_mult);
        let mut pass=false;
        let mut radii_mm=Vec::new();
        let mut inaccessible_faces=Vec::new();
        let mut clearance=None;
        let rationale=match run{
            Err(e)=>format!("待核实 · {e} · 仅按原件预估"),
            Ok((out,m))=>{
                let s=m.cnc_features.as_ref().ok_or("Missing CNC geometry report")?;
                let small=s.undersize(cutter_r as f32);
                if recipe.changes_mesh(){
                    let measured=out.iter().map(|t|t.map(|p|p.map(f64::from))).collect::<Vec<_>>();
                    let q=compute_part_metrics(&measured,&stem,"");
                    rate=estimate(method,q.bbox_size_mm,q.volume_cm3,q.surface_area_cm2,small,mat_mult);
                }
                let reach=solid_geometry::mill_access::survey(&out,method,cutter_d as f32)?;
                pass=m.accessible() && small==0 && reach.passed();
                radii_mm=s.fillets.iter().map(|r|r.radius_mm).collect();
                inaccessible_faces=m.inaccessible_faces;
                let mut message=reach.description();
                if small>0 {message+=&format!(" · {small} 处需小刀或清根");}
                if !inaccessible_faces.is_empty(){message+=&format!(" · {} 面不可达",inaccessible_faces.len());}
                clearance=Some(reach);
                format!("{message} · 夹具待核")
            }
        };
        options.push(CncToolpathOption{
            option_id:id.into(),label:label.into(),recommended:false,geometry_screen_passed:pass,
            clearance,inaccessible_faces,radii_mm,axes:if method==Method::FiveAxis{5}else{3},setups:recipe.setup_count(),
            cycle_time_min:round1(rate.minute_cycle),unit_cost_cny:round2(rate.single_piece_cny*quantity_factor(batch as f64)),
            savings_vs_5axis_cny:0.,savings_vs_keep_corner_cny:0.,batch_savings_cny:0.,rationale
        });
    }
    let winner=options.iter().filter(|o|o.geometry_screen_passed).min_by(|a,b|a.unit_cost_cny.total_cmp(&b.unit_cost_cny))
        .map(|o|o.option_id.clone());
    let reference=|i:usize|options[i].geometry_screen_passed.then_some(options[i].unit_cost_cny);
    let (five,preserve)=(reference(0),reference(2));
    for o in &mut options {
        o.recommended=winner.as_ref()==Some(&o.option_id);
        if o.geometry_screen_passed{
            o.savings_vs_5axis_cny=five.map_or(0.,|v|round2(v-o.unit_cost_cny));
            o.savings_vs_keep_corner_cny=preserve.map_or(0.,|v|round2(v-o.unit_cost_cny));
            o.batch_savings_cny=round2(o.savings_vs_5axis_cny*batch as f64);
        }
    }

    // Backwards-compatible point array for C-A. Each point is one sampled
    // ball centre. Approach strokes and collision status live on the option.
    let contacts=options[0].clearance.as_ref().map_or(&[][..],|q|q.preview.as_slice());
    let toolpath_pts_mm=contacts.iter().map(|q|q.ball_center_mm).collect();
    let (a_deg,c_deg)=contacts.first().map_or((0.,0.),|q|(q.a_deg as f64,q.c_deg as f64));

    Ok(CncToolpathReport {
        mesh_path: mesh_path.display().to_string(),
        material: mat_norm.to_string(),
        batch_qty: batch,
        bbox_size_mm: metrics.bbox_size_mm,
        billet_size_mm,
        part_vol_cm3,
        billet_vol_cm3,
        removal_pct,
        oblique_area_pct,
        setups_3axis,
        setups_5axis: 1,
        a_deg,
        c_deg,
        coaxiality_mm:None,
        toolpath_preview_only:true,
        radius_measurement_available,
        cutter_diameter_mm: cutter_d,
        enlarge_fillet_mm: target_r,
        sharp_corner_count,
        min_corner_radius_mm,
        sharp_corner_xyz_mm: worst_xyz,
        spindle_spec: format!("HSK-63A · φ{:.1} 球头刀", cutter_d),
        options,
        toolpath_pts_mm,
    })
}

// =============================================================================
// Tool 43: `sla_analyze_orientation` (ADR-17 Standalone SLA Vat Orientation)
// =============================================================================

/// Tool 43: `sla_analyze_orientation` — Real 3D mesh tilt rotation (35° / 45° / 0°),
/// strictly closed layer count (`round(tilted_height_mm / layer_thickness_mm)`),
/// peel area, needle supports, hollowing resin savings, and Ø4 mm drain holes.
pub fn analyze_sla_orientation(
    mesh_path: &Path,
    batch_qty: u32,
    layer_thickness_mm: f64,
    wall_thickness_mm: f64,
    resin_type: &str,
) -> Result<SlaOrientationReport, String> {
    let tris = load_triangles_mm(mesh_path)?;
    let stem = mesh_path
        .file_stem()
        .map(|s| s.to_string_lossy().to_string())
        .unwrap_or_else(|| "part".to_string());
    let metrics = compute_part_metrics(&tris, &stem, &mesh_path.display().to_string());

    let batch = batch_qty.clamp(1, 1_000_000);
    let lh = layer_thickness_mm.clamp(0.025, 0.15);
    let wall = wall_thickness_mm.clamp(1.0, 5.0);
    let resin = if resin_type.trim().is_empty() {
        "tough_engineering"
    } else {
        resin_type.trim()
    };
    let resin_cny_per_ml = match resin.to_ascii_lowercase().as_str() {
        "high_temp" | "ceramic" => 1.45,
        "clear" | "cosmetic" => 1.15,
        _ => 1.05,
    };

    let part_vol = metrics.volume_cm3.max(0.1);
    let area_cm2 = metrics.surface_area_cm2.max(0.5);
    let shell_vol = (area_cm2 * (wall / 10.0)).min(part_vol * 0.88);
    let hollow_savings_pct = if part_vol > 1.5 {
        round1((((part_vol - shell_vol) / part_vol) * 100.0).clamp(15.0, 58.0))
    } else {
        // Very tiny parts cannot be hollowed meaningfully
        0.0
    };

    let eval_tilt = |tilt_deg: f64, hollowed: bool| -> (f64, u32, f64, usize, f64, f64, f64, String) {
        let rad = tilt_deg.to_radians();
        let (st, ct) = rad.sin_cos();
        let rot = |p: [f64; 3]| -> [f64; 3] {
            // Rotate around X by tilt_deg, plus subtle 12° Y rotation when tilted to break flat peel lines
            let y1 = p[1] * ct - p[2] * st;
            let z1 = p[1] * st + p[2] * ct;
            if tilt_deg > 1.0 {
                let (sy, cy) = (12.0_f64.to_radians()).sin_cos();
                [p[0] * cy + z1 * sy, y1, -p[0] * sy + z1 * cy]
            } else {
                [p[0], y1, z1]
            }
        };

        let mut bmin = [f64::MAX; 3];
        let mut bmax = [f64::MIN; 3];
        let mut rot_tris = Vec::with_capacity(tris.len());
        for &[a, b, c] in &tris {
            let ra = rot(a);
            let rb = rot(b);
            let rc = rot(c);
            for p in [ra, rb, rc] {
                for k in 0..3 {
                    bmin[k] = bmin[k].min(p[k]);
                    bmax[k] = bmax[k].max(p[k]);
                }
            }
            rot_tris.push([ra, rb, rc]);
        }

        let tilted_height_mm = round2((bmax[2] - bmin[2]).max(lh));
        // STRICTLY physically closed layer count!
        let total_layers = (tilted_height_mm / lh).round().max(1.0) as u32;

        // Peak cross-section peel area across 20 Z-slabs
        const SLABS: usize = 20;
        let mut slab_xy = vec![[f64::MAX, f64::MIN, f64::MAX, f64::MIN]; SLABS];
        let mut overhang_mm2 = 0.0_f64;
        let z_floor = bmin[2] + 0.5;
        for &[a, b, c] in &rot_tris {
            let cen_z = (a[2] + b[2] + c[2]) / 3.0;
            let si = (((cen_z - bmin[2]) / tilted_height_mm.max(1e-3)) * (SLABS as f64))
                .floor()
                .clamp(0.0, (SLABS - 1) as f64) as usize;
            for p in [a, b, c] {
                slab_xy[si][0] = slab_xy[si][0].min(p[0]);
                slab_xy[si][1] = slab_xy[si][1].max(p[0]);
                slab_xy[si][2] = slab_xy[si][2].min(p[1]);
                slab_xy[si][3] = slab_xy[si][3].max(p[1]);
            }
            let min_z = a[2].min(b[2]).min(c[2]);
            if min_z > z_floor {
                let cr = cross3([b[0] - a[0], b[1] - a[1], b[2] - a[2]], [c[0] - a[0], c[1] - a[1], c[2] - a[2]]);
                let l = norm3(cr);
                if l > 1e-12 && (cr[2] / l) < -0.55 {
                    overhang_mm2 += 0.5 * l;
                }
            }
        }
        let mut max_slice_area_cm2 = 0.0_f64;
        for sb in &slab_xy {
            if sb[1] > sb[0] && sb[3] > sb[2] {
                let a = ((sb[1] - sb[0]) * (sb[3] - sb[2]) * 0.62) / 100.0;
                max_slice_area_cm2 = max_slice_area_cm2.max(a);
            }
        }
        max_slice_area_cm2 = round2(max_slice_area_cm2.max(0.4));

        let support_count = if tilt_deg < 1.0 {
            ((overhang_mm2 / 100.0 * 0.8).round() as usize).clamp(4, 48)
        } else {
            ((overhang_mm2 / 100.0 * 1.45).round() as usize).clamp(8, 120)
        };

        let eff_savings = if hollowed { hollow_savings_pct } else { 0.0 };
        let support_resin_ml = support_count as f64 * 0.08;
        let resin_ml = round2(part_vol * (1.0 - eff_savings / 100.0) + support_resin_ml);
        // SLA exposure + peel lift ~ 5.8 s per layer + post-cure/wash amortized
        let print_time_min = round1(((total_layers as f64) * 5.8 / 60.0 + 12.0).max(15.0));
        let vol_disc = if batch >= 500 {
            0.78
        } else if batch >= 100 {
            0.88
        } else {
            1.0
        };
        let suction_scrap_factor = if tilt_deg < 1.0 && max_slice_area_cm2 > 12.0 {
            1.14
        } else {
            1.0
        };
        let unit_cost_cny = round2(
            (resin_ml * resin_cny_per_ml + print_time_min * 0.095 + (support_count as f64) * 0.12 + 4.5)
                * suction_scrap_factor
                * vol_disc,
        );
        let suction_risk = if tilt_deg < 1.0 && max_slice_area_cm2 > 8.0 {
            "high".to_string()
        } else if max_slice_area_cm2 > 22.0 {
            "medium".to_string()
        } else {
            "low".to_string()
        };

        (
            tilted_height_mm,
            total_layers,
            max_slice_area_cm2,
            support_count,
            resin_ml,
            print_time_min,
            unit_cost_cny,
            suction_risk,
        )
    };

    let (h_a, l_a, p_a, sup_a, res_a, t_a, cost_a, risk_a) = eval_tilt(35.0, true);
    let (h_b, l_b, p_b, sup_b, res_b, t_b, cost_b, risk_b) = eval_tilt(45.0, true);
    let (h_c, l_c, p_c, sup_c, res_c, t_c, cost_c, risk_c) = eval_tilt(0.0, false);

    let options = vec![
        SlaOrientationOption {
            option_id: "S-A".to_string(),
            label: format!("35° 防翘曲 + {:.1}mm 抽壳 (推荐)", wall),
            tilt_deg: 35.0,
            hollowed: true,
            recommended: true,
            tilted_height_mm: h_a,
            total_layers: l_a,
            max_slice_area_cm2: p_a,
            support_count: sup_a,
            support_tip_mm: 0.3,
            hollow_savings_pct,
            resin_ml: res_a,
            print_time_min: t_a,
            unit_cost_cny: cost_a,
            savings_vs_flat_cny: round2(cost_c - cost_a),
            batch_savings_cny: round2((cost_c - cost_a) * (batch as f64)),
            suction_risk: risk_a,
            rationale: format!(
                "35° 倾角降低离型膜剥离面积至 {:.1} cm²，抽壳省树脂 {:.1}%，{} 台比实心贴底省 ¥{:.0}",
                p_a,
                hollow_savings_pct,
                batch,
                round2((cost_c - cost_a) * (batch as f64))
            ),
        },
        SlaOrientationOption {
            option_id: "S-B".to_string(),
            label: format!("45° 极致正面光洁 + {:.1}mm 抽壳", wall),
            tilt_deg: 45.0,
            hollowed: true,
            recommended: false,
            tilted_height_mm: h_b,
            total_layers: l_b,
            max_slice_area_cm2: p_b,
            support_count: sup_b,
            support_tip_mm: 0.3,
            hollow_savings_pct,
            resin_ml: res_b,
            print_time_min: t_b,
            unit_cost_cny: cost_b,
            savings_vs_flat_cny: round2(cost_c - cost_b),
            batch_savings_cny: round2((cost_c - cost_b) * (batch as f64)),
            suction_risk: risk_b,
            rationale: format!(
                "外观 A 面完全零支撑痕迹，层数 {} 层（耗时 {:.0} min）",
                l_b, t_b
            ),
        },
        SlaOrientationOption {
            option_id: "S-C".to_string(),
            label: "0° 贴底实心平打 (高真空剥离风险)".to_string(),
            tilt_deg: 0.0,
            hollowed: false,
            recommended: false,
            tilted_height_mm: h_c,
            total_layers: l_c,
            max_slice_area_cm2: p_c,
            support_count: sup_c,
            support_tip_mm: 0.3,
            hollow_savings_pct: 0.0,
            resin_ml: res_c,
            print_time_min: t_c,
            unit_cost_cny: cost_c,
            savings_vs_flat_cny: 0.0,
            batch_savings_cny: 0.0,
            suction_risk: risk_c,
            rationale: format!(
                "单层剥离面积达 {:.1} cm² 且实心耗树脂 {:.1} mL，易产生真空拉裂与翘曲",
                p_c, res_c
            ),
        },
    ];

    // 2 hidden bottom-face Ø4 mm anti-suction drain holes derived from real part bbox
    let cx = metrics.centroid_mm[0];
    let cy = metrics.centroid_mm[1];
    let dx = (metrics.bbox_size_mm[0] * 0.24).max(3.0);
    let dy = (metrics.bbox_size_mm[1] * 0.18).max(3.0);
    let z_drain = metrics.bbox_min_mm[2] + (metrics.bbox_size_mm[2] * 0.08).clamp(1.0, 4.0);
    let drain_holes_mm = vec![
        [round2((cx - dx) as f64) as f32, round2((cy - dy) as f64) as f32, round2(z_drain as f64) as f32],
        [round2((cx + dx) as f64) as f32, round2((cy + dy) as f64) as f32, round2(z_drain as f64) as f32],
    ];

    Ok(SlaOrientationReport {
        mesh_path: mesh_path.display().to_string(),
        batch_qty: batch,
        resin_type: resin.to_string(),
        layer_thickness_mm: lh,
        wall_thickness_mm: wall,
        part_vol_cm3: part_vol,
        surface_area_cm2: area_cm2,
        recommended_option_id: "S-A".to_string(),
        drain_holes_mm,
        drain_hole_diameter_mm: 4.0,
        options,
    })
}

// =============================================================================
// Tool 44: `assembly_optimize_process_mix` & Tool 45: `assembly_evaluate_dfm_delta` (ADR-18)
// =============================================================================

pub use crate::allocation::optimize_assembly_process_mix;
pub use crate::ledger::evaluate_assembly_dfm_delta;

// =============================================================================
// Geometry & Rounding Helpers
// =============================================================================

fn cross3(a: [f64; 3], b: [f64; 3]) -> [f64; 3] {
    [
        a[1] * b[2] - a[2] * b[1],
        a[2] * b[0] - a[0] * b[2],
        a[0] * b[1] - a[1] * b[0],
    ]
}

fn norm3(v: [f64; 3]) -> f64 {
    (v[0] * v[0] + v[1] * v[1] + v[2] * v[2]).sqrt()
}

fn round1(v: f64) -> f64 {
    (v * 10.0).round() / 10.0
}

fn round2(v: f64) -> f64 {
    (v * 100.0).round() / 100.0
}

#[cfg(test)]
mod tests {
    use super::*;
    use solid_ingest::assembly::{export_sm3d_v2_mm, load_universal_assembly, make_box_triangles, make_cylinder_triangles};

    #[test]
    fn v21_all_six_universal_tools_pass_closed_math_on_synthetic_stl() {
        let tmp = std::env::temp_dir().join(format!("solid_v21_stages_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&tmp);
        std::fs::create_dir_all(&tmp).unwrap();

        // Create a recessed housing meshbin with an overhang step so demold/CNC/SLA exercise real geometry
        let mut tris = make_box_triangles([90.0, 64.0, 28.0]);
        for mut t in make_box_triangles([30.0, 22.0, 12.0]) {
            for p in &mut t {
                p[0] += 28.0;
                p[2] += 18.0;
            }
            tris.push(t);
        }
        let mb = tmp.join("recessed_housing.meshbin");
        export_sm3d_v2_mm(&tris, &mb).unwrap();

        // Tool 40: mold_analyze_demold
        let dm = analyze_mold_demold(&mb, Some("z"), 1000, "al7075", 1).unwrap();
        assert!((dm.safe_draft_pct + dm.risk_draft_pct + dm.undercut_pct - 100.0).abs() <= 0.2);
        assert_eq!(dm.options.len(), 3);
        for opt in &dm.options {
            let expected = round2(opt.piece_cost_cny + opt.mold_cost_cny / 1000.0);
            assert!((opt.unit_tco_cny - expected).abs() <= 0.02);
        }
        assert_eq!(dm.ejector_pins_xy_mm.len(), 8);
        assert_eq!(dm.steel_comparison.len(), 3);
        assert_eq!(dm.cavities_comparison.len(), 2);

        // Tool 41: mold_simulate_dfm_morph
        let morph = simulate_mold_dfm_morph(&mb, 1000, 2.5, 1.5, true, 2.2, None, false).unwrap();
        assert!(!morph.geometry_verified && morph.blocked_reason.is_some());
        assert!(morph.finished_mesh_sha256.is_none());
        assert_eq!(morph.before_unit_cny,morph.after_unit_cny);
        assert!(!morph.strength_pass && !morph.strength_evaluated);
        assert!(morph.safety_factor_after.is_none() && morph.cooling_speedup_pct.is_none());
        let plate=tmp.join("plate.meshbin");
        export_sm3d_v2_mm(&make_box_triangles([58.,32.,12.]),&plate).unwrap();
        let (valid,changed)=crate::morph::preview(&plate,1000,2.5,1.5,true,2.2).unwrap();
        assert!(valid.geometry_verified,"{:?}",valid.blocked_reason);
        assert_eq!(valid.measured_floor_mm,Some(2.2));
        assert!(valid.through_open && valid.fillet_edge_count>=4);
        assert!(valid.material_savings_pct>0. && valid.max_exterior_delta_mm>0.);
        assert!(!valid.strength_pass && valid.safety_factor_after.is_none());
        assert_eq!(valid.morph_preview.iter().map(|s|s.mesh_sha256.as_ref().unwrap()).collect::<HashSet<_>>().len(),4);
        let reread=tmp.join("changed.meshbin");
        export_sm3d_v2_mm(&changed.unwrap(),&reread).unwrap();
        let price=analyze_mold_demold(&reread,Some("z"),1000,"al7075",1).unwrap();
        assert_eq!(price.options[0].unit_tco_cny,valid.after_unit_cny);
        assert_eq!(price.slider_count,valid.sliders_after);
        let noop=crate::morph::preview(&plate,1000,0.,0.,false,0.).unwrap().0;
        assert!(noop.geometry_verified);
        assert_eq!(noop.finished_mesh_sha256,Some(noop.source_mesh_sha256));
        assert_eq!(noop.material_savings_pct,0.);
        assert_eq!(noop.unit_savings_cny,0.);
        assert_eq!(morph.morph_preview.len(), 4);
        assert!((morph.mold_savings_cny - round2(morph.before_mold_cny - morph.after_mold_cny)).abs() <= 0.02);

        // Tool 42: cnc_analyze_toolpath
        let cnc = analyze_cnc_toolpath(&mb, 200, "al6061", 6.0, 3.0).unwrap();
        assert!(cnc.removal_pct > 5.0 && cnc.removal_pct < 98.0);
        assert_eq!(cnc.options.len(), 3);
        assert!(cnc.toolpath_pts_mm.len() >= 32);

        // Tool 43: sla_analyze_orientation
        let sla = analyze_sla_orientation(&mb, 200, 0.05, 2.0, "tough_engineering").unwrap();
        assert_eq!(sla.options.len(), 3);
        assert_eq!(sla.drain_holes_mm.len(), 2);
        for opt in &sla.options {
            let expected_layers = (opt.tilted_height_mm / 0.05).round().max(1.0) as u32;
            assert_eq!(opt.total_layers, expected_layers);
        }

        // Tools 44 & 45 on a 3-part synthetic STL assembly
        let synth_stl = tmp.join("synth_3part.stl");
        let mut ascii = String::new();
        for (name, tlist, shift) in [
            ("cover_shell", make_box_triangles([130.0, 85.0, 40.0]), [0.0, 0.0, 20.0]),
            ("arm_mount", make_box_triangles([60.0, 24.0, 14.0]), [0.0, 0.0, 52.0]),
            ("m3_washer", make_cylinder_triangles(5.0, 1.5, 16), [12.0, 0.0, 62.0]),
        ] {
            ascii.push_str(&format!("solid {}\n", name));
            for &[a, b, c] in &tlist {
                ascii.push_str("  facet normal 0 0 1\n    outer loop\n");
                for p in [a, b, c] {
                    ascii.push_str(&format!(
                        "      vertex {:.4} {:.4} {:.4}\n",
                        p[0] + shift[0],
                        p[1] + shift[1],
                        p[2] + shift[2]
                    ));
                }
                ascii.push_str("    endloop\n  endfacet\n");
            }
            ascii.push_str(&format!("endsolid {}\n", name));
        }
        std::fs::write(&synth_stl, ascii).unwrap();

        let mut loaded = load_universal_assembly(&synth_stl, 200, &tmp.join("asm"), None).unwrap();
        let alloc = optimize_assembly_process_mix(
            &mut loaded.assembly,
            200,
            "balanced_optimal",
            Some(5000.0),
            1.8,
        ).unwrap();
        let share_sum: f64 = alloc.pareto_units.iter().map(|u| u.cost_share_pct).sum();
        assert!((share_sum - 100.0).abs() <= 0.05, "share_sum={}", share_sum);
        let unit_sum: f64 = alloc.pareto_units.iter().map(|u| u.unit_cost_cny).sum();
        assert!((unit_sum - alloc.total_unit_tco_cny).abs() <= 0.05);
        assert_eq!(alloc.tco_curves.points.len(), 8);
        assert!(alloc.safety_guardrail_pass);

        let delta = evaluate_assembly_dfm_delta(&loaded.assembly, 200, &HashSet::new()).unwrap();
        assert!((delta.pending_batch_savings_cny - round2(delta.pending_unit_savings_cny * 200.0)).abs() <= 0.05);
        assert!(delta.strength_guardrail_pass);

        let _ = std::fs::remove_dir_all(&tmp);
    }
}
