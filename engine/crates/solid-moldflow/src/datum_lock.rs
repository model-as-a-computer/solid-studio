//! ADR-22. Geometric candidates and directed, unapplied corrections.
//! A hole diameter does not prove a thread, bearing fit or insert specification.
//! The user must confirm suggested pre-bores before a design can change.

use solid_geometry::allowance::{Rule,Kind};
use std::collections::BTreeMap;
use crate::bvh_undercut::{load_part_mesh, TriMeshMm};
use solid_domain::{
    AssemblyGraph, CrossProcessOffsetRule, DatumLockAndOffsetReport, LockedDatumFeature,
    ProcessKind, SpatialPinRecord,
};
use std::collections::{HashMap, HashSet, VecDeque};
use std::path::Path;

fn round2(v: f64) -> f64 {
    (v * 100.0).round() / 100.0
}

fn round3(v: f64) -> f64 {
    (v * 1000.0).round() / 1000.0
}

/// User-supplied 3D spatial pin (click-to-comment on any face/bore in the 3D viewport).
#[derive(Debug, Clone)]
pub struct SpatialPinInput {
    pub pin_id: String,
    pub part_id: String,
    pub xyz: [f64; 3],
    pub comment: String,
    pub tolerance_override: Option<String>,
}

/// Request for `datum_lock_and_offset` (Tool 61).
#[derive(Debug, Clone)]
pub struct DatumLockRequest<'a> {
    pub assembly: &'a AssemblyGraph,
    pub source_path: &'a str,
    pub project_dir: Option<&'a Path>,
    pub spatial_pins: &'a [SpatialPinInput],
}

/// Extracted cylindrical feature (bore or external shaft/boss) directly from triangle geometry.
#[derive(Debug, Clone)]
pub struct DetectedCylinder {
    pub axis_idx: usize,
    pub axis_dir: [f64; 3],
    pub center_mm: [f64; 3],
    pub diameter_mm: f64,
    pub axial_span_mm: f64,
    pub is_internal_bore: bool,
    pub circularity_err: f64,
}

/// Real ISO 286-2 `H7` upper tolerance (mm) by nominal bore diameter band (lower tol = `0.000`).
pub fn iso_h7_upper_tol_mm(diameter_mm: f64) -> f64 {
    if diameter_mm <= 3.0 {
        0.010
    } else if diameter_mm <= 6.0 {
        0.012
    } else if diameter_mm <= 10.0 {
        0.015
    } else if diameter_mm <= 18.0 {
        0.018
    } else if diameter_mm <= 30.0 {
        0.021
    } else if diameter_mm <= 50.0 {
        0.025
    } else if diameter_mm <= 80.0 {
        0.030
    } else {
        0.035
    }
}

/// Map a small plastic fastener hole diameter to standard metric thread + brass heat-set insert pre-bore.
pub fn heat_set_insert_for_bore(diameter_mm: f64) -> Option<(&'static str, f64, &'static str)> {
    if (1.8..2.65).contains(&diameter_mm) {
        Some(("M2.5 Brass Heat-Set Insert", 3.8, "M2.5×0.45-6H"))
    } else if (2.65..3.65).contains(&diameter_mm) {
        Some(("M3 Brass Heat-Set Insert (OD 4.6mm)", 4.6, "M3×0.5-6H"))
    } else if (3.65..4.75).contains(&diameter_mm) {
        Some(("M4 Brass Heat-Set Insert (OD 5.6mm)", 5.6, "M4×0.7-6H"))
    } else if (4.75..5.95).contains(&diameter_mm) {
        Some(("M5 Brass Heat-Set Insert (OD 6.4mm)", 6.4, "M5×0.8-6H"))
    } else if (5.95..7.2).contains(&diameter_mm) {
        Some(("M6 Brass Heat-Set Insert (OD 8.0mm)", 8.0, "M6×1.0-6H"))
    } else {
        None
    }
}

