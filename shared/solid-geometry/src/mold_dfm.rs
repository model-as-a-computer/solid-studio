//! Pure-Rust Injection Molding Deep DFM Kernel:
//! - Full Raycast Wall-Thickness Distribution Map (min/p5/median/mean/p95/max + histogram)
//! - Thin-Wall Short-Shot Risk & Thick-Wall Sink-Mark Hotspot Detection
//! - Optimal Pull-Axis Scoring, Draft-Angle Classification & 3D Parting-Line Extraction
//! - Parametric Rib & Wall Design Recommendations

use crate::{bounds, dfm, dot, normal, Point, Triangle};
use makepad_csg_math::dvec3;
use makepad_csg_mesh::bvh::Bvh;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct MoldDfmRequest {
    pub part_id: String,
    pub pull_axis: Option<String>, // "x" | "y" | "z" | None (auto-select best)
    pub min_draft_deg: f32,
    pub min_wall_limit_mm: f32,
    pub max_wall_limit_mm: f32,
    pub shrink_pct: f32,
}

impl Default for MoldDfmRequest {
    fn default() -> Self {
        Self {
            part_id: "part".into(),
            pull_axis: None,
            min_draft_deg: 1.0,
            min_wall_limit_mm: 0.8,
            max_wall_limit_mm: 4.0,
            shrink_pct: 0.55,
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct WallHistogramBucket {
    pub range_label: String,
    pub count: usize,
    pub area_pct: f32,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct MoldWallHotspot {
    pub kind: String, // "sink_risk_thick" | "short_shot_thin"
    pub xyz_mm: [f32; 3],
    pub thickness_mm: f32,
    pub est_sink_depth_mm: f32,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct PullAxisCandidate {
    pub axis: String,
    pub cavity_area_pct: f32,
    pub core_area_pct: f32,
    pub zero_draft_area_pct: f32,
    pub undercut_area_pct: f32,
    pub parting_step_mm: f32,
    pub score: f32,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct MoldDfmReport {
    pub part_id: String,
    pub bbox_size_mm: [f32; 3],
    pub sample_count: usize,
    // Wall thickness distribution
    pub wall_min_mm: f32,
    pub wall_p5_mm: f32,
    pub wall_median_mm: f32,
    pub wall_mean_mm: f32,
    pub wall_p95_mm: f32,
    pub wall_max_mm: f32,
    pub wall_uniformity_ratio: f32,
    pub thin_wall_pct: f32,
    pub thick_wall_pct: f32,
    pub wall_histogram: Vec<WallHistogramBucket>,
    pub hotspots: Vec<MoldWallHotspot>,
    pub max_est_sink_mm: f32,
    // Parting & draft analysis
    pub best_pull_axis: String,
    pub min_draft_deg: f32,
    pub cavity_area_pct: f32,
    pub core_area_pct: f32,
    pub zero_draft_area_pct: f32,
    pub undercut_area_pct: f32,
    pub parting_type: String,
    pub parting_plane_mean_mm: f32,
    pub parting_step_height_mm: f32,
    pub parting_segment_count: usize,
    pub parting_segments_preview: Vec<[[f32; 3]; 2]>,
    pub axis_candidates: Vec<PullAxisCandidate>,
    // Rib & engineering recommendations
    pub recommended_nominal_wall_mm: f32,
    pub recommended_rib_thickness_mm: f32,
    pub recommended_max_rib_height_mm: f32,
    pub dfm_warnings: Vec<String>,
}

fn r2(v: f32) -> f32 {
    (v * 100.0).round() / 100.0
}

fn r3(v: f32) -> f32 {
    (v * 1000.0).round() / 1000.0
}

fn tri_normal_area(t: &Triangle) -> ([f64; 3], f64) {
    let n = normal(t);
    let len = (dot(n, n) as f64).sqrt();
    if len < 1e-12 {
        ([0.0, 0.0, 1.0], 0.0)
    } else {
        (
            [n[0] as f64 / len, n[1] as f64 / len, n[2] as f64 / len],
            0.5 * len,
        )
    }
}

fn tri_mid(t: &Triangle) -> [f64; 3] {
    [
        (t[0][0] as f64 + t[1][0] as f64 + t[2][0] as f64) / 3.0,
        (t[0][1] as f64 + t[1][1] as f64 + t[2][1] as f64) / 3.0,
        (t[0][2] as f64 + t[1][2] as f64 + t[2][2] as f64) / 3.0,
    ]
}

fn vkey(p: Point) -> [i64; 3] {
    [
        (p[0] as f64 * 200.0).round() as i64,
        (p[1] as f64 * 200.0).round() as i64,
        (p[2] as f64 * 200.0).round() as i64,
    ]
}

fn area_weighted_percentile(sorted_by_t: &[(f32, f64)], total_area: f64, q: f64) -> f32 {
    if sorted_by_t.is_empty() {
        return 0.0;
    }
    let target = total_area * q.clamp(0.0, 1.0);
    let mut acc = 0.0;
    for &(val, area) in sorted_by_t {
        acc += area;
        if acc >= target {
            return val;
        }
    }
    sorted_by_t.last().unwrap().0
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum FaceSide {
    Cavity,
    Core,
    Wall,
}

fn eval_pull_axis(
    mesh: &[Triangle],
    bvh: &Bvh,
    axis_idx: usize,
    axis_name: &str,
    sin_draft: f64,
    span: f64,
    extract_parting: bool,
) -> (PullAxisCandidate, Vec<[[f32; 3]; 2]>, f32) {
    let mut pull = [0.0_f64; 3];
    pull[axis_idx] = 1.0;
    let pull_v = dvec3(pull[0], pull[1], pull[2]);
    let neg_pull_v = pull_v * -1.0;
    let eps = (span * 1e-4).clamp(0.005, 0.05);
    let ray_step = (mesh.len() / 600).max(1);

    let mut total_area = 0.0_f64;
    let mut cav_area = 0.0_f64;
    let mut core_area = 0.0_f64;
    let mut wall_area = 0.0_f64;
    let mut undercut_area = 0.0_f64;

    let mut sides = vec![FaceSide::Wall; mesh.len()];
    for (ti, t) in mesh.iter().enumerate() {
        let (n, area) = tri_normal_area(t);
        if area < 1e-6 {
            continue;
        }
        total_area += area;
        let nd = n[axis_idx];
        let side = if nd > sin_draft {
            cav_area += area;
            FaceSide::Cavity
        } else if nd < -sin_draft {
            core_area += area;
            FaceSide::Core
        } else {
            wall_area += area;
            FaceSide::Wall
        };
        sides[ti] = side;

        if ti % ray_step == 0 && side != FaceSide::Wall {
            let c = tri_mid(t);
            let orig = dvec3(c[0] + n[0] * eps, c[1] + n[1] * eps, c[2] + n[2] * eps);
            let dir = if side == FaceSide::Cavity {
                pull_v
            } else {
                neg_pull_v
            };
            if bvh.ray(orig, dir, span * 2.0, Some(ti as u32)).is_some() {
                undercut_area += area * ray_step as f64;
            }
        }
    }

    // Extract parting boundary edges between Cavity (+pull) and Core (-pull) or Cavity/Wall transitions
    let mut edge_faces: HashMap<([i64; 3], [i64; 3]), (usize, Option<usize>, [Point; 2])> =
        HashMap::new();
    for (ti, t) in mesh.iter().enumerate() {
        for k in 0..3 {
            let p0 = t[k];
            let p1 = t[(k + 1) % 3];
            let k0 = vkey(p0);
            let k1 = vkey(p1);
            let key = if k0 <= k1 { (k0, k1) } else { (k1, k0) };
            edge_faces
                .entry(key)
                .and_modify(|e| {
                    if e.1.is_none() {
                        e.1 = Some(ti);
                    }
                })
                .or_insert((ti, None, [p0, p1]));
        }
    }

    let mut parting_segs = Vec::new();
    let mut p_min = f32::INFINITY;
    let mut p_max = f32::NEG_INFINITY;
    let mut p_sum = 0.0_f64;
    let mut p_cnt = 0usize;

    for &(f0, f1_opt, seg) in edge_faces.values() {
        let Some(f1) = f1_opt else {
            continue;
        };
        let s0 = sides[f0];
        let s1 = sides[f1];
        let is_parting = (s0 == FaceSide::Cavity && s1 == FaceSide::Core)
            || (s0 == FaceSide::Core && s1 == FaceSide::Cavity)
            || (s0 == FaceSide::Cavity && s1 == FaceSide::Wall)
            || (s1 == FaceSide::Cavity && s0 == FaceSide::Wall);
        if is_parting {
            let mid_ax = 0.5 * (seg[0][axis_idx] + seg[1][axis_idx]);
            p_min = p_min.min(mid_ax);
            p_max = p_max.max(mid_ax);
            p_sum += mid_ax as f64;
            p_cnt += 1;
            if extract_parting {
                parting_segs.push(seg);
            }
        }
    }

    let parting_step = if p_cnt > 0 {
        (p_max - p_min).max(0.0)
    } else {
        0.0
    };
    let parting_mean = if p_cnt > 0 {
        (p_sum / p_cnt as f64) as f32
    } else {
        0.0
    };

    let tot = total_area.max(1e-6);
    let cav_pct = (100.0 * cav_area / tot) as f32;
    let core_pct = (100.0 * core_area / tot) as f32;
    let wall_pct = (100.0 * wall_area / tot) as f32;
    let under_pct = (100.0 * undercut_area / tot).min(100.0) as f32;

    // Lower score = better mold pull axis
    let score = under_pct * 3.0 + wall_pct * 0.45 + (parting_step / (span as f32).max(1.0)) * 15.0;

    (
        PullAxisCandidate {
            axis: axis_name.to_string(),
            cavity_area_pct: r2(cav_pct),
            core_area_pct: r2(core_pct),
            zero_draft_area_pct: r2(wall_pct),
            undercut_area_pct: r2(under_pct),
            parting_step_mm: r2(parting_step),
            score: r2(score),
        },
        parting_segs,
        parting_mean,
    )
}

/// Run full pure-Rust Injection Molding Wall-Thickness, Sink-Mark & Parting-Line DFM audit.
pub fn analyze_mold_dfm(
    mesh: &[Triangle],
    req: &MoldDfmRequest,
) -> Result<MoldDfmReport, String> {
    let (lo, hi) = bounds(mesh)?;
    let size = [hi[0] - lo[0], hi[1] - lo[1], hi[2] - lo[2]];
    let span = (size[0].max(size[1]).max(size[2]) as f64).max(1.0);

    let tri_mesh = dfm::indexed(mesh)?;
    let bvh = Bvh::build(&tri_mesh);
    let eps = (span * 1e-4).clamp(0.005, 0.05);

    // 1. Raycast wall-thickness distribution across well-distributed surface samples
    let sample_step = (mesh.len() / 800).max(1);
    let mut samples: Vec<(f32, f64, [f32; 3])> = Vec::with_capacity(800);
    for (ti, t) in mesh.iter().enumerate() {
        if ti % sample_step != 0 {
            continue;
        }
        let (n, area) = tri_normal_area(t);
        if area < 1e-6 {
            continue;
        }
        let c = tri_mid(t);
        let orig = dvec3(c[0] - n[0] * eps, c[1] - n[1] * eps, c[2] - n[2] * eps);
        let dir = dvec3(-n[0], -n[1], -n[2]);
        if let Some((dist, _)) = bvh.ray(orig, dir, span * 1.5, Some(ti as u32)) {
            let w = (dist + eps) as f32;
            if w > 0.12 && w <= span as f32 * 1.05 {
                samples.push((w, area, [c[0] as f32, c[1] as f32, c[2] as f32]));
            }
        }
    }

    if samples.is_empty() {
        let fallback = size[0].min(size[1]).min(size[2]).max(0.5);
        samples.push((fallback, 1.0, [0.5 * (lo[0] + hi[0]), 0.5 * (lo[1] + hi[1]), 0.5 * (lo[2] + hi[2])]));
    }

    let mut weighted: Vec<(f32, f64)> = samples.iter().map(|s| (s.0, s.1)).collect();
    weighted.sort_by(|a, b| a.0.total_cmp(&b.0));
    let total_sample_area: f64 = weighted.iter().map(|s| s.1).sum::<f64>().max(1e-6);
    let wall_min = weighted[0].0;
    let wall_p5 = area_weighted_percentile(&weighted, total_sample_area, 0.05);
    let wall_median = area_weighted_percentile(&weighted, total_sample_area, 0.50);
    let wall_p95 = area_weighted_percentile(&weighted, total_sample_area, 0.95);
    let wall_max = weighted.last().unwrap().0;
    let wall_mean = (samples.iter().map(|s| s.0 as f64 * s.1).sum::<f64>() / total_sample_area) as f32;
    let uniformity = if wall_p5 > 0.05 {
        wall_p95 / wall_p5
    } else {
        1.0
    };

    // Histogram buckets
    let bucket_defs: &[(&str, f32, f32)] = &[
        ("< 0.8 mm (薄壁缺料风险)", 0.0, 0.8),
        ("0.8 - 1.5 mm (薄壳区)", 0.8, 1.5),
        ("1.5 - 3.0 mm (理想注塑区)", 1.5, 3.0),
        ("3.0 - 4.5 mm (偏厚区)", 3.0, 4.5),
        ("> 4.5 mm (严重缩痕风险)", 4.5, f32::INFINITY),
    ];
    let mut wall_histogram = Vec::with_capacity(bucket_defs.len());
    for &(label, b_lo, b_hi) in bucket_defs {
        let mut cnt = 0usize;
        let mut b_area = 0.0_f64;
        for &(w, a, _) in &samples {
            if w >= b_lo && w < b_hi {
                cnt += 1;
                b_area += a;
            }
        }
        wall_histogram.push(WallHistogramBucket {
            range_label: label.to_string(),
            count: cnt,
            area_pct: r2((100.0 * b_area / total_sample_area) as f32),
        });
    }

    let thin_limit = req.min_wall_limit_mm.clamp(0.4, 2.0);
    let thick_limit = req.max_wall_limit_mm.max(wall_median * 1.45).clamp(2.5, 12.0);
    let mut thin_area = 0.0_f64;
    let mut thick_area = 0.0_f64;
    let mut thick_spots = Vec::new();
    let mut thin_spots = Vec::new();
    let shrink = (req.shrink_pct / 100.0).clamp(0.002, 0.035);

    for &(w, a, xyz) in &samples {
        if w < thin_limit {
            thin_area += a;
            thin_spots.push(MoldWallHotspot {
                kind: "short_shot_thin".into(),
                xyz_mm: xyz.map(r2),
                thickness_mm: r3(w),
                est_sink_depth_mm: 0.0,
            });
        } else if w > thick_limit {
            thick_area += a;
            // Analytical constrained-skin volumetric shrinkage sink estimate
            let excess = (w - wall_median).max(0.0);
            let sink_mm = 0.55 * excess * shrink * 3.0;
            thick_spots.push(MoldWallHotspot {
                kind: "sink_risk_thick".into(),
                xyz_mm: xyz.map(r2),
                thickness_mm: r3(w),
                est_sink_depth_mm: r3(sink_mm),
            });
        }
    }
    thick_spots.sort_by(|a, b| b.thickness_mm.total_cmp(&a.thickness_mm));
    thin_spots.sort_by(|a, b| a.thickness_mm.total_cmp(&b.thickness_mm));
    thick_spots.truncate(5);
    thin_spots.truncate(3);
    let max_est_sink_mm = thick_spots
        .first()
        .map(|s| s.est_sink_depth_mm)
        .unwrap_or_else(|| r3(0.55 * (wall_p95 - wall_median).max(0.0) * shrink * 3.0));
    let mut hotspots = thick_spots;
    hotspots.extend(thin_spots);

    let thin_wall_pct = r2((100.0 * thin_area / total_sample_area) as f32);
    let thick_wall_pct = r2((100.0 * thick_area / total_sample_area) as f32);

    // 2. Pull-axis optimization & 3D Parting-Line extraction
    let sin_draft = (req.min_draft_deg.clamp(0.2, 10.0) as f64)
        .to_radians()
        .sin();
    let mut candidates = Vec::with_capacity(3);
    for (ax_i, ax_name) in [(2, "Z"), (0, "X"), (1, "Y")] {
        let (cand, _, _) = eval_pull_axis(mesh, &bvh, ax_i, ax_name, sin_draft, span, false);
        candidates.push(cand);
    }

    let forced_axis = req.pull_axis.as_deref().and_then(|s| match s.trim().to_ascii_lowercase().as_str() {
        "x" | "+x" | "-x" => Some(0usize),
        "y" | "+y" | "-y" => Some(1usize),
        "z" | "+z" | "-z" => Some(2usize),
        _ => None,
    });
    let best_idx = if let Some(ax) = forced_axis {
        ax
    } else {
        let best_cand = candidates
            .iter()
            .min_by(|a, b| a.score.total_cmp(&b.score))
            .unwrap();
        match best_cand.axis.as_str() {
            "X" => 0,
            "Y" => 1,
            _ => 2,
        }
    };
    let best_name = match best_idx {
        0 => "X",
        1 => "Y",
        _ => "Z",
    };
    let (best_cand, mut parting_segs, parting_mean) =
        eval_pull_axis(mesh, &bvh, best_idx, best_name, sin_draft, span, true);
    let parting_segment_count = parting_segs.len();
    parting_segs.truncate(200);
    let parting_type = if best_cand.parting_step_mm <= 1.5 {
        "平分型面 (Flat Parting Plane)"
    } else {
        "阶梯/曲面分型面 (Stepped Parting Surface)"
    };

    // 3. Engineering guidelines & warnings
    let nominal_wall = wall_median.clamp(1.2, 3.5);
    let rec_rib_t = r2((nominal_wall * 0.55).clamp(0.7, 2.0));
    let rec_rib_h = r2((nominal_wall * 2.5).clamp(2.0, 12.0));

    let mut dfm_warnings = Vec::new();
    if thin_wall_pct > 2.0 {
        dfm_warnings.push(format!(
            "{thin_wall_pct:.1}% 区域壁厚 < {thin_limit:.1} mm（最薄 {wall_min:.2} mm），存在注塑欠注/短射风险"
        ));
    }
    if thick_wall_pct > 5.0 || max_est_sink_mm > 0.06 {
        dfm_warnings.push(format!(
            "{thick_wall_pct:.1}% 区域壁厚 > {thick_limit:.1} mm（最厚 {wall_max:.2} mm，估算缩痕 {max_est_sink_mm:.3} mm），建议局部掏空均厚至 {nominal_wall:.1} mm 并改用 {rec_rib_t:.2} mm 加强筋"
        ));
    }
    if uniformity > 2.2 {
        dfm_warnings.push(format!(
            "壁厚不均比 P95/P5 = {uniformity:.2}×（> 2.0×），冷却不均易引发翘曲变形"
        ));
    }
    if best_cand.zero_draft_area_pct > 8.0 {
        dfm_warnings.push(format!(
            "沿 {best_name} 轴开模存在 {:.1}% 零拔模竖壁（< {:.1}°），建议增加 1.0°–1.5° 脱模斜度防拉伤",
            best_cand.zero_draft_area_pct, req.min_draft_deg
        ));
    }
    if best_cand.undercut_area_pct > 1.5 {
        dfm_warnings.push(format!(
            "沿 {best_name} 轴检出 {:.1}% 倒扣区域，需配置侧滑块/斜顶或改为插穿直通结构",
            best_cand.undercut_area_pct
        ));
    }

    Ok(MoldDfmReport {
        part_id: req.part_id.clone(),
        bbox_size_mm: size.map(r2),
        sample_count: samples.len(),
        wall_min_mm: r3(wall_min),
        wall_p5_mm: r3(wall_p5),
        wall_median_mm: r3(wall_median),
        wall_mean_mm: r3(wall_mean),
        wall_p95_mm: r3(wall_p95),
        wall_max_mm: r3(wall_max),
        wall_uniformity_ratio: r2(uniformity),
        thin_wall_pct,
        thick_wall_pct,
        wall_histogram,
        hotspots,
        max_est_sink_mm,
        best_pull_axis: best_name.to_string(),
        min_draft_deg: req.min_draft_deg,
        cavity_area_pct: best_cand.cavity_area_pct,
        core_area_pct: best_cand.core_area_pct,
        zero_draft_area_pct: best_cand.zero_draft_area_pct,
        undercut_area_pct: best_cand.undercut_area_pct,
        parting_type: parting_type.to_string(),
        parting_plane_mean_mm: r2(parting_mean),
        parting_step_height_mm: best_cand.parting_step_mm,
        parting_segment_count,
        parting_segments_preview: parting_segs,
        axis_candidates: candidates,
        recommended_nominal_wall_mm: r2(nominal_wall),
        recommended_rib_thickness_mm: rec_rib_t,
        recommended_max_rib_height_mm: rec_rib_h,
        dfm_warnings,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use makepad_csg_cad::{extrude, Region};

    #[test]
    fn mold_dfm_measures_uniform_plate_wall_and_flat_parting() {
        let m = extrude(&[Region::rect(60.0, 40.0)], 2.5, 0.0, false).unwrap();
        let tris: Vec<Triangle> = m
            .triangles
            .iter()
            .map(|t| {
                t.map(|i| {
                    let v = m.vertices[i as usize];
                    [v.x as f32, v.y as f32, v.z as f32]
                })
            })
            .collect();
        let rep = analyze_mold_dfm(&tris, &MoldDfmRequest::default()).unwrap();
        assert!((rep.wall_median_mm - 2.5).abs() < 0.2, "median={}", rep.wall_median_mm);
        assert_eq!(rep.best_pull_axis, "Z");
        assert!(rep.parting_segment_count > 0);
        assert!(rep.recommended_rib_thickness_mm <= 1.6);
    }
}
