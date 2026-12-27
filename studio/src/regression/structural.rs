use super::*;

#[test]
fn wall_cases_rebuild_the_selected_member_with_force_faces_and_limits() {
    let src = fixture("wall-case", [58., 32., 12.], None);
    let mut s = StudioState::new();
    let project = s.create_new_project_from_source(Some(&src)).unwrap();
    wait_for(&mut s, |s| {
        s.engine_ready() && s.active_project_dir.is_some() && !s.saving()
    });
    s.enter_adapt_sub_tab(AdaptSubTab::WallSizing);
    let raw = spatial::triangles(s.active_part().unwrap()).unwrap();
    for (fixed, x) in [(true, 0.), (false, 58.)] {
        let i = raw.iter().position(|t| t.iter().all(|p| p[0] == x)).unwrap();
        let [a, b, c] = raw[i];
        s.pick_wall_face(fixed);
        assert_eq!(s.wall_picking(), Some(fixed));
        let mut point: [f32; 3] = std::array::from_fn(|k| (a[k] + b[k] + c[k]) / 3.);
        point[0] += if fixed { -0.000004 } else { 0.000004 };
        s.wall_hit(i, point);
        let case = s.load_case(&s.selected_part_id);
        let chosen = if fixed { case.fixed } else { case.loaded };
        let solid_moldflow::mechanics::Face::Pick { face, point_mm } = chosen else {
            panic!("missing picked load boundary")
        };
        assert_eq!(face, i);
        assert_eq!(point_mm[0], x);
        assert_eq!(point_mm[1..], point[1..]);
    }
    let invalid = s.engineering_fingerprint();
    assert!(s.wall_limits("0", "1", "-5").is_err());
    assert_eq!(s.engineering_fingerprint(), invalid);
    s.cycle_case(2);
    s.wall_limits("1.2", "2.8", "1.2").unwrap();
    wait_for(&mut s, |s| !s.engineering_pending("fea_size_wall_anisotropic"));
    assert!(s.wall_checked(), "{} {}", s.engineering_error(), s.status_toast);
    let v = s.current_report("fea_size_wall_anisotropic").unwrap();
    assert!(v["fixed_face_used"].as_str().unwrap().starts_with("triangle:"));
    assert!(v["load_face_used"].as_str().unwrap().starts_with("triangle:"));
    assert_eq!(v["print_orientation_deg"], 90);
    assert_eq!(v["max_deflection_mm"], 1.2);
    assert!((v["load_n"].as_f64().unwrap() - 11.772).abs() < 1e-5);
    assert!((s.wall_sizing.options[2].safety_factor - s.wall_sizing.fdm_vertical_safety).abs() < 1e-4);
    s.select_wall_sizing_option(0);
    let quote = s.wall_sizing.active_option().unwrap().unit_cost_cny;
    let before = s.engineering_fingerprint();
    let option = s.wall_sizing.active_option().unwrap();
    assert!(!option.eliminated, "{option:?}");
    let proof = &option.modeled.as_ref().unwrap().verified;
    let expected = proof.response.min_fos as f32;
    let digest = proof.geometry.finished_sha256.clone();
    s.apply_wall_sizing_to_part();
    let revised = s.engineering_fingerprint();
    assert_ne!(before, revised, "{:?}", s.receipts);
    wait_for(&mut s, |s| !s.engineering_pending("fea_analyze_load"));
    assert!(
        s.fea_cache.complete && s.fea_cache.all_safe,
        "{} {:?}",
        s.engineering_error(),
        s.receipts
    );
    assert!((s.fea_cache.weakest_fos - expected).abs() < 0.001);
    assert!((s.tco_cache.active_unit_tco_cny - quote).abs() < 0.005);
    assert!(s.undo_engineering_change());
    assert_eq!(before, s.engineering_fingerprint());
    assert!(s.wall_checked());
    assert!(s.wall_sizing.options[0].modeled.is_some());
    assert_eq!(raw, spatial::triangles(s.active_part().unwrap()).unwrap());
    assert!(s.redo_engineering_change());
    assert_eq!(revised, s.engineering_fingerprint());
    s.save_active_project_verified().unwrap();
    wait_for(&mut s, |s| !s.saving());
    assert!(!s.engineering_dirty, "{}", s.last_save_error);
    s.close_active_project();
    s.open_project_dir(&project).unwrap();
    wait_for(&mut s, |s| s.engine_ready());
    assert_eq!(revised, s.engineering_fingerprint());
    assert_eq!(
        solid_geometry::dfm::digest(&spatial::triangles(s.active_part().unwrap()).unwrap()),
        digest
    );
}

#[test]
fn wall_infeasible_and_stale_options_cannot_mutate_the_model() {
    let src = fixture("wall-reject", [80., 14., 4.], None);
    let mut s = StudioState::new();
    s.load_cad_path(&src).unwrap();
    s.enter_adapt_sub_tab(AdaptSubTab::WallSizing);
    s.wall_limits("20", "2.5", "1.0").unwrap();
    wait_for(&mut s, |s| !s.engineering_pending("fea_size_wall_anisotropic"));
    assert!(s.wall_checked(), "{}", s.engineering_error());
    let before = s.engineering_fingerprint();
    let report = s.current_report("fea_size_wall_anisotropic").unwrap();
    assert_eq!(report["has_feasible_option"], false);
    assert!(report["recommended_process"].is_null());
    assert_eq!(report["dial_gauge_pass"], false);
    for i in 0..5 {
        s.select_wall_sizing_option(i);
        assert!(s.wall_sizing.active_option().unwrap().eliminated);
        s.apply_wall_sizing_to_part();
        assert_eq!(s.engineering_fingerprint(), before);
    }
    s.wall_limits("1", "2.5", "1.0").unwrap();
    assert!(!s.wall_checked());
    let pending = s.engineering_fingerprint();
    s.apply_wall_sizing_to_part();
    assert_eq!(s.engineering_fingerprint(), pending);
    wait_for(&mut s, |s| !s.engineering_pending("fea_size_wall_anisotropic"));
    assert!(s.wall_checked(), "{}", s.engineering_error());
    assert!(s.wall_sizing.options.iter().any(|o| !o.eliminated));
}