/// Cross-process unilateral clearance offset table (`ADR-22`, in mm) given mating processes `(a, b)`.
pub fn cross_process_clearance_mm(a: ProcessKind, b: ProcessKind) -> (f64, bool) {
    // Returns `(offset_mm, relieve_b)` where the lower-precision process is relieved.
    let prec_rank = |p: ProcessKind| -> u8 {
        match p {
            ProcessKind::Cnc => 1,
            ProcessKind::StandardHardware => 1,
            ProcessKind::Sla => 2,
            ProcessKind::Mold => 3,
            ProcessKind::SlsMjf => 4,
            ProcessKind::Fdm => 5,
        }
    };
    let relieve_b = prec_rank(b) >= prec_rank(a);
    let pair = if prec_rank(a) <= prec_rank(b) {
        (a, b)
    } else {
        (b, a)
    };
    let offset = match pair {
        (ProcessKind::Cnc, ProcessKind::Cnc) => 0.04,
        (ProcessKind::Cnc, ProcessKind::Sla) => 0.10,
        (ProcessKind::Cnc, ProcessKind::Mold) => 0.12,
        (ProcessKind::Cnc, ProcessKind::SlsMjf) => 0.15,
        (ProcessKind::Cnc, ProcessKind::Fdm) => 0.20,
        (ProcessKind::Sla, ProcessKind::Sla) => 0.10,
        (ProcessKind::Sla, ProcessKind::Mold) => 0.12,
        (ProcessKind::Sla, ProcessKind::SlsMjf) => 0.15,
        (ProcessKind::Sla, ProcessKind::Fdm) => 0.20,
        (ProcessKind::Mold, ProcessKind::Mold) => 0.10,
        (ProcessKind::Mold, ProcessKind::SlsMjf) => 0.14,
        (ProcessKind::Mold, ProcessKind::Fdm) => 0.20,
        (ProcessKind::SlsMjf, ProcessKind::SlsMjf) => 0.15,
        (ProcessKind::SlsMjf, ProcessKind::Fdm) => 0.20,
        (ProcessKind::Fdm, ProcessKind::Fdm) => 0.22,
        _ => 0.12,
    };
    (offset, relieve_b)
}

/// Detect real cylindrical bores & shafts directly from a triangle mesh using normal-azimuth
/// clustering + Kåsa 2D least-squares circle fitting along principal axes (`X`, `Y`, `Z`).
pub fn detect_cylinders_from_mesh(mesh: &TriMeshMm) -> Vec<DetectedCylinder> {
    let mut found: Vec<DetectedCylinder> = Vec::new();
    let n_tris = mesh.tris.len();
    if n_tris < 12 {
        return found;
    }

    // Build vertex-sharing triangle adjacency (quantized to 0.05 mm to bridge unindexed STL triangles)
    let mut vert_map: HashMap<(i64, i64, i64), Vec<usize>> = HashMap::with_capacity(n_tris);
    for (ti, tri) in mesh.tris.iter().enumerate() {
        for p in tri {
            let key = (
                (p[0] * 20.0).round() as i64,
                (p[1] * 20.0).round() as i64,
                (p[2] * 20.0).round() as i64,
            );
            vert_map.entry(key).or_default().push(ti);
        }
    }

    let mut adj: Vec<Vec<usize>> = vec![Vec::new(); n_tris];
    for tlist in vert_map.values() {
        if tlist.len() > 24 {
            continue;
        }
        for i in 0..tlist.len() {
            for j in (i + 1)..tlist.len() {
                let a = tlist[i];
                let b = tlist[j];
                adj[a].push(b);
                adj[b].push(a);
            }
        }
    }
    for nbrs in &mut adj {
        nbrs.sort_unstable();
        nbrs.dedup();
    }

    let axes: [([f64; 3], usize, usize, usize); 3] = [
        ([1.0, 0.0, 0.0], 0, 1, 2),
        ([0.0, 1.0, 0.0], 1, 0, 2),
        ([0.0, 0.0, 1.0], 2, 0, 1),
    ];

    let mut visited = vec![false; n_tris];
    let mut queue = VecDeque::new();

    for (axis_dir, ax, u_ax, v_ax) in axes {
        visited.fill(false);
        for start in 0..n_tris {
            if visited[start] || mesh.normals[start][ax].abs() > 0.22 {
                continue;
            }
            visited[start] = true;
            queue.clear();
            queue.push_back(start);
            let mut comp: Vec<usize> = Vec::new();
            while let Some(cur) = queue.pop_front() {
                comp.push(cur);
                for &nb in &adj[cur] {
                    if !visited[nb] && mesh.normals[nb][ax].abs() <= 0.22 {
                        visited[nb] = true;
                        queue.push_back(nb);
                    }
                }
            }
            if comp.len() < 10 {
                continue;
            }

            // Require curved azimuth coverage: >= 10 distinct 30° normal bins (rejects flat 4-side boxes!)
            let mut bins = [false; 12];
            for &ti in &comp {
                let n = mesh.normals[ti];
                let ang = n[v_ax].atan2(n[u_ax]); // -PI..PI
                let bi = (((ang + std::f64::consts::PI) / (2.0 * std::f64::consts::PI) * 12.0)
                    .floor() as usize)
                    .min(11);
                bins[bi] = true;
            }
            let covered_bins = bins.iter().filter(|&&b| b).count();
            if covered_bins < 10 {
                continue;
            }

            // Collect 2D projected vertices for Kåsa circle fit
            let mut pts2d: Vec<[f64; 2]> = Vec::with_capacity(comp.len() * 3);
            let mut ax_min = f64::INFINITY;
            let mut ax_max = f64::NEG_INFINITY;
            for &ti in &comp {
                for p in &mesh.tris[ti] {
                    pts2d.push([p[u_ax], p[v_ax]]);
                    ax_min = ax_min.min(p[ax]);
                    ax_max = ax_max.max(p[ax]);
                }
            }
            let axial_span = (ax_max - ax_min).max(0.0);
            if axial_span < 1.0 {
                continue;
            }

            if let Some((cu, cv, radius, rel_err)) = kasa_circle_fit(&pts2d) {
                if !(0.9..=180.0).contains(&radius) || rel_err > 0.001 ||
                    pts2d.iter().any(|[x,y]| ((x-cu).hypot(y-cv)-radius).abs()>0.0015) {
                    continue;
                }
                // A circular arc, a rounded rectangle and a drafted wall
                // are not straight full cylinders.
                let mut angles=pts2d.iter().map(|[x,y]|(y-cv).atan2(x-cu)).collect::<Vec<_>>();
                angles.sort_unstable_by(f64::total_cmp);
                let limit=std::f64::consts::TAU/11.;
                if angles.windows(2).any(|w|w[1]-w[0]>limit)
                    || angles[0]+std::f64::consts::TAU-angles[angles.len()-1]>limit {continue;}
                // Classify internal bore vs external shaft by radial normal dot product
                let mut dot_sum = 0.0_f64;
                for &ti in &comp {
                    let c = mesh.centroids[ti];
                    let n = mesh.normals[ti];
                    let ru = c[u_ax] - cu;
                    let rv = c[v_ax] - cv;
                    dot_sum += ru * n[u_ax] + rv * n[v_ax];
                }
                let is_internal_bore = dot_sum < 0.0;
                let mut center = [0.0; 3];
                center[ax] = 0.5 * (ax_min + ax_max);
                center[u_ax] = cu;
                center[v_ax] = cv;

                // Deduplicate near-identical cylinders
                let dup = found.iter().any(|f| {
                    f.axis_idx == ax
                        && f.is_internal_bore==is_internal_bore
                        && (f.diameter_mm - 2.0 * radius).abs() < 0.001
                        && dist3(f.center_mm, center)<0.001
                });
                if !dup {
                    found.push(DetectedCylinder {
                        axis_idx: ax,
                        axis_dir,
                        center_mm: center,
                        diameter_mm: 2.*radius,
                        axial_span_mm: axial_span,
                        is_internal_bore,
                        circularity_err: round3(rel_err),
                    });
                }
            }
        }
    }

    // Prioritize internal bores and larger precision bearing seats first
    found.sort_by(|a, b| {
        b.is_internal_bore
            .cmp(&a.is_internal_bore)
            .then_with(|| {
                b.diameter_mm
                    .partial_cmp(&a.diameter_mm)
                    .unwrap_or(std::cmp::Ordering::Equal)
            })
    });
    found
}

