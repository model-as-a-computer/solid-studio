use super::*;
use crate::bvh_undercut::append_box_tris;

fn make_box_mesh(lo: [f64; 3], hi: [f64; 3]) -> TriMeshMm {
    let mut tris = Vec::new();
    append_box_tris(&mut tris, lo, hi);
    TriMeshMm::from_tris(tris).unwrap()
}

#[test]
fn sld1_binary_roundtrip_header_and_layer_integrity() {
    let tmp = std::env::temp_dir().join(format!("solid_v26_sld1_rt_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&tmp);
    std::fs::create_dir_all(&tmp).unwrap();
    let sld_path = tmp.join("box_tilted.sld");

    let mesh = make_box_mesh([0.0, 0.0, 0.0], [30.0, 24.0, 20.0]);
    let req = SlaSliceTilesRequest {
        tilt_deg: 35.0,
        layer_height_mm: 0.05,
        hollow_enabled: true,
        wall_thickness_mm: 2.0,
        lattice_infill: true,
        drain_holes_enabled: true,
        printer_arch: "bottom_up_msla".to_string(),
        out_sld_path: Some(sld_path.clone()),
        ..Default::default()
    };

    let rep = slice_sla_tiles_mesh(&mesh, "test_box", &req).expect("slice must succeed");
    assert!(sld_path.is_file());
    assert_eq!(rep.printer_arch, "bottom_up_msla");
    assert!(rep.sliced_layer_count >= 16);
    assert!(rep.physical_layer_count >= rep.sliced_layer_count);
    assert!(rep.total_rle_rects > 0);
    assert!(rep.total_hatch_vectors > 0);
    assert_eq!(rep.sld_sha256.as_ref().map(|s| s.len()), Some(64));

    let parsed = read_sld1(&sld_path).expect("read_sld1 must succeed");
    assert_eq!(parsed.header.magic, *b"SLD1");
    assert_eq!(parsed.header.version, 1);
    assert_eq!(parsed.header.layer_count, rep.sliced_layer_count);
    assert_eq!(parsed.header.physical_layer_count, rep.physical_layer_count);
    assert_eq!(parsed.header.grid_nx, rep.grid_nx);
    assert_eq!(parsed.header.grid_ny, rep.grid_ny);
    assert_eq!(parsed.header.total_rects as usize, rep.total_rle_rects);
    assert_eq!(
        parsed.header.total_hatch_segs as usize,
        rep.total_hatch_vectors
    );
    assert_eq!(parsed.header.size_bytes, rep.sld_size_bytes);
    assert_eq!(parsed.layers.len(), rep.sliced_layer_count as usize);
    assert!(parsed.header.flags & SLD1_FLAG_HOLLOW != 0);
    assert!(parsed.header.flags & SLD1_FLAG_LATTICE != 0);
    assert!(parsed.header.flags & SLD1_FLAG_DRAIN_HOLES != 0);
    assert!(parsed.header.flags & SLD1_FLAG_TOP_DOWN_LASER == 0);

    let _ = std::fs::remove_dir_all(&tmp);
}

#[test]
fn hollow_and_honeycomb_produces_wall_and_lattice_tiles_with_25pct_resin_savings() {
    let tmp = std::env::temp_dir().join(format!("solid_v26_hollow_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&tmp);
    std::fs::create_dir_all(&tmp).unwrap();
    let sld_path = tmp.join("hollow_block.sld");

    let mesh = make_box_mesh([0.0, 0.0, 0.0], [40.0, 40.0, 40.0]);
    let req = SlaSliceTilesRequest {
        tilt_deg: 0.0,
        layer_height_mm: 0.10,
        hollow_enabled: true,
        wall_thickness_mm: 2.0,
        lattice_infill: true,
        drain_holes_enabled: true,
        printer_arch: "bottom_up_msla".to_string(),
        out_sld_path: Some(sld_path.clone()),
        ..Default::default()
    };

    let rep = slice_sla_tiles_mesh(&mesh, "hollow_block", &req).expect("slice must succeed");
    assert!(rep.wall_tile_count > 0, "wall_tile_count must be > 0");
    assert!(rep.lattice_tile_count > 0, "lattice_tile_count must be > 0");
    assert!(
        rep.hollow_volume_cm3 < rep.solid_volume_cm3,
        "hollow ({}) must be < solid ({})",
        rep.hollow_volume_cm3,
        rep.solid_volume_cm3
    );
    assert!(
        rep.resin_savings_pct >= 25.0,
        "expected >= 25% resin savings, got {}%",
        rep.resin_savings_pct
    );

    let parsed = read_sld1(&sld_path).expect("read_sld1 must succeed");
    assert!(parsed.rects.iter().any(|r| r.role == RECT_ROLE_WALL));
    assert!(parsed.rects.iter().any(|r| r.role == RECT_ROLE_LATTICE));
    // Hollow cavity should also trigger suction cup before drain and clear after drain!
    assert!(rep.suction_cups_before_drain > 0);
    assert_eq!(rep.suction_cups_after_drain, 0);

    let _ = std::fs::remove_dir_all(&tmp);
}

#[test]
fn island_detector_catches_floating_overhanging_ledge() {
    // Main vertical post seated at z=0..24 + disconnected floating ledge at z=12..16.
    let mut tris = Vec::new();
    append_box_tris(&mut tris, [0.0, 0.0, 0.0], [10.0, 10.0, 24.0]);
    append_box_tris(&mut tris, [18.0, 0.0, 12.0], [30.0, 10.0, 16.0]);
    let mesh = TriMeshMm::from_tris(tris).unwrap();

    let req = SlaSliceTilesRequest {
        tilt_deg: 0.0,
        layer_height_mm: 0.25,
        hollow_enabled: false,
        lattice_infill: false,
        drain_holes_enabled: false,
        printer_arch: "bottom_up_msla".to_string(),
        ..Default::default()
    };
    let rep = slice_sla_tiles_mesh(&mesh, "floating_ledge", &req).expect("slice must succeed");
    assert!(
        rep.island_count >= 1,
        "expected >= 1 unsupported floating island, got 0"
    );
    let ledge_island = rep
        .islands
        .iter()
        .find(|i| (11.0..=13.5).contains(&i.z_mm) && i.area_mm2 > 20.0);
    assert!(
        ledge_island.is_some(),
        "expected island near z=12mm, got {:?}",
        rep.islands
    );
}

#[test]
fn suction_cup_detector_flags_enclosed_cup_and_clears_with_drain_holes() {
    // Open-bottom inverted cup resting on z=0: 4 solid walls (3 mm thick) + closed top dome (z=21..24).
    let mut tris = Vec::new();
    append_box_tris(&mut tris, [0.0, 0.0, 0.0], [32.0, 3.0, 21.0]); // front wall
    append_box_tris(&mut tris, [0.0, 29.0, 0.0], [32.0, 32.0, 21.0]); // back wall
    append_box_tris(&mut tris, [0.0, 3.0, 0.0], [3.0, 29.0, 21.0]); // left wall
    append_box_tris(&mut tris, [29.0, 3.0, 0.0], [32.0, 29.0, 21.0]); // right wall
    append_box_tris(&mut tris, [0.0, 0.0, 21.0], [32.0, 32.0, 24.0]); // closed top dome
    let mesh = TriMeshMm::from_tris(tris).unwrap();

    let no_drain = slice_sla_tiles_mesh(
        &mesh,
        "inverted_cup_sealed",
        &SlaSliceTilesRequest {
            tilt_deg: 0.0,
            layer_height_mm: 0.25,
            hollow_enabled: false,
            lattice_infill: false,
            drain_holes_enabled: false,
            printer_arch: "bottom_up_msla".to_string(),
            ..Default::default()
        },
    )
    .expect("slice without drain must succeed");
    assert!(
        no_drain.suction_cups_before_drain >= 10,
        "expected strong suction cup on inverted cup, got {}",
        no_drain.suction_cups_before_drain
    );
    assert_eq!(
        no_drain.suction_cups_after_drain,
        no_drain.suction_cups_before_drain
    );

    let with_drain = slice_sla_tiles_mesh(
        &mesh,
        "inverted_cup_vented",
        &SlaSliceTilesRequest {
            tilt_deg: 0.0,
            layer_height_mm: 0.25,
            hollow_enabled: false,
            lattice_infill: false,
            drain_holes_enabled: true,
            printer_arch: "bottom_up_msla".to_string(),
            ..Default::default()
        },
    )
    .expect("slice with drain must succeed");
    assert_eq!(
        with_drain.suction_cups_before_drain,
        no_drain.suction_cups_before_drain
    );
    assert!(
        !with_drain.drain_holes_mm.is_empty(),
        "expected punched drain holes"
    );
    assert_eq!(
        with_drain.suction_cups_after_drain, 0,
        "drain holes must eliminate all vacuum traps, remaining={}",
        with_drain.suction_cups_after_drain
    );
    assert!(
        with_drain.peak_peel_force_n < no_drain.peak_peel_force_n,
        "vented peak peel ({}) should be lower than sealed ({})",
        with_drain.peak_peel_force_n,
        no_drain.peak_peel_force_n
    );
}

#[test]
fn laser_hatch_generator_produces_alternating_45_and_135_scan_vectors() {
    let tmp = std::env::temp_dir().join(format!("solid_v26_laser_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&tmp);
    std::fs::create_dir_all(&tmp).unwrap();
    let sld_path = tmp.join("laser_scan.sld");

    let mesh = make_box_mesh([0.0, 0.0, 0.0], [32.0, 26.0, 18.0]);
    let req = SlaSliceTilesRequest {
        tilt_deg: 20.0,
        layer_height_mm: 0.10,
        hollow_enabled: true,
        wall_thickness_mm: 2.0,
        lattice_infill: true,
        drain_holes_enabled: true,
        printer_arch: "top_down_laser".to_string(),
        out_sld_path: Some(sld_path.clone()),
        ..Default::default()
    };

    let rep = slice_sla_tiles_mesh(&mesh, "laser_box", &req).expect("laser slice must succeed");
    assert_eq!(rep.printer_arch, "top_down_laser");
    assert!(rep.total_hatch_vectors > 0);

    let parsed = read_sld1(&sld_path).expect("read_sld1 must succeed");
    assert!(parsed.header.flags & SLD1_FLAG_TOP_DOWN_LASER != 0);

    let mut count_border = 0usize;
    let mut count_45 = 0usize;
    let mut count_135 = 0usize;
    let mut count_lattice = 0usize;

    for (l_idx, l_desc) in parsed.layers.iter().enumerate() {
        let start = l_desc.hatch_offset as usize;
        let end = start + (l_desc.hatch_count as usize);
        for h in &parsed.hatches[start..end] {
            let dx = h.x1 - h.x0;
            let dy = h.y1 - h.y0;
            match h.role {
                HATCH_ROLE_OUTER_BORDER | HATCH_ROLE_INNER_BORDER => count_border += 1,
                HATCH_ROLE_45 => {
                    assert_eq!(l_idx % 2, 0, "Hatch45 must appear on even layers");
                    assert!(
                        dx > 0.0 && (dx - dy).abs() < 1e-2,
                        "expected +45° slope, dx={} dy={}",
                        dx,
                        dy
                    );
                    count_45 += 1;
                }
                HATCH_ROLE_135 => {
                    assert_eq!(l_idx % 2, 1, "Hatch135 must appear on odd layers");
                    assert!(
                        dx > 0.0 && (dx + dy).abs() < 1e-2,
                        "expected 135° slope, dx={} dy={}",
                        dx,
                        dy
                    );
                    count_135 += 1;
                }
                HATCH_ROLE_LATTICE => count_lattice += 1,
                other => panic!("unexpected hatch role {}", other),
            }
        }
    }

    assert!(count_border > 0, "must emit outer/inner border polylines");
    assert!(
        count_45 > 0,
        "must emit 45° laser hatch vectors on even layers"
    );
    assert!(
        count_135 > 0,
        "must emit 135° laser hatch vectors on odd layers"
    );
    assert!(count_lattice > 0, "must emit internal lattice scan vectors");

    let _ = std::fs::remove_dir_all(&tmp);
}
