use super::*;

#[test]
fn screen_ray_roundtrip_matches_project_to_screen_and_hits_triangle() {
    let cam = OrbitCam {
        yaw: -0.58,
        pitch: 0.38,
        distance: 6.35,
        pan_x: 0.12,
        pan_y: 0.08,
    };
    let rect = Rect {
        pos: dvec2(308.0, 40.0),
        size: dvec2(800.0, 790.0),
    };
    let aspect = (rect.size.x / rect.size.y) as f32;
    let view = cam.view();
    let proj = cam.projection(aspect);

    // Test off-center 3D triangles at several world offsets
    for center in [
        [0.0f32, 0.0, 0.0],
        [0.45, 0.35, -0.25],
        [-0.60, -0.22, 0.40],
    ] {
        let v0 = [center[0] - 0.18, center[1] - 0.12, center[2]];
        let v1 = [center[0] + 0.18, center[1] - 0.12, center[2]];
        let v2 = [center[0], center[1] + 0.24, center[2]];

        let (sx, sy, _z) = project_to_screen(center, &view, &proj, rect)
            .expect("center point must project inside viewport");
        let (orig, dir) = screen_ray(dvec2(sx as f64, sy as f64), rect, &view, &proj)
            .expect("screen_ray must succeed at projected pixel");
        let t = ray_triangle(orig, dir, v0, v1, v2)
            .expect("unprojected screen_ray must hit triangle at projected pixel");
        let hit = [
            orig[0] + dir[0] * t,
            orig[1] + dir[1] * t,
            orig[2] + dir[2] * t,
        ];
        let err = vec3_len([
            hit[0] - center[0],
            hit[1] - center[1],
            hit[2] - center[2],
        ]);
        assert!(
            err < 1e-3,
            "round-trip screen_ray hit error too large: {err} (hit={hit:?}, center={center:?})"
        );
    }
}

#[test]
fn sla_slice_plane_produces_real_segments_and_area() {
    // 1.0 x 0.6 x 1.0 world box (with mm_per_unit = 50 -> 50mm x 30mm x 50mm -> XZ slice area = 25 cm²)
    let (v, idx) = build_box_mesh([-0.5, 0.0, -0.5], [0.5, 0.6, 0.5], 0.0);
    let mut tris = Vec::new();
    for chunk in idx.as_chunks::<3>().0 {
        let p = |i: u32| {
            let o = i as usize * 8;
            [v[o], v[o + 1], v[o + 2]]
        };
        tris.push([p(chunk[0]), p(chunk[1]), p(chunk[2])]);
    }
    let (segs, area_cm2) = slice_mesh_plane_segments(&tris, &Mat4f::identity(), 0.30, 50.0);
    assert!(segs.len() >= 4, "must intersect all 4 side faces (got {})", segs.len());
    assert!(
        (area_cm2 - 25.0).abs() < 1.5,
        "expected ~25.0 cm² slice area on 50x50mm box, got {area_cm2:.2}"
    );
}

#[test]
fn sla_mesh_supports_hit_real_surface_and_avoid_hollow_center() {
    // Hollow square frame ring: outer [-0.8..0.8] x [-0.8..0.8], empty center hole [-0.45..0.45] x [-0.45..0.45]
    let mut v = Vec::new();
    let mut idx = Vec::new();
    push_box_tagged(&mut v, &mut idx, [-0.80, -0.60, -0.80], [0.80, -0.35, -0.45], 0.0);
    push_box_tagged(&mut v, &mut idx, [-0.80, -0.60, 0.45], [0.80, -0.35, 0.80], 0.0);
    push_box_tagged(&mut v, &mut idx, [-0.80, -0.60, -0.45], [-0.45, -0.35, 0.45], 0.0);
    push_box_tagged(&mut v, &mut idx, [0.45, -0.60, -0.45], [0.80, -0.35, 0.45], 0.0);
    let mut tris = Vec::new();
    for chunk in idx.as_chunks::<3>().0 {
        let p = |i: u32| {
            let o = i as usize * 8;
            [v[o], v[o + 1], v[o + 2]]
        };
        tris.push([p(chunk[0]), p(chunk[1]), p(chunk[2])]);
    }
    let (sv, si, tips) = build_mesh_anchored_sla_supports(&tris, &Mat4f::identity(), true, 16);
    assert!(!sv.is_empty() && !si.is_empty());
    assert!(tips.len() >= 4, "must place real supports on the hollow ring (got {})", tips.len());
    for tip in &tips {
        let in_center_hole = tip[0].abs() < 0.44 && tip[2].abs() < 0.44;
        assert!(
            !in_center_hole,
            "support contact tip landed inside hollow center hole! tip={tip:?}"
        );
        assert!(
            tip[0].abs() <= 0.81 && tip[2].abs() <= 0.81,
            "support contact tip landed outside ring bounds! tip={tip:?}"
        );
    }
}