/// Kåsa algebraic least-squares 2D circle fit `(cu, cv, radius, relative_rms_err)`.
fn kasa_circle_fit(pts: &[[f64; 2]]) -> Option<(f64, f64, f64, f64)> {
    let n = pts.len() as f64;
    if n < 6.0 {
        return None;
    }
    let mean_x = pts.iter().map(|p| p[0]).sum::<f64>() / n;
    let mean_y = pts.iter().map(|p| p[1]).sum::<f64>() / n;

    let mut suu = 0.0;
    let mut suv = 0.0;
    let mut svv = 0.0;
    let mut suuu = 0.0;
    let mut svvv = 0.0;
    let mut suvv = 0.0;
    let mut svuu = 0.0;
    for p in pts {
        let u = p[0] - mean_x;
        let v = p[1] - mean_y;
        suu += u * u;
        suv += u * v;
        svv += v * v;
        suuu += u * u * u;
        svvv += v * v * v;
        suvv += u * v * v;
        svuu += v * u * u;
    }
    let det = suu * svv - suv * suv;
    if det.abs() < 1e-9 {
        return None;
    }
    let rhs1 = 0.5 * (suuu + suvv);
    let rhs2 = 0.5 * (svvv + svuu);
    let uc = (rhs1 * svv - rhs2 * suv) / det;
    let vc = (suu * rhs2 - suv * rhs1) / det;
    let r2 = uc * uc + vc * vc + (suu + svv) / n;
    if r2 <= 1e-6 {
        return None;
    }
    let r = r2.sqrt();
    let cx = mean_x + uc;
    let cy = mean_y + vc;

    let mut err2 = 0.0;
    for p in pts {
        let d = (p[0] - cx).hypot(p[1] - cy) - r;
        err2 += d * d;
    }
    let rms = (err2 / n).sqrt();
    Some((cx, cy, r, rms / r.max(1e-6)))
}

