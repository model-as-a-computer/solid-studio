use super::*;

#[test]
fn a_failed_corner_edit_cannot_change_a_locked_unit_or_the_quote() {
    let src = fixture("cnc-group", [58., 32., 12.], Some(80.));
    let mut s = StudioState::new();
    s.load_cad_path(&src).unwrap();
    wait_for(&mut s, |s| s.engine_ready());
    let g = s.graph.as_mut().unwrap();
    let ids: Vec<_> = g.parts.iter().map(|p| p.part_id.clone()).collect();
    g.units.truncate(1);
    g.units[0].part_ids = ids.clone();
    g.units[0].locked_indivisible = true;
    for p in &mut g.parts {
        p.unit_id = g.units[0].unit_id.clone();
    }
    s.enter_adapt_process(AdaptProcess::Cnc, Some(&ids[0]));
    s.select_cnc_method(CncVariant::ThreeAxisRelaxR3);
    let before = s.engineering_fingerprint();
    let price = s.tco_cache.active_unit_tco_cny;
    s.commit_active_node();
    wait_for(&mut s, |s| !s.adapting());
    assert!(s.status_toast.contains("未应用"), "{}", s.status_toast);
    assert_eq!(s.engineering_fingerprint(), before);
    assert_eq!(price, s.tco_cache.active_unit_tco_cny);
    assert!(s.last_dfm_export_path.is_none());
    s.select_cnc_method(CncVariant::ThreeAxisSharp);
    s.commit_active_node();
    wait_for(&mut s, |s| !s.adapting());
    assert_eq!(s.engineering.plans.len(), 2, "{}", s.status_toast);
    for id in ids {
        let a = s.engineering.plans[&id].applied.as_ref().unwrap();
        assert_eq!(a.setups, 2);
        assert_eq!(a.original_sha256, a.finished_sha256);
    }
    assert!(s.undo_engineering_change());
    assert!(s.engineering.plans.values().all(|p| p.applied.is_none()));
}

fn cnc_angle() -> PathBuf {
    let path = std::env::temp_dir()
        .join(format!("studio-angle-{}", std::process::id()))
        .join("angle.stl");
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    let xy = [[0., 0.], [50., 0.], [50., 15.], [20., 15.], [20., 40.], [0., 40.]];
    let point = |i: usize, z: f32| [xy[i][0], xy[i][1], z];
    let mut t = Vec::new();
    for [a, b, c] in [[0, 1, 2], [0, 2, 3], [0, 3, 5], [3, 4, 5]] {
        t.push([point(a, 8.), point(b, 8.), point(c, 8.)]);
        t.push([point(a, 0.), point(c, 0.), point(b, 0.)]);
    }
    for i in 0..6 {
        let j = (i + 1) % 6;
        t.push([point(i, 0.), point(j, 0.), point(j, 8.)]);
        t.push([point(i, 0.), point(j, 8.), point(i, 8.)]);
    }
    crate::cad_loader::write_checked_stl(&path, &t).unwrap();
    path
}

#[test]
fn cnc_corner_readback_tracks_variant_and_exported_step() {
    let mut s = StudioState::new();
    s.load_cad_path(&cnc_angle()).unwrap();
    wait_for(&mut s, |s| s.engine_ready());
    s.enter_adapt_process(AdaptProcess::Cnc, None);
    let id = s.selected_part_id.clone();
    s.check_cnc();
    wait_for(&mut s, |s| !s.engineering_pending("cnc_analyze_toolpath"));
    let preview = s
        .cnc_preview(CncVariant::ThreeAxisRelaxR3)
        .unwrap_or_else(|| panic!("{}", s.status_toast));
    assert_eq!(preview["geometry_screen_passed"], true);
    let price = preview["unit_cost_cny"].as_f64().unwrap();
    for (method, n, rounded) in [
        (CncVariant::FiveAxisOneSetup, 1, false),
        (CncVariant::ThreeAxisRelaxR3, 2, true),
        (CncVariant::ThreeAxisSharp, 2, false),
    ] {
        s.select_cnc_method(method);
        s.commit_active_node();
        wait_for(&mut s, |s| !s.adapting());
        assert!(s.status_toast.contains("已确认"), "{}", s.status_toast);
        let proof = s.engineering.plans[&id].applied.as_ref().unwrap();
        assert_eq!(proof.setups, n);
        assert_eq!(proof.radii.len(), usize::from(rounded));
        assert_eq!(proof.sharp_internal_edges == 0, rounded);
        assert_eq!(proof.volume_after_mm3 > 10014., rounded);
        let digest = proof.finished_sha256.clone();
        s.export_atomic_units();
        wait_for(&mut s, |s| !s.exporting_in_progress);
        let d = s
            .last_delivery
            .as_ref()
            .unwrap_or_else(|| panic!("{}", s.status_toast));
        let doc: Value = serde_json::from_slice(&fs::read(&d.manifest_path).unwrap()).unwrap();
        let files = doc["files"].as_array().unwrap();
        let detail = files.iter().find(|f| f["format"] == "FEATURES").unwrap();
        let a: Value = serde_json::from_slice(
            &fs::read(d.out_dir.join(detail["relative_path"].as_str().unwrap())).unwrap(),
        )
        .unwrap();
        assert_eq!(a["measurements"]["finished_sha256"], digest);
        assert_eq!(a["measurements"]["setups"], n);
        assert_eq!(a["step_matches_part"], true, "{} {:?}", d.out_dir.display(), a);
        assert_eq!(a["geometry_screen_passed"], rounded);
        assert_eq!(doc["release_gates"][4]["passed"], rounded);
        let cost = s
            .active_part()
            .unwrap()
            .price_at(ProcessKind::Cnc, s.batch_qty as f64, false)
            .0;
        assert!((a["estimated_unit_cny"].as_f64().unwrap() - cost).abs() < 0.01);
        if rounded {
            assert!((price - cost).abs() < 0.01);
            assert!((a["measurements"]["radii"][0]["radius_mm"].as_f64().unwrap() - 3.).abs() < 0.001);
        }
    }
}
