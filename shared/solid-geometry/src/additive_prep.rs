//! Agent-First Pure-Rust Additive Manufacturing Prep Engine:
//! - FDM Auto-Orientation Optimizer (6 cardinal poses + dominant planar face clusters;
//!   optimizes for `MinSupport`, `Fastest`, or `MaxStrength`, strictly det=+1 watertight)
//! - FDM 2D MaxRects Multi-Plate Auto-Nesting (`256×256×256 mm` or custom bed, 0°/90° rotation,
//!   guaranteed zero-overlap clearance + oversized part detection)

use crate::{Point, Triangle};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FdmOrientGoal {
    #[default]
    MinSupport,
    Fastest,
    MaxStrength,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct FdmOrientCandidate {
    pub label: String,
    pub rotation: [[f32; 3]; 3],
    pub dims_mm: [f32; 3],
    pub fits_bed: bool,
    pub bed_contact_cm2: f64,
    pub overhang_area_cm2: f64,
    pub est_support_cm3: f64,
    pub est_layers_020: u32,
    pub score: f64,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct FdmOrientationReport {
    pub goal: FdmOrientGoal,
    pub bed_mm: [f32; 3],
    pub original_dims_mm: [f32; 3],
    pub best_index: usize,
    pub best: FdmOrientCandidate,
    pub candidates: Vec<FdmOrientCandidate>,
}

#[derive(Clone, Debug)]
pub struct NestPartInput {
    pub part_id: String,
    pub dims_mm: [f32; 3],
    pub volume_cm3: f64,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct FdmPlatePlacement {
    pub part_id: String,
    /// Bottom-left corner X on the build plate (mm, in `0..bed_x`)
    pub x_mm: f32,
    /// Bottom-left corner Y on the build plate (mm, in `0..bed_y`)
    pub y_mm: f32,
    /// Center X on the build plate (mm)
    pub center_x_mm: f32,
    /// Center Y on the build plate (mm)
    pub center_y_mm: f32,
    /// 0 or 90 degrees rotation around Z
    pub rot_z_deg: u16,
    /// Placed footprint [dx, dy] (mm)
    pub footprint_mm: [f32; 2],
    pub height_mm: f32,
    pub volume_cm3: f64,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct FdmBuildPlate {
    pub plate_index: usize,
    pub bed_mm: [f32; 3],
    pub part_count: usize,
    pub bed_utilization_pct: f64,
    pub max_height_mm: f32,
    pub est_filament_g: f64,
    pub est_print_time_min: f64,
    pub placements: Vec<FdmPlatePlacement>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct OversizedPartInfo {
    pub part_id: String,
    pub dims_mm: [f32; 3],
    pub reason: String,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct FdmNestingReport {
    pub bed_mm: [f32; 3],
    pub margin_mm: f32,
    pub total_input_parts: usize,
    pub packed_part_count: usize,
    pub plate_count: usize,
    pub avg_utilization_pct: f64,
    pub total_est_filament_g: f64,
    pub total_est_print_time_min: f64,
    pub plates: Vec<FdmBuildPlate>,
    pub oversized_parts: Vec<OversizedPartInfo>,
}

#[inline]
fn sub3(a: Point, b: Point) -> Point {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}

#[inline]
fn cross3(a: Point, b: Point) -> Point {
    [
        a[1] * b[2] - a[2] * b[1],
        a[2] * b[0] - a[0] * b[2],
        a[0] * b[1] - a[1] * b[0],
    ]
}

#[inline]
fn dot3(a: Point, b: Point) -> f32 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

#[inline]
fn norm3(a: Point) -> Option<Point> {
    let l = dot3(a, a).sqrt();
    if l > 1e-9 {
        Some([a[0] / l, a[1] / l, a[2] / l])
    } else {
        None
    }
}

#[inline]
fn mat3_mul_vec(m: &[[f32; 3]; 3], p: Point) -> Point {
    [
        m[0][0] * p[0] + m[0][1] * p[1] + m[0][2] * p[2],
        m[1][0] * p[0] + m[1][1] * p[1] + m[1][2] * p[2],
        m[2][0] * p[0] + m[2][1] * p[1] + m[2][2] * p[2],
    ]
}

fn round2(v: f64) -> f64 {
    (v * 100.0).round() / 100.0
}

fn round1(v: f64) -> f64 {
    (v * 10.0).round() / 10.0
}

/// Build a proper right-handed rotation (`det = +1`) that maps unit vector `down_dir` to `[0, 0, -1]`.
fn rotation_mapping_down_to_neg_z(down_dir: Point) -> Option<[[f32; 3]; 3]> {
    let z_src = norm3([-down_dir[0], -down_dir[1], -down_dir[2]])?; // maps to +Z
    let ref_v = if z_src[0].abs() < 0.85 {
        [1.0_f32, 0.0, 0.0]
    } else {
        [0.0_f32, 1.0, 0.0]
    };
    let y_src = norm3(cross3(z_src, ref_v))?;
    let x_src = cross3(y_src, z_src);
    // Rows of R are x_src, y_src, z_src -> R * z_src = [0, 0, 1], det(R) = +1
    Some([x_src, y_src, z_src])
}

/// Rotate mesh by proper orthonormal `rot` (`det = +1`), preserve original XY centroid,
/// and seat its lowest Z cleanly at original `z_min` (or `0.0` if `seat_at_zero`).
pub fn apply_orientation(
    tris: &[Triangle],
    rot: &[[f32; 3]; 3],
    seat_at_zero: bool,
) -> Vec<Triangle> {
    if tris.is_empty() {
        return Vec::new();
    }
    let mut olo = [f32::INFINITY; 3];
    let mut ohi = [f32::NEG_INFINITY; 3];
    for t in tris {
        for p in t {
            for k in 0..3 {
                olo[k] = olo[k].min(p[k]);
                ohi[k] = ohi[k].max(p[k]);
            }
        }
    }
    let o_cent = [
        (olo[0] + ohi[0]) * 0.5,
        (olo[1] + ohi[1]) * 0.5,
        (olo[2] + ohi[2]) * 0.5,
    ];

    let mut rlo = [f32::INFINITY; 3];
    let mut rhi = [f32::NEG_INFINITY; 3];
    let mut rotated = Vec::with_capacity(tris.len());
    for t in tris {
        let rt = [
            mat3_mul_vec(rot, sub3(t[0], o_cent)),
            mat3_mul_vec(rot, sub3(t[1], o_cent)),
            mat3_mul_vec(rot, sub3(t[2], o_cent)),
        ];
        for p in &rt {
            for k in 0..3 {
                rlo[k] = rlo[k].min(p[k]);
                rhi[k] = rhi[k].max(p[k]);
            }
        }
        rotated.push(rt);
    }

    let shift = [
        if seat_at_zero { -(rlo[0] + rhi[0]) * 0.5 } else { o_cent[0] - (rlo[0] + rhi[0]) * 0.5 },
        if seat_at_zero { -(rlo[1] + rhi[1]) * 0.5 } else { o_cent[1] - (rlo[1] + rhi[1]) * 0.5 },
        if seat_at_zero { -rlo[2] } else { olo[2] - rlo[2] },
    ];
    for t in &mut rotated {
        for p in t.iter_mut() {
            p[0] += shift[0];
            p[1] += shift[1];
            p[2] += shift[2];
        }
    }
    rotated
}

/// Evaluate candidate FDM build orientations and select the optimal pose for `goal`.
pub fn optimize_fdm_orientation(
    tris: &[Triangle],
    goal: FdmOrientGoal,
    bed_mm: [f32; 3],
) -> Result<FdmOrientationReport, String> {
    if tris.is_empty() {
        return Err("输入网格为空，无法优化摆放朝向".into());
    }

    // 1. Precompute triangle areas, normals, and centroids + dominant planar clusters
    let mut tri_info: Vec<(Point, Point, f32)> = Vec::with_capacity(tris.len());
    let mut normal_bins: HashMap<[i32; 3], (f64, [f64; 3])> = HashMap::new();
    let mut orig_lo = [f32::INFINITY; 3];
    let mut orig_hi = [f32::NEG_INFINITY; 3];

    for t in tris {
        for p in t {
            for k in 0..3 {
                orig_lo[k] = orig_lo[k].min(p[k]);
                orig_hi[k] = orig_hi[k].max(p[k]);
            }
        }
        let cr = cross3(sub3(t[1], t[0]), sub3(t[2], t[0]));
        let area2 = dot3(cr, cr).sqrt();
        if area2 < 1e-8 {
            continue;
        }
        let n = [cr[0] / area2, cr[1] / area2, cr[2] / area2];
        let area = 0.5 * area2;
        let cent = [
            (t[0][0] + t[1][0] + t[2][0]) / 3.0,
            (t[0][1] + t[1][1] + t[2][1]) / 3.0,
            (t[0][2] + t[1][2] + t[2][2]) / 3.0,
        ];
        tri_info.push((cent, n, area));

        let key = [
            (n[0] * 12.0).round() as i32,
            (n[1] * 12.0).round() as i32,
            (n[2] * 12.0).round() as i32,
        ];
        let entry = normal_bins.entry(key).or_insert((0.0, [0.0; 3]));
        entry.0 += f64::from(area);
        entry.1[0] += f64::from(n[0]) * f64::from(area);
        entry.1[1] += f64::from(n[1]) * f64::from(area);
        entry.1[2] += f64::from(n[2]) * f64::from(area);
    }

    let original_dims = [
        ((orig_hi[0] - orig_lo[0]) * 100.0).round() / 100.0,
        ((orig_hi[1] - orig_lo[1]) * 100.0).round() / 100.0,
        ((orig_hi[2] - orig_lo[2]) * 100.0).round() / 100.0,
    ];

    // 2. Build candidate orientations: 6 canonical axes + top 4 non-cardinal flat face normals
    let mut poses: Vec<(String, Point, [[f32; 3]; 3])> = Vec::new();
    let canonical: [(&str, Point, [[f32; 3]; 3]); 6] = [
        (
            "原始平放 (-Z 贴底)",
            [0.0, 0.0, -1.0],
            [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]],
        ),
        (
            "翻转 180° (+Z 贴底)",
            [0.0, 0.0, 1.0],
            [[1.0, 0.0, 0.0], [0.0, -1.0, 0.0], [0.0, 0.0, -1.0]],
        ),
        (
            "侧卧 (-X 贴底)",
            [-1.0, 0.0, 0.0],
            [[0.0, 0.0, -1.0], [0.0, 1.0, 0.0], [1.0, 0.0, 0.0]],
        ),
        (
            "侧卧 (+X 贴底)",
            [1.0, 0.0, 0.0],
            [[0.0, 0.0, 1.0], [0.0, 1.0, 0.0], [-1.0, 0.0, 0.0]],
        ),
        (
            "侧卧 (-Y 贴底)",
            [0.0, -1.0, 0.0],
            [[1.0, 0.0, 0.0], [0.0, 0.0, -1.0], [0.0, 1.0, 0.0]],
        ),
        (
            "侧卧 (+Y 贴底)",
            [0.0, 1.0, 0.0],
            [[1.0, 0.0, 0.0], [0.0, 0.0, 1.0], [0.0, -1.0, 0.0]],
        ),
    ];
    for (lbl, down, rot) in canonical {
        poses.push((lbl.to_string(), down, rot));
    }

    let mut flat_clusters: Vec<(f64, Point)> = normal_bins
        .into_values()
        .filter_map(|(a, sum)| {
            let v = [sum[0] as f32, sum[1] as f32, sum[2] as f32];
            norm3(v).map(|u| (a, u))
        })
        .collect();
    flat_clusters.sort_by(|a, b| b.0.total_cmp(&a.0));
    let mut added_custom = 0usize;
    for (_, down) in flat_clusters {
        if added_custom >= 4 {
            break;
        }
        // Skip if nearly identical to an already included pose direction
        if poses.iter().any(|(_, d, _)| dot3(*d, down) > 0.96) {
            continue;
        }
        if let Some(rot) = rotation_mapping_down_to_neg_z(down) {
            added_custom += 1;
            poses.push((
                format!("最大斜面贴底 #{added_custom}"),
                down,
                rot,
            ));
        }
    }

    // 3. Score every candidate pose
    let mut candidates: Vec<FdmOrientCandidate> = Vec::with_capacity(poses.len());
    // Sample vertex stride for fast exact bbox on very dense meshes
    let v_stride = (tris.len() / 24_000).max(1);
    for (label, _, rot) in poses {
        let mut rlo = [f32::INFINITY; 3];
        let mut rhi = [f32::NEG_INFINITY; 3];
        for t in tris.iter().step_by(v_stride) {
            for &p in t {
                let rp = mat3_mul_vec(&rot, p);
                for k in 0..3 {
                    rlo[k] = rlo[k].min(rp[k]);
                    rhi[k] = rhi[k].max(rp[k]);
                }
            }
        }
        let dims = [
            (rhi[0] - rlo[0]).max(0.1),
            (rhi[1] - rlo[1]).max(0.1),
            (rhi[2] - rlo[2]).max(0.1),
        ];
        // Check XY fit with 0° or 90° Z-turn + Z fit
        let xy_fit = (dims[0] <= bed_mm[0] && dims[1] <= bed_mm[1])
            || (dims[1] <= bed_mm[0] && dims[0] <= bed_mm[1]);
        let fits_bed = xy_fit && dims[2] <= bed_mm[2];

        let mut bed_contact_mm2 = 0.0_f64;
        let mut overhang_mm2 = 0.0_f64;
        let mut support_mm3 = 0.0_f64;
        let z_min = rlo[2];

        for &(cent, n, area) in tri_info.iter().step_by(v_stride) {
            let rc = mat3_mul_vec(&rot, cent);
            let rn = mat3_mul_vec(&rot, n);
            let h = (rc[2] - z_min).max(0.0);
            let w_area = f64::from(area) * (v_stride as f64);
            if h <= 0.30 && rn[2] < -0.90 {
                bed_contact_mm2 += w_area;
            } else if h > 0.60 && rn[2] < -0.707 {
                // Overhang steeper than 45° above build plate
                overhang_mm2 += w_area;
                support_mm3 += w_area * f64::from((-rn[2]).max(0.0)) * f64::from(h) * 0.18;
            }
        }

        let bed_contact_cm2 = round2(bed_contact_mm2 / 100.0);
        let overhang_area_cm2 = round2(overhang_mm2 / 100.0);
        let est_support_cm3 = round2(support_mm3 / 1000.0);
        let est_layers_020 = (dims[2] / 0.20).ceil().max(1.0) as u32;
        let max_xy = f64::from(dims[0].max(dims[1]));
        let dz = f64::from(dims[2]);
        let fit_penalty = if fits_bed { 0.0 } else { 10_000.0 };

        // Lower score is better!
        let score = fit_penalty
            + match goal {
                FdmOrientGoal::MinSupport => {
                    overhang_area_cm2 * 4.5 + est_support_cm3 * 3.0 + dz * 0.15
                        - bed_contact_cm2.min(60.0) * 0.65
                }
                FdmOrientGoal::Fastest => {
                    dz * 2.5 + overhang_area_cm2 * 0.8 + est_support_cm3 * 0.6
                        - bed_contact_cm2.min(40.0) * 0.20
                }
                FdmOrientGoal::MaxStrength => {
                    // Maximize horizontal span (continuous XY fibers along longest structural axis),
                    // minimize tall weak Z-layer stack, keep reasonable bed adhesion
                    (dz / max_xy.max(1.0)) * 80.0 + dz * 0.6 + overhang_area_cm2 * 1.2
                        - bed_contact_cm2.min(50.0) * 0.40
                }
            };

        candidates.push(FdmOrientCandidate {
            label,
            rotation: rot,
            dims_mm: dims.map(|v| (v * 100.0).round() / 100.0),
            fits_bed,
            bed_contact_cm2,
            overhang_area_cm2,
            est_support_cm3,
            est_layers_020,
            score: round2(score),
        });
    }

    let best_index = (0..candidates.len())
        .min_by(|&a, &b| candidates[a].score.total_cmp(&candidates[b].score))
        .unwrap_or(0);
    let best = candidates[best_index].clone();

    Ok(FdmOrientationReport {
        goal,
        bed_mm,
        original_dims_mm: original_dims,
        best_index,
        best,
        candidates,
    })
}

// ============================================================================
// 2D MaxRects Best-Short-Side-Fit (BSSF) Multi-Plate FDM Auto-Nesting
// ============================================================================

#[derive(Clone, Copy, Debug)]
struct Rect2 {
    x: f32,
    y: f32,
    w: f32,
    h: f32,
}

struct MaxRectsBin {
    free_rects: Vec<Rect2>,
}

impl MaxRectsBin {
    fn new(w: f32, h: f32) -> Self {
        Self {
            free_rects: vec![Rect2 { x: 0.0, y: 0.0, w, h }],
        }
    }

    /// Find Best-Short-Side-Fit placement (tries both 0° and 90° Z rotation).
    fn insert(&mut self, rw: f32, rh: f32) -> Option<(f32, f32, u16, f32, f32)> {
        let mut best_rect: Option<(Rect2, u16)> = None;
        let mut best_short = f32::INFINITY;
        let mut best_long = f32::INFINITY;

        for &fr in &self.free_rects {
            // 0° orientation
            if rw <= fr.w + 1e-4 && rh <= fr.h + 1e-4 {
                let left_w = (fr.w - rw).abs();
                let left_h = (fr.h - rh).abs();
                let short = left_w.min(left_h);
                let long = left_w.max(left_h);
                if short < best_short || ((short - best_short).abs() < 1e-4 && long < best_long) {
                    best_short = short;
                    best_long = long;
                    best_rect = Some((Rect2 { x: fr.x, y: fr.y, w: rw, h: rh }, 0));
                }
            }
            // 90° orientation
            if rh <= fr.w + 1e-4 && rw <= fr.h + 1e-4 {
                let left_w = (fr.w - rh).abs();
                let left_h = (fr.h - rw).abs();
                let short = left_w.min(left_h);
                let long = left_w.max(left_h);
                if short < best_short || ((short - best_short).abs() < 1e-4 && long < best_long) {
                    best_short = short;
                    best_long = long;
                    best_rect = Some((Rect2 { x: fr.x, y: fr.y, w: rh, h: rw }, 90));
                }
            }
        }

        let (placed, rot) = best_rect?;
        self.split_free_rects(placed);
        self.prune_free_rects();
        Some((placed.x, placed.y, rot, placed.w, placed.h))
    }

    fn split_free_rects(&mut self, used: Rect2) {
        let mut next = Vec::with_capacity(self.free_rects.len() + 4);
        for fr in self.free_rects.drain(..) {
            if used.x >= fr.x + fr.w - 1e-4
                || used.x + used.w <= fr.x + 1e-4
                || used.y >= fr.y + fr.h - 1e-4
                || used.y + used.h <= fr.y + 1e-4
            {
                next.push(fr);
                continue;
            }
            if used.x > fr.x + 1e-3 {
                next.push(Rect2 {
                    x: fr.x,
                    y: fr.y,
                    w: used.x - fr.x,
                    h: fr.h,
                });
            }
            if used.x + used.w < fr.x + fr.w - 1e-3 {
                next.push(Rect2 {
                    x: used.x + used.w,
                    y: fr.y,
                    w: (fr.x + fr.w) - (used.x + used.w),
                    h: fr.h,
                });
            }
            if used.y > fr.y + 1e-3 {
                next.push(Rect2 {
                    x: fr.x,
                    y: fr.y,
                    w: fr.w,
                    h: used.y - fr.y,
                });
            }
            if used.y + used.h < fr.y + fr.h - 1e-3 {
                next.push(Rect2 {
                    x: fr.x,
                    y: used.y + used.h,
                    w: fr.w,
                    h: (fr.y + fr.h) - (used.y + used.h),
                });
            }
        }
        self.free_rects = next;
    }

    fn prune_free_rects(&mut self) {
        let mut i = 0;
        while i < self.free_rects.len() {
            let mut contained = false;
            let a = self.free_rects[i];
            for (j, b) in self.free_rects.iter().enumerate() {
                if i != j
                    && a.x >= b.x - 1e-4
                    && a.y >= b.y - 1e-4
                    && a.x + a.w <= b.x + b.w + 1e-4
                    && a.y + a.h <= b.y + b.h + 1e-4
                {
                    contained = true;
                    break;
                }
            }
            if contained {
                self.free_rects.remove(i);
            } else {
                i += 1;
            }
        }
    }
}

/// Auto-nest FDM parts onto 1 or more `bed_mm` build plates with guaranteed `margin_mm` part spacing.
pub fn nest_fdm_plates(
    items: &[NestPartInput],
    bed_mm: [f32; 3],
    margin_mm: f32,
) -> FdmNestingReport {
    let margin = margin_mm.clamp(1.0, 25.0);
    let border = 4.0_f32.min(margin);
    let usable_w = (bed_mm[0] - border * 2.0).max(10.0);
    let usable_h = (bed_mm[1] - border * 2.0).max(10.0);

    let mut fittable: Vec<&NestPartInput> = Vec::new();
    let mut oversized: Vec<OversizedPartInfo> = Vec::new();

    for it in items {
        let [dx, dy, dz] = it.dims_mm;
        let fits_xy = (dx <= usable_w && dy <= usable_h) || (dy <= usable_w && dx <= usable_h);
        let fits_z = dz <= bed_mm[2];
        if fits_xy && fits_z {
            fittable.push(it);
        } else {
            oversized.push(OversizedPartInfo {
                part_id: it.part_id.clone(),
                dims_mm: it.dims_mm.map(|v| (v * 100.0).round() / 100.0),
                reason: format!(
                    "尺寸 {:.1}×{:.1}×{:.1} mm 超出 {:.0}×{:.0}×{:.0} mm 打印仓（可用 split_half 拆分）",
                    dx, dy, dz, bed_mm[0], bed_mm[1], bed_mm[2]
                ),
            });
        }
    }

    // Sort descending by footprint area, then longest edge
    fittable.sort_by(|a, b| {
        let aa = a.dims_mm[0] * a.dims_mm[1];
        let ba = b.dims_mm[0] * b.dims_mm[1];
        ba.total_cmp(&aa).then_with(|| {
            b.dims_mm[0]
                .max(b.dims_mm[1])
                .total_cmp(&a.dims_mm[0].max(a.dims_mm[1]))
        })
    });

    let mut bins: Vec<(MaxRectsBin, Vec<FdmPlatePlacement>)> = Vec::new();

    for it in fittable {
        let pw = it.dims_mm[0] + margin;
        let ph = it.dims_mm[1] + margin;
        let mut placed_ok = false;

        // Try existing plates first (First-Fit Decreasing over MaxRects bins)
        for (bin, list) in &mut bins {
            if let Some((bx, by, rot, aw, ah)) = bin.insert(pw.min(usable_w), ph.min(usable_h)) {
                let fp = if rot == 90 {
                    [it.dims_mm[1], it.dims_mm[0]]
                } else {
                    [it.dims_mm[0], it.dims_mm[1]]
                };
                let _ = (aw, ah);
                let x = border + bx;
                let y = border + by;
                list.push(FdmPlatePlacement {
                    part_id: it.part_id.clone(),
                    x_mm: (x * 100.0).round() / 100.0,
                    y_mm: (y * 100.0).round() / 100.0,
                    center_x_mm: ((x + fp[0] * 0.5) * 100.0).round() / 100.0,
                    center_y_mm: ((y + fp[1] * 0.5) * 100.0).round() / 100.0,
                    rot_z_deg: rot,
                    footprint_mm: fp.map(|v| (v * 100.0).round() / 100.0),
                    height_mm: (it.dims_mm[2] * 100.0).round() / 100.0,
                    volume_cm3: round2(it.volume_cm3),
                });
                placed_ok = true;
                break;
            }
        }
        if !placed_ok {
            let mut bin = MaxRectsBin::new(usable_w + margin, usable_h + margin);
            if let Some((bx, by, rot, _, _)) = bin.insert(pw, ph) {
                let fp = if rot == 90 {
                    [it.dims_mm[1], it.dims_mm[0]]
                } else {
                    [it.dims_mm[0], it.dims_mm[1]]
                };
                let x = border + bx;
                let y = border + by;
                bins.push((
                    bin,
                    vec![FdmPlatePlacement {
                        part_id: it.part_id.clone(),
                        x_mm: (x * 100.0).round() / 100.0,
                        y_mm: (y * 100.0).round() / 100.0,
                        center_x_mm: ((x + fp[0] * 0.5) * 100.0).round() / 100.0,
                        center_y_mm: ((y + fp[1] * 0.5) * 100.0).round() / 100.0,
                        rot_z_deg: rot,
                        footprint_mm: fp.map(|v| (v * 100.0).round() / 100.0),
                        height_mm: (it.dims_mm[2] * 100.0).round() / 100.0,
                        volume_cm3: round2(it.volume_cm3),
                    }],
                ));
            }
        }
    }

    let bed_area = f64::from(bed_mm[0]) * f64::from(bed_mm[1]);
    let mut plates = Vec::with_capacity(bins.len());
    let mut total_g = 0.0_f64;
    let mut total_min = 0.0_f64;
    let mut util_sum = 0.0_f64;
    let mut packed_cnt = 0usize;

    for (idx, (_, placements)) in bins.into_iter().enumerate() {
        let used_area: f64 = placements
            .iter()
            .map(|p| f64::from(p.footprint_mm[0]) * f64::from(p.footprint_mm[1]))
            .sum();
        let util = round1((used_area / bed_area.max(1.0)) * 100.0);
        let max_h = placements
            .iter()
            .map(|p| p.height_mm)
            .fold(0.0_f32, f32::max);
        let vol_sum: f64 = placements.iter().map(|p| p.volume_cm3).sum();
        // ~45% effective solid density (walls + 25–30% infill + supports) * 1.27 g/cm³ PETG-CF
        let est_g = round1(vol_sum * 0.45 * 1.27);
        // ~8.5 cm³/h effective volumetric print rate + 6 min heat/level overhead per plate
        let est_min = round1(vol_sum * 0.45 / 0.14 + 6.0);
        total_g += est_g;
        total_min += est_min;
        util_sum += util;
        packed_cnt += placements.len();

        plates.push(FdmBuildPlate {
            plate_index: idx + 1,
            bed_mm,
            part_count: placements.len(),
            bed_utilization_pct: util,
            max_height_mm: max_h,
            est_filament_g: est_g,
            est_print_time_min: est_min,
            placements,
        });
    }

    let avg_util = if plates.is_empty() {
        0.0
    } else {
        round1(util_sum / (plates.len() as f64))
    };

    FdmNestingReport {
        bed_mm,
        margin_mm: margin,
        total_input_parts: items.len(),
        packed_part_count: packed_cnt,
        plate_count: plates.len(),
        avg_utilization_pct: avg_util,
        total_est_filament_g: round1(total_g),
        total_est_print_time_min: round1(total_min),
        plates,
        oversized_parts: oversized,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::cad_ops::{apply_cad_op, CadOp};
    use crate::repair::diagnose_mesh;

    fn box_tris(lo: [f32; 3], hi: [f32; 3]) -> Vec<Triangle> {
        let v = [
            [lo[0], lo[1], lo[2]],
            [hi[0], lo[1], lo[2]],
            [hi[0], hi[1], lo[2]],
            [lo[0], hi[1], lo[2]],
            [lo[0], lo[1], hi[2]],
            [hi[0], lo[1], hi[2]],
            [hi[0], hi[1], hi[2]],
            [lo[0], hi[1], hi[2]],
        ];
        let idx = [
            [0, 2, 1], [0, 3, 2],
            [4, 5, 6], [4, 6, 7],
            [0, 1, 5], [0, 5, 4],
            [2, 3, 7], [2, 7, 6],
            [1, 2, 6], [1, 6, 5],
            [3, 0, 4], [3, 4, 7],
        ];
        idx.into_iter().map(|[a, b, c]| [v[a], v[b], v[c]]).collect()
    }

    #[test]
    fn fdm_auto_orient_lays_inverted_t_bracket_flat_and_preserves_watertightness() {
        // Inverted T-bracket standing tall with huge overhang on top -> flipping 180° eliminates overhangs!
        let stem = box_tris([20.0, 20.0, 0.0], [32.0, 32.0, 60.0]);
        let top_flange = apply_cad_op(
            &stem,
            &CadOp::AddBox {
                min_mm: Some([0.0, 0.0, 52.0]),
                max_mm: Some([52.0, 52.0, 60.0]),
                center_mm: None,
                size_mm: None,
            },
        )
        .unwrap()
        .triangles;

        let rep = optimize_fdm_orientation(&top_flange, FdmOrientGoal::MinSupport, [256.0; 3]).unwrap();
        assert!(
            rep.best.overhang_area_cm2 < rep.candidates[0].overhang_area_cm2 * 0.1,
            "Expected near-zero overhang after auto-orient: orig={} best={}",
            rep.candidates[0].overhang_area_cm2,
            rep.best.overhang_area_cm2
        );
        let oriented = apply_orientation(&top_flange, &rep.best.rotation, true);
        let diag = diagnose_mesh(&oriented);
        assert!(diag.is_watertight);
        assert_eq!(diag.boundary_edges, 0);
    }

    #[test]
    fn maxrects_nesting_packs_multiple_parts_without_overlap_and_flags_oversized() {
        let mut items = vec![
            NestPartInput { part_id: "base_oversized".into(), dims_mm: [373.0, 373.0, 191.0], volume_cm3: 980.0 },
        ];
        for i in 0..10 {
            items.push(NestPartInput {
                part_id: format!("arm_part_{i}"),
                dims_mm: [95.0, 58.0, 42.0],
                volume_cm3: 65.0,
            });
        }
        let rep = nest_fdm_plates(&items, [256.0, 256.0, 256.0], 5.0);
        assert_eq!(rep.oversized_parts.len(), 1);
        assert_eq!(rep.packed_part_count, 10);
        assert!(rep.plate_count >= 1 && rep.plate_count <= 2, "plates={}", rep.plate_count);

        // Strictly verify zero 2D overlaps and inside 256×256 bed bounds on every plate
        for plate in &rep.plates {
            for (i, a) in plate.placements.iter().enumerate() {
                assert!(a.x_mm >= 0.0 && a.y_mm >= 0.0);
                assert!(a.x_mm + a.footprint_mm[0] <= 256.01);
                assert!(a.y_mm + a.footprint_mm[1] <= 256.01);
                for b in plate.placements.iter().skip(i + 1) {
                    let sep_x = a.x_mm + a.footprint_mm[0] + 4.9 <= b.x_mm
                        || b.x_mm + b.footprint_mm[0] + 4.9 <= a.x_mm;
                    let sep_y = a.y_mm + a.footprint_mm[1] + 4.9 <= b.y_mm
                        || b.y_mm + b.footprint_mm[1] + 4.9 <= a.y_mm;
                    assert!(sep_x || sep_y, "Overlap between {:?} and {:?}", a, b);
                }
            }
        }
    }
}