#[test]
fn sla_exact_vector_slice_follows_smooth_curve_without_gaps() {
    // Build a smooth 72-sided circular cylinder (`r = 0.65`, `y ∈ [0.0..1.0]`)
    let mut v = Vec::new();
    let mut idx = Vec::new();
    push_cylinder_y(&mut v, &mut idx, 0.0, 0.0, 0.0, 1.0, 0.65, 0.65, 72, 0.0);
    let mut tris = Vec::new();
    for chunk in idx.as_chunks::<3>().0 {
        let p = |k: u32| {
            let o = k as usize * 8;
            [v[o], v[o + 1], v[o + 2]]
        };
        tris.push([p(chunk[0]), p(chunk[1]), p(chunk[2])]);
    }
    let (segs, area_cm2) = slice_mesh_plane_segments(&tris, &Mat4f::identity(), 0.50, 50.0);
    assert!(segs.len() >= 64, "must slice all 72 curved facets cleanly, got {}", segs.len());
    let expected_cm2 = std::f32::consts::PI * (0.65 * 5.0_f32).powi(2);
    assert!(
        (area_cm2 - expected_cm2).abs() < 1.2,
        "smooth circle slice area mismatch: expected ~{expected_cm2:.1} cm², got {area_cm2:.1}"
    );
    // Verify exact continuous 160-scanline intervals follow the exact circle chord `2*sqrt(r^2 - z^2)`!
    let segs_2d: Vec<([f32; 2], [f32; 2])> = segs.iter().map(|&(a, b)| ([a[0], a[2]], [b[0], b[2]])).collect();
    let (_, rows) = slice_exact_2d_intervals(&segs_2d, 160);
    assert!(rows.len() >= 150, "must have continuous fine scanlines with zero gaps, got {}", rows.len());
    for (zk, spans) in &rows {
        assert_eq!(spans.len(), 1, "circle must have 1 continuous span per scanline at z={zk:.3}");
        let (x0, x1) = spans[0];
        let expected_half = (0.65_f32 * 0.65 - zk * zk).max(0.0).sqrt();
        assert!(
            (x1 - expected_half).abs() < 0.015 && (x0 + expected_half).abs() < 0.015,
            "scanline endpoint drifted from exact circle curve: z={zk:.3}, [{x0:.3}, {x1:.3}] vs ±{expected_half:.3}"
        );
    }
    // Verify continuous laser hatch generator produces perimeter + 45°/135° vectors!
    let moves = build_exact_laser_hatch_moves(&segs, 0, true, true, false, 50.0);
    assert!(moves.len() >= 60, "expected continuous perimeter + hatch moves, got {}", moves.len());
}