fn dist3(a: [f64; 3], b: [f64; 3]) -> f64 {
    ((a[0] - b[0]).powi(2) + (a[1] - b[1]).powi(2) + (a[2] - b[2]).powi(2)).sqrt()
}

/// Minimum AABB separation distance between two bounding boxes (0.0 if overlapping).
pub fn aabb_gap_mm(min_a: [f32; 3], max_a: [f32; 3], min_b: [f32; 3], max_b: [f32; 3]) -> f64 {
    let mut d2 = 0.0_f64;
    for k in 0..3 {
        let gap = if max_a[k] < min_b[k] {
            (min_b[k] - max_a[k]) as f64
        } else if max_b[k] < min_a[k] {
            (min_a[k] - max_b[k]) as f64
        } else {
            0.0
        };
        d2 += gap * gap;
    }
    d2.sqrt()
}

/// Tool 61 (`ADR-22`): Pure-geometry datum lock, cross-process bilateral offset engine, and 3D spatial pin registry.
#[allow(clippy::disallowed_types, clippy::disallowed_methods)]
pub fn datum_lock_and_offset(req: &DatumLockRequest<'_>) -> Result<DatumLockAndOffsetReport, String> {
    let t0 = std::time::Instant::now();
    let asm = req.assembly;
    let live_ids: HashSet<&str> = asm.parts.iter().map(|p| p.part_id.as_str()).collect();


    if live_ids.is_empty() || live_ids.len() != asm.parts.len() || live_ids.contains("") {
        return Err("Expected distinct, nonempty component IDs".into());
    }
    let urdf_hints_used = false;

    let mut locked_datums: Vec<LockedDatumFeature> = Vec::new();
    let mut cross_process_offsets: Vec<CrossProcessOffsetRule> = Vec::new();
    let mut heat_set_insert_count = 0usize;
    let mut proposed_corrections=BTreeMap::<String,Vec<Rule>>::new();
    let mut datum_seq = 1usize;

    // Load real triangle meshes for all parts (bounded cleanly for fast execution)
    let mut part_meshes: HashMap<String, TriMeshMm> = HashMap::new();
    let mut part_cyls: HashMap<String, Vec<DetectedCylinder>> = HashMap::new();

    for p in &asm.parts {
        let mesh = load_part_mesh(p)?;
        let cyls = detect_cylinders_from_mesh(&mesh);
        for cyl in &cyls {
            let bore_rule=|kind:Kind,after:f64,key:String|Rule{key,kind,axis:cyl.axis_idx,
                center_mm:cyl.center_mm.map(|x|x as f32),before_mm:cyl.diameter_mm as f32,after_mm:after as f32};
            let is_plastic_additive = matches!(
                p.assigned_process,
                ProcessKind::Fdm | ProcessKind::Sla | ProcessKind::SlsMjf
            );
            if cyl.is_internal_bore && cyl.diameter_mm >= 7.5 {
                let upper = iso_h7_upper_tol_mm(cyl.diameter_mm);
                let id = format!("D{:02}", datum_seq);
                datum_seq += 1;
                locked_datums.push(LockedDatumFeature {
                    datum_id: id,
                    part_id: p.part_id.clone(),
                    feature_kind: "cylindrical_bearing_bore".to_string(),
                    axis_dir: cyl.axis_dir,
                    center_mm: cyl.center_mm,
                    nominal_diameter_mm: Some(cyl.diameter_mm),
                    iso_fit_class: format!("Ø{:.2} H7", cyl.diameter_mm),
                    upper_tol_mm: upper,
                    lower_tol_mm: 0.0,
                    draft_forbidden: true,
                    shell_erosion_forbidden: true,
                    heat_set_insert_spec: None,
                    pre_bore_diameter_mm: None,
                    source_detector: "pure_geometry_cylinder_fit".to_string(),
                    rationale_zh: format!(
                        "纯几何圆柱聚类检出 Ø{:.2} mm 精密轴承/轴孔（圆度误差 {:.3}），建议基准 ISO H7 (+{:.3}/-0.000 mm)，严禁拔模与抽壳削薄",
                        cyl.diameter_mm, cyl.circularity_err, upper
                    ),
                });
                // FDM inner-hole pre-expansion rule
                if p.assigned_process == ProcessKind::Fdm {
                    proposed_corrections.entry(p.part_id.clone()).or_default().push(bore_rule(
                        Kind::Bore,cyl.diameter_mm+0.2,locked_datums.last().unwrap().datum_id.clone()));
                    cross_process_offsets.push(CrossProcessOffsetRule {
                        pair_id: format!("fdm_bore_{}_{}", p.part_id, locked_datums.len()),
                        part_a: p.part_id.clone(),
                        process_a: ProcessKind::Fdm,
                        part_b: p.part_id.clone(),
                        process_b: ProcessKind::Fdm,
                        mating_kind: "fdm_inner_hole_compensation".to_string(),
                        nominal_gap_mm: 0.0,
                        unilateral_offset_mm: 0.20,
                        target_part_to_relieve: p.part_id.clone(),
                        heat_set_conversion: None,
                        rationale_zh: format!(
                            "FDM 内孔挤丝收缩补偿：Ø{:.2} mm 内孔切片前建议预扩 +0.20 mm",
                            cyl.diameter_mm
                        ),
                    });
                }
            } else if cyl.is_internal_bore && cyl.diameter_mm >= 1.8 && cyl.diameter_mm < 7.5 {
                if let Some((insert_spec, pre_bore, thread_call)) =
                    heat_set_insert_for_bore(cyl.diameter_mm)
                {
                    let id = format!("D{:02}", datum_seq);
                    datum_seq += 1;
                    let (fit_cls, hs_spec, pb_d, rat) = if is_plastic_additive {
                        heat_set_insert_count += 1;
                        (
                            format!("Ø{:.2} · 建议 Ø{:.1} 预埋孔",cyl.diameter_mm,pre_bore),
                            Some(insert_spec.to_string()),
                            Some(pre_bore),
                            format!(
                                "{} 塑料件禁止直接攻丝：Ø{:.2} mm 螺孔可选转换为 {} 预埋孔 Ø{:.1} mm",
                                p.assigned_process.display_zh(),
                                cyl.diameter_mm,
                                insert_spec,
                                pre_bore
                            ),
                        )
                    } else {
                        (
                            format!("Ø{:.2} · {} 需确认",cyl.diameter_mm,thread_call),
                            None,
                            None,
                            format!(
                                "金属/注塑紧固螺柱孔 Ø{:.2} mm 是否为螺纹需确认，候选 {} 并锁定同心度",
                                cyl.diameter_mm, thread_call
                            ),
                        )
                    };
                    locked_datums.push(LockedDatumFeature {
                        datum_id: id,
                        part_id: p.part_id.clone(),
                        feature_kind: "fastener_boss_bore".to_string(),
                        axis_dir: cyl.axis_dir,
                        center_mm: cyl.center_mm,
                        nominal_diameter_mm: Some(cyl.diameter_mm),
                        iso_fit_class: fit_cls,
                        upper_tol_mm: 0.05,
                        lower_tol_mm: -0.05,
                        draft_forbidden: true,
                        shell_erosion_forbidden: true,
                        heat_set_insert_spec: hs_spec.clone(),
                        pre_bore_diameter_mm: pb_d,
                        source_detector: "pure_geometry_cylinder_fit".to_string(),
                        rationale_zh: rat,
                    });
                    if let Some(hs) = hs_spec {
                        // A supplier's actual insert dimensions still need confirmation.
                        proposed_corrections.entry(p.part_id.clone()).or_default().push(bore_rule(
                            Kind::Insert,pre_bore,locked_datums.last().unwrap().datum_id.clone()));
                        cross_process_offsets.push(CrossProcessOffsetRule {
                            pair_id: format!("heatset_{}_{}", p.part_id, locked_datums.len()),
                            part_a: p.part_id.clone(),
                            process_a: p.assigned_process,
                            // A pre-bore is a feature of the member. It is
                            // not a second part in the assembly or BOM.
                            part_b: p.part_id.clone(),
                            process_b: p.assigned_process,
                            mating_kind: "threaded_hole_to_heat_set".to_string(),
                            nominal_gap_mm: 0.0,
                            unilateral_offset_mm: round2((pre_bore - cyl.diameter_mm) * 0.5),
                            target_part_to_relieve: p.part_id.clone(),
                            heat_set_conversion: Some(format!("{} -> Ø{:.1} mm", hs, pre_bore)),
                            rationale_zh: format!(
                                "塑料螺纹孔转换热熔铜螺母：{}（预埋孔径 Ø{:.1} mm）",
                                hs, pre_bore
                            ),
                        });
                    }
                }
            } else if !cyl.is_internal_bore && cyl.diameter_mm >= 6.0 {
                let id = format!("D{:02}", datum_seq);
                datum_seq += 1;
                locked_datums.push(LockedDatumFeature {
                    datum_id: id,
                    part_id: p.part_id.clone(),
                    feature_kind: "cylindrical_shaft_or_boss".to_string(),
                    axis_dir: cyl.axis_dir,
                    center_mm: cyl.center_mm,
                    nominal_diameter_mm: Some(cyl.diameter_mm),
                    iso_fit_class: format!("Ø{:.2} g6", cyl.diameter_mm),
                    upper_tol_mm: -0.006,
                    lower_tol_mm: -0.019,
                    draft_forbidden: true,
                    shell_erosion_forbidden: false,
                    heat_set_insert_spec: None,
                    pre_bore_diameter_mm: None,
                    source_detector: "pure_geometry_cylinder_fit".to_string(),
                    rationale_zh: format!(
                        "纯几何识别 Ø{:.2} mm 圆柱定位轴/凸台，建议 g6 配合外径，禁止施加拔模斜度",
                        cyl.diameter_mm
                    ),
                });
            }
        }
        part_cyls.insert(p.part_id.clone(), cyls);
        part_meshes.insert(p.part_id.clone(), mesh);
    }

    // Detect planar mating flanges, spigots, coaxial part-to-part joints & snap-fit ledges (`contact_gap < 1.0 mm`)
    let mut pair_idx = 0usize;
    for i in 0..asm.parts.len() {
        for j in (i + 1)..asm.parts.len() {
            let pa = &asm.parts[i];
            let pb = &asm.parts[j];
            let gap = aabb_gap_mm(
                pa.metrics.bbox_min_mm,
                pa.metrics.bbox_max_mm,
                pb.metrics.bbox_min_mm,
                pb.metrics.bbox_max_mm,
            );
            if gap > 1.0 {
                continue;
            }
            pair_idx += 1;

            let (ma,mb)=(&part_meshes[&pa.part_id],&part_meshes[&pb.part_id]);
            let contact=opposing_planes(ma,mb);
            let coaxial=coaxial_mate(&part_cyls[&pa.part_id],&part_cyls[&pb.part_id]);
            let Some((exact_gap,contact_pt,mating_normal))=coaxial.or(contact) else{continue;};
            let mating_kind=if coaxial.is_some() {"coaxial_bore_shaft_mate"}else{"planar_mating_flange_spigot"};

            let (offset_mm, relieve_b) =
                cross_process_clearance_mm(pa.assigned_process, pb.assigned_process);
            let target_relieve = if relieve_b {
                pb.part_id.clone()
            } else {
                pa.part_id.clone()
            };

            // Keep the measured side fixed. An automatically chosen relief
            // can only move the opposing, lower-precision side.
            let (fixed,fixed_normal)=if relieve_b{(pa,mating_normal)}else{(pb,mating_normal.map(|x|-x))};
            let mut fixed_pt=contact_pt;
            if !relieve_b && coaxial.is_none(){
                for k in 0..3{fixed_pt[k]+=mating_normal[k]*exact_gap;}
            }
            {
                let id = format!("D{:02}", datum_seq);
                datum_seq += 1;
                locked_datums.push(LockedDatumFeature {
                    datum_id: id,
                    part_id: fixed.part_id.clone(),
                    feature_kind: mating_kind.to_string(),
                    axis_dir: fixed_normal,
                    center_mm: fixed_pt,
                    nominal_diameter_mm: None,
                    iso_fit_class: if coaxial.is_some(){"同轴间隙".into()}else{"基准面".into()},
                    upper_tol_mm: 0.05,
                    lower_tol_mm: -0.05,
                    draft_forbidden: true,
                    shell_erosion_forbidden: true,
                    heat_set_insert_spec: None,
                    pre_bore_diameter_mm: None,
                    source_detector: "pure_geometry_contact_pair".to_string(),
                    rationale_zh: format!(
                        "`{}` 与 `{}` 几何贴合面（实测间隙 {:.2} mm，类型 {}）锁定为装配基准面，严禁单侧拔模漂移",
                        pa.part_id, pb.part_id, exact_gap, mating_kind
                    ),
                });
            }

            let delta=offset_mm-exact_gap;
            if delta<0.0005 { continue; }
            let pair_id=format!("pair_{:02}_{}_{}", pair_idx, pa.part_id, pb.part_id);
            if coaxial.is_none() && delta<=1.5 && (if relieve_b {pb}else{pa}).assigned_process!=ProcessKind::StandardHardware {
                let k=mating_normal.iter().position(|x|x.abs()>0.99).ok_or("未识别接触面方向")?;
                let positive=fixed_normal[k]<0.;
                let mut point=fixed_pt;
                point[k]+=fixed_normal[k]*exact_gap;
                let rule=Rule{key:pair_id.clone(),kind:Kind::End{positive},axis:k,
                    center_mm:point.map(|x|x as f32),before_mm:point[k] as f32,
                    after_mm:(point[k]+fixed_normal[k]*delta) as f32};
                let list=proposed_corrections.entry(target_relieve.clone()).or_default();
                if let Some(old)=list.iter_mut().find(|r|r.kind==rule.kind && r.axis==rule.axis) {
                    if (old.before_mm-old.after_mm).abs()<delta as f32 {*old=rule;}
                } else {list.push(rule);}
            }
            cross_process_offsets.push(CrossProcessOffsetRule {
                pair_id,
                part_a: pa.part_id.clone(),
                process_a: pa.assigned_process,
                part_b: pb.part_id.clone(),
                process_b: pb.assigned_process,
                mating_kind: mating_kind.to_string(),
                nominal_gap_mm: round3(exact_gap),
                unilateral_offset_mm: round3(delta),
                target_part_to_relieve: target_relieve.clone(),
                heat_set_conversion: None,
                rationale_zh: format!(
                    "{} ↔ {} 跨工艺公差配对：在非基准侧 `{}` 单边让位 +{:.2} mm，避免装配卡死",
                    pa.assigned_process.display_zh(),
                    pb.assigned_process.display_zh(),
                    target_relieve,
                    delta
                ),
            });
        }
    }

    // Hints can describe a joint but cannot prove a machined datum. Keep them
    // distinct from the measured feature list, including on incomplete links.
    // Apply & persist 3D click-to-comment `spatial_pins` (strictly pruned to live parts: 0 residue!)
    let mut persisted_pins: Vec<SpatialPinRecord> = Vec::new();
    for pin in req.spatial_pins {
        if !live_ids.contains(pin.part_id.as_str()) {
            continue; // Zero deleted-part residue!
        }
        // A comment does not imply a machining operation or an H7 tolerance.
        let applied_id = None;
        persisted_pins.push(SpatialPinRecord {
            pin_id: pin.pin_id.clone(),
            part_id: pin.part_id.clone(),
            xyz: pin.xyz,
            comment: pin.comment.clone(),
            tolerance_override: pin.tolerance_override.clone(),
            applied_datum_id: applied_id,
        });
    }

    // Old engine-only documents have no revision-bound sidecar. On a
    // modern document the checkpoint transaction owns that path.
    let mut feature_history_path=None;
    if let Some(pdir)=req.project_dir{
        let manifest=pdir.join("project.json");
        let legacy=match std::fs::read(&manifest){
            Ok(bytes)=>serde_json::from_slice::<serde_json::Value>(&bytes).map_err(|e|e.to_string())?
                .get("workspace_revision").is_none(),
            Err(e) if e.kind()==std::io::ErrorKind::NotFound=>true,
            Err(e)=>return Err(e.to_string()),
        };
        if legacy && pdir.is_dir(){
            let dir=pdir.join("03_tune");
            std::fs::create_dir_all(&dir).map_err(|e|e.to_string())?;
            if !dir.symlink_metadata().is_ok_and(|m|m.is_dir()){return Err("Invalid history directory".into())}
            let history=dir.join("spatial_pins.json");
            let doc=serde_json::json!({
                "schema_version":"3.0", "assembly_name":asm.assembly_name, "live_part_count":asm.parts.len(),
                "deleted_part_residue_count":0,"locked_datums":locked_datums,"spatial_pins":persisted_pins,
            });
            crate::field_io::atomic_write(&history,&serde_json::to_vec_pretty(&doc).map_err(|e|e.to_string())?)?;
            feature_history_path=Some(history.display().to_string());
        }
    }

    let snap_windows = crate::snap_windows::identify(asm.parts.iter()
        .filter(|p| p.metrics.is_watertight)
        .map(|p| (p.part_id.as_str(), &part_meshes[&p.part_id])));
    let snap_fit_count = snap_windows.len();
    let datum_count = locked_datums.len();
    let offset_rule_count = cross_process_offsets.len();
    let summary_zh = format!(
        "「{}」完成纯几何基准锁与跨工艺偏置分析（URDF 辅助提示={}）：检出 {} 处候选基准（含 {} 处热熔铜螺母预埋建议、{} 处卡扣配合），建议 {} 条单边让位规则，保留 {} 枚有效 3D 空间批注（已删件残留 0）。",
        asm.assembly_name,
        urdf_hints_used,
        datum_count,
        heat_set_insert_count,
        snap_fit_count,
        offset_rule_count,
        persisted_pins.len()
    );

    Ok(DatumLockAndOffsetReport {
        assembly_name: asm.assembly_name.clone(),
        source_path: req.source_path.to_string(),
        urdf_hints_used,
        datum_count,
        offset_rule_count,
        proposed_corrections,
        heat_set_insert_count,
        snap_fit_count,
        snap_windows,
        locked_datums,
        cross_process_offsets,
        spatial_pins: persisted_pins,
        feature_history_path,
        deleted_part_residue_count: 0,
        summary_zh,
        solve_time_ms: t0.elapsed().as_millis() as u64,
    })
}

