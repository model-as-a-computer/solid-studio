//! Verify an additive reconstruction in its local STL frame and again
//! after placement at URDF zero. Never substitute a donor for the patch.
use super::*;
use solid_geometry::measure::SurfaceIndex;

pub(in crate::assembly::urdf::recovery) fn check(mesh: &[Triangle]) -> Result<f64, String> {
    let d = repair::diagnose_mesh(mesh);
    if d.shell_count != 1 || SurfaceIndex::new(mesh)?.non_incident_contact().is_some() {
        return Err("复读时非邻面接触或多壳".into());
    }
    checked_volume(mesh, &d).ok_or_else(|| "复读未通过实体检查".into())
}

pub(in crate::assembly::urdf::recovery) fn recheck_axes(
    target: &str,
    range: std::ops::Range<usize>,
    world: &[Triangle],
    pairs: &[AxialPair],
) -> Result<Vec<String>, String> {
    let mut peers = Vec::new();
    let mut measured = None;
    for p in pairs {
        let (original, peer, id) = if p.bore == target {
            (&p.bore_wall, &p.shaft_wall, &p.shaft)
        } else if p.shaft == target {
            (&p.shaft_wall, &p.bore_wall, &p.bore)
        } else {
            continue;
        };
        if !range.contains(&original.first_face) {
            continue;
        }
        let walls = measured.get_or_insert_with(|| interfaces::measure_walls(world, true));
        if !walls.iter().any(|w| {
            w.bore == original.bore
                && (w.diameter_mm - original.diameter_mm).abs() <= 0.05
                && if w.bore {
                    interfaces::axial_fit(peer, w)
                } else {
                    interfaces::axial_fit(w, peer)
                }
                .is_some_and(|f| f.overlap_mm + 0.05 >= p.alignment.overlap_mm)
        }) {
            return Err(format!("未保留与 {id} 的原轴孔配合线索"));
        }
        peers.push(id.clone());
    }
    Ok(peers)
}

// Check only the newly inferred triangles against known solids. Pre-existing
// overlaps stay in the original diagnosis. A contact needs manual review.
pub(in crate::assembly::urdf::recovery) fn contacts(
    caps: &[Triangle],
    solids: &[Solid],
    target: &str,
) -> Result<Vec<String>, String> {
    let (lo, hi) = solid_geometry::bounds(caps)?;
    let mut hits = Vec::new();
    let surface = SurfaceIndex::new(caps)?;
    for (name, _, (a, b), mesh) in solids {
        if name == target {
            continue;
        }
        if (0..3).any(|k| a[k] > hi[k] + 0.0001 || b[k] < lo[k] - 0.0001) {
            continue;
        }
        let tree = Closest::new(mesh)?;
        let touch = surface.contact(mesh).is_some();
        for t in caps {
            let mid = |i: usize, j: usize| std::array::from_fn(|k| (t[i][k] + t[j][k]) * 0.5);
            for q in [
                centroid(t),
                t[0],
                t[1],
                t[2],
                mid(0, 1),
                mid(1, 2),
                mid(2, 0),
            ] {
                if (0..3).any(|k| q[k] < a[k] || q[k] > b[k]) {
                    continue;
                }
                let depth = tree.interior_depth(q)?;
                if depth > 0.05 {
                    return Err(format!("新增面采样点深入 {name} 约 {depth:.4} mm"));
                }
            }
        }
        if touch {
            hits.push(name.clone());
        }
    }
    Ok(hits)
}

pub(super) fn sufficient(p95: f64, worst: f64, area_ratio: f64, supported: f64) -> bool {
    worst <= 0.005 || (p95 <= 0.12 && worst <= WINDOW && area_ratio >= 0.90 && supported >= 0.95)
}

pub(super) fn reconstruct(
    t: &Transfer,
    patch: &[Triangle],
    frame: Mat4,
    reference: &[Triangle],
    solids: &[Solid],
    pairs: &[AxialPair],
) -> Result<(Reconstruction, Vec<u8>), String> {
    if !sufficient(
        t.p95_mm,
        t.worst_mm,
        t.observed_area_mm2 / t.donor_area_mm2,
        t.supported_fraction,
    ) {
        return Err("原面与参照件的距离或面积支持不足".into());
    }
    let mut placed: Faces = reference
        .iter()
        .map(|t| t.map(|p| p.map(f64::from)))
        .collect();
    urdf_package::to_local(frame, &mut placed);
    let guide = as_mesh(&placed);
    let result = repair::infer_caps(patch, &guide, WINDOW)?;
    review(
        t,
        patch,
        frame,
        reference,
        solids,
        pairs,
        &result,
        Mode::Cap,
    )
}

pub(super) enum Mode {
    Cap,
    Seam,
    // Additional evidence from a real opposed face. The independent
    // original-only comparison must still be reported when it fails.
    SupportedInterface,
}

pub(super) fn review(
    t: &Transfer,
    patch: &[Triangle],
    frame: Mat4,
    reference: &[Triangle],
    solids: &[Solid],
    pairs: &[AxialPair],
    result: &[Triangle],
    mode: Mode,
) -> Result<(Reconstruction, Vec<u8>), String> {
    let seam = !matches!(mode, Mode::Cap);
    let bytes = interop::export_stl_binary(&result, "Studio | hypothesis only | local mm", 1.)?;
    let stored = as_mesh(&crate::assembly::parse_stl_triangles(&bytes).map_err(err)?);
    if stored != result || (!seam && (!stored.starts_with(patch) || stored.len() <= patch.len())) {
        return Err("复读时原面发生变化".into());
    }
    let volume_mm3 = check(&stored)?;
    let world: Vec<Triangle> = stored
        .iter()
        .map(|t| {
            t.map(|p| {
                frame
                    .transform_point(p.map(|x| x as f64 * 0.001))
                    .map(|x| (x * 1000.) as f32)
            })
        })
        .collect();
    check(&world)?;
    let axial_peers = recheck_axes(
        &t.target,
        t.first_face_zero_based..t.first_face_zero_based + t.input_faces,
        &world,
        pairs,
    )?;
    let changed = if seam {
        let key = |t: &Triangle| t.map(|v| v.map(f32::to_bits));
        let old: std::collections::HashSet<_> = patch.iter().map(key).collect();
        stored
            .iter()
            .zip(&world)
            .filter_map(|(t, q)| (!old.contains(&key(t))).then_some(*q))
            .collect()
    } else {
        world[patch.len()..].to_vec()
    };
    if changed.is_empty() {
        return Err("没有可复核的变化面".into());
    }
    let touching = contacts(&changed, solids, &t.target)?;
    let reference_delta = repair::verify_surface_deviation(&world, reference, WINDOW)
        .map_err(|e| format!("参照件复核失败 · {e}"))?;
    let (original_delta, original_failure) =
        match repair::verify_surface_deviation(patch, &stored, repair::DEFAULT_PRECISION_MM) {
            Ok(d) => (Some(d), None),
            Err(e) if matches!(mode, Mode::Seam) => return Err(e),
            Err(e) => (None, Some(e)),
        };
    Ok((
        Reconstruction {
            file: String::new(),
            sha256: String::new(),
            replaced_faces: patch.len() - (stored.len() - changed.len()),
            added_faces: changed.len(),
            preview_world_mm: if changed.len() <= 256 {
                changed
            } else {
                Vec::new()
            },
            volume_mm3,
            reference_delta,
            original_delta,
            original_failure,
            axial_peers,
            touching,
        },
        bytes,
    ))
}