#[test]
fn sla_supports_have_zero_mesh_penetrations_on_hollow_two_deck_chassis() {
    // Complex hollow two-deck box chassis hanging below MSLA build platform (`y = 0`):
    // Upper deck at y ∈ [-0.40..-0.28], Lower deck at y ∈ [-1.10..-0.96], plus 4 side walls!
    // Any support starting on the LOWER deck trying to go straight to `y = 0` would pierce the UPPER deck!
    // Our 5-ray BVH clearance check MUST reject every occluded lower-deck candidate -> 0 penetrations!
    let mut v = Vec::new();
    let mut idx = Vec::new();
    push_box_tagged(&mut v, &mut idx, [-0.80, -0.40, -0.60], [0.80, -0.28, 0.60], 0.0); // upper deck
    push_box_tagged(&mut v, &mut idx, [-0.95, -1.10, -0.75], [0.95, -0.96, 0.75], 0.0); // wider lower deck (outer lip clear, center occluded!)
    push_box_tagged(&mut v, &mut idx, [-0.80, -0.96, -0.60], [-0.68, -0.40, 0.60], 0.0); // left wall
    push_box_tagged(&mut v, &mut idx, [0.68, -0.96, -0.60], [0.80, -0.40, 0.60], 0.0); // right wall
    let mut tris = Vec::new();
    for chunk in idx.as_chunks::<3>().0 {
        let p = |k: u32| {
            let o = k as usize * 8;
            [v[o], v[o + 1], v[o + 2]]
        };
        tris.push([p(chunk[0]), p(chunk[1]), p(chunk[2])]);
    }

    let (sv, si, tips, segs) =
        build_mesh_anchored_sla_supports_checked(&tris, &Mat4f::identity(), true, 24);
    assert!(!sv.is_empty() && !si.is_empty() && tips.len() >= 6);
    let penetrations = count_support_mesh_penetrations(&segs, &tris);
    assert_eq!(
        penetrations, 0,
        "BVH 5-ray clearance supports MUST have ZERO mesh penetrations on hollow two-deck chassis (got {penetrations} hits across {} segments)",
        segs.len()
    );
}

#[test]
fn pin_visuals_follow_the_physical_contacts_and_stresses(){
    use solid_moldflow::bvh_undercut::{TriMeshMm,append_box_tris,analyze_undercut_and_ejector_mesh};
    let mut raw=Vec::new();
    append_box_tris(&mut raw,[1.,2.,3.],[121.,92.,7.]);
    let mesh=TriMeshMm::from_tris(raw).unwrap();
    for diameter in [4.,8.]{
        let v=analyze_undercut_and_ejector_mesh(&mesh,"plate","test","z",Some("pom_500p"),Some(diameter),0).unwrap();
        assert!(v.complete() && !v.ejector_pins.is_empty());
        let evidence=serde_json::json!(v);
        let none=serde_json::Value::Null;
        let r=crate::state::CoolingReport{packing:&none,cycle:&none,pins:&evidence,warp:&none};
        let pins=solved_ejectors(&r,[1.,2.,3.],50.);
        assert_eq!(pins.len(),v.ejector_pins.len());
        for (a,b) in pins.iter().zip(&v.ejector_pins){
            assert_eq!(a.pos_world,[(b.x-1.)/50.,(b.z-3.)/50.,(2.-b.y)/50.]);
            assert!((a.stress_mpa-b.stress_mpa as f32).abs()<1e-5);
            assert_eq!(a.whitening_risk,b.whitening_risk||b.punching_risk);
        }
    }
}

#[test]
fn draft_facets_keep_their_own_surface_normals() {
    let mesh = [
        [[0.,0.,0.], [0.,1.,0.], [0.,0.,1.]],
        [[0.,0.,0.], [0.,0.,1.], [1.,0.,0.]],
        [[0.,0.,0.], [1.,0.,0.], [0.,0.,1.]],
    ];
    let (data,indices) = faceted_mesh(mesh.into_iter(),0.);
    assert_eq!(indices.len(),9);
    for (face,expected) in data.chunks_exact(24).zip([[1.,0.,0.], [0.,1.,0.], [0.,-1.,0.]]) {
        for point in face.chunks_exact(8) { assert_eq!(&point[4..7], &expected); }
    }
}