#[path="mating.rs"]
mod mating;
pub use mating::{interface_faces,InterfaceHit};
use mating::{coaxial_mate,opposing_planes};

#[cfg(test)]
mod tests {
    use super::*;

    /// Build a hollow cylindrical ring mesh (`outer_r`, `inner_r`, `height`, `segments`) around Z.
    fn make_bore_block_mesh(outer_r: f64, inner_r: f64, height: f64, segs: usize) -> TriMeshMm {
        let mut tris = Vec::new();
        for i in 0..segs {
            let a0 = (i as f64) * 2.0 * std::f64::consts::PI / (segs as f64);
            let a1 = ((i + 1) as f64) * 2.0 * std::f64::consts::PI / (segs as f64);
            let (s0, c0) = a0.sin_cos();
            let (s1, c1) = a1.sin_cos();

            // Inner bore wall (inward-pointing normals!)
            let i00 = [inner_r * c0, inner_r * s0, 0.0];
            let i10 = [inner_r * c1, inner_r * s1, 0.0];
            let i01 = [inner_r * c0, inner_r * s0, height];
            let i11 = [inner_r * c1, inner_r * s1, height];
            tris.push([i00, i11, i10]);
            tris.push([i00, i01, i11]);

            // Outer wall (outward-pointing normals)
            let o00 = [outer_r * c0, outer_r * s0, 0.0];
            let o10 = [outer_r * c1, outer_r * s1, 0.0];
            let o01 = [outer_r * c0, outer_r * s0, height];
            let o11 = [outer_r * c1, outer_r * s1, height];
            tris.push([o00, o10, o11]);
            tris.push([o00, o11, o01]);
        }
        TriMeshMm::from_tris(tris).unwrap()
    }

    #[test]
    fn datum_requires_the_bound_part_even_if_the_original_source_is_readable() {
        use std::fs;
        let dir=std::env::temp_dir().join(format!("bound-part-{}",std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        let path=dir.join("part.stl");
        let vertices = [[0f32,0.,0.], [50.,0.,0.], [0.,40.,0.], [0.,0.,30.]];
        let mut bytes = vec![0; 80];
        bytes.extend(4u32.to_le_bytes());
        for tri in [[0,2,1],[0,1,3],[0,3,2],[1,2,3]] {
            bytes.extend([0;12]);
            for i in tri {
                for x in vertices[i] { bytes.extend(x.to_le_bytes()); }
            }
            bytes.extend([0;2]);
        }
        fs::write(&path, bytes).unwrap();
        let asm = solid_ingest::assembly::load_universal_assembly(&path,200,&dir,None).unwrap().assembly;
        let request = DatumLockRequest { assembly:&asm,source_path:path.to_str().unwrap(),
            project_dir:None,spatial_pins:&[] };
        let part = &asm.parts[0];
        let bound=Path::new(&part.meshbin_path);
        assert!(datum_lock_and_offset(&request).is_ok());
        let mut data=fs::read(bound).unwrap();
        let (a,b)=data[12..].split_at_mut(72);
        a.swap_with_slice(&mut b[..72]);
        fs::write(bound,data).unwrap();
        assert!(datum_lock_and_offset(&request).unwrap_err().contains("mesh changed"));
        fs::remove_file(bound).unwrap();
        assert!(path.is_file());
        assert!(datum_lock_and_offset(&request).is_err());
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn pure_geometry_cylinder_detector_extracts_exact_22mm_h7_bore_and_m3_heat_set() {
        let bore_22 = make_bore_block_mesh(20.0, 11.0, 18.0, 32);
        let cyls = detect_cylinders_from_mesh(&bore_22);
        let inner = cyls.iter().find(|c| c.is_internal_bore).expect("detect inner bore");
        assert!(
            (inner.diameter_mm - 22.0).abs() < 0.25,
            "expected Ø22 mm bore, got {}",
            inner.diameter_mm
        );
        assert!((iso_h7_upper_tol_mm(inner.diameter_mm) - 0.021).abs() < 1e-6);

        let m3_boss = make_bore_block_mesh(5.0, 1.5, 10.0, 24);
        let cyls_m3 = detect_cylinders_from_mesh(&m3_boss);
        let hole = cyls_m3.iter().find(|c| c.is_internal_bore).expect("detect M3 hole");
        assert!((hole.diameter_mm - 3.0).abs() < 0.2);
        let (_, pre_bore, _) = heat_set_insert_for_bore(hole.diameter_mm).unwrap();
        assert!((pre_bore - 4.6).abs() < 1e-6);
    }
}
