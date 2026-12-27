use super::*;

fn plate_with_bore(name: &str, d: f32) -> PathBuf {
    let file = std::env::temp_dir().join(format!("{}-{}-bore.stl", name, std::process::id()));
    let _ = fs::remove_file(&file);
    let mut mesh = Vec::new();
    let points = |i: usize| {
        let (s, c) = ((i % 64) as f32 * std::f32::consts::TAU / 64.).sin_cos();
        let outer = c.abs().max(s.abs());
        let x = 30. + c * d * 0.5;
        let y = 26. + s * d * 0.5;
        let u = 30. * (1. + c / outer);
        let v = 26. * (1. + s / outer);
        [[u, v, 0.], [u, v, 12.], [x, y, 0.], [x, y, 12.]]
    };
    for i in 0..64 {
        let [a, b, c, e] = points(i);
        let [f, g, h, j] = points(i + 1);
        for [l, m, n, o] in [[a, f, g, b], [h, c, e, j], [c, h, f, a], [b, g, j, e]] {
            mesh.push([l, m, n]);
            mesh.push([l, n, o]);
        }
    }
    crate::cad_loader::write_checked_stl(&file, &mesh).unwrap();
    file
}

fn datum_package(s: &mut StudioState) -> (Value, Value) {
    s.commit_all_parts_for_release();
    s.export_atomic_units();
    wait_for(s, |s| !s.exporting_in_progress);
    let d = s
        .last_delivery
        .as_ref()
        .unwrap_or_else(|| panic!("{}", s.status_toast));
    let m: Value = serde_json::from_slice(&fs::read(&d.manifest_path).unwrap()).unwrap();
    let v: Value =
        serde_json::from_slice(&fs::read(d.out_dir.join("07_assembly/datum_measurements.json")).unwrap())
            .unwrap();
    assert_eq!(m["release_gates"][2]["passed"], v["passed"]);
    assert_eq!(m["revision"], v["revision"]);
    (v, m)
}

#[test]
fn datum_fdm_bore_is_remeasured_in_each_issued_layer_and_locked_across_reopen() {
    let src = plate_with_bore("measured", 22.);
    let mut s = StudioState::new();
    let dir = s.create_new_project_from_source(Some(&src)).unwrap();
    wait_for(&mut s, |s| {
        s.engine_ready() && s.active_project_dir.is_some() && !s.saving()
    });
    let id = s.selected_part_id.clone();
    s.assign(&id, ProcessKind::Fdm, DecisionState::Exploring, true)
        .unwrap();
    s.enter_adapt_process(AdaptProcess::Fdm, Some(&id));
    wait_for(&mut s, |s| !s.slicing_in_progress());
    let original_preview = s.active_slice_summary.as_ref().unwrap().beads_sha256.clone();
    let saved_pins = dir.join("03_tune/spatial_pins.json");
    let before = fs::read(&saved_pins).unwrap();
    s.enter_adapt_sub_tab(AdaptSubTab::DatumLock);
    wait_for(&mut s, |s| !s.engineering_pending("datum_lock_and_offset"));
    assert_eq!(
        fs::read(saved_pins).unwrap(),
        before,
        "preview must not replace a saved revision"
    );
    assert_eq!(s.datum_lock.datums.len(), 1, "{}", s.engineering_error());
    assert!((s.datum_lock.datums[0].radius_mm - 11.).abs() < 0.001);
    let report = s.current_report("datum_lock_and_offset").unwrap();
    let engine_id = &s.workspace.part_map[&id];
    for i in 0..7 {
        let mut v = report.clone();
        match i {
            0 => v["datum_count"] = serde_json::json!(2),
            1 => v["feature_history_path"] = serde_json::json!("unexpected-write"),
            2 => v["locked_datums"][0]["part_id"] = serde_json::json!("unknown"),
            3 => v["cross_process_offsets"][0]["process_a"] = serde_json::json!("cnc"),
            4 => v["proposed_corrections"][engine_id][0]["key"] = serde_json::json!("bogus"),
            5 => v["proposed_corrections"][engine_id][0]["after_mm"] = serde_json::json!(22.4),
            _ => v["studio_finished"] = serde_json::json!(true),
        }
        assert!(
            s.validate_datums(&v).is_err(),
            "accepted inconsistent datum response {i}"
        );
    }
    let rule = s.allowance_rules()[0].clone();
    assert!((rule.after_mm - 22.2).abs() < 0.001);
    let (pending, _) = datum_package(&mut s);
    assert_eq!(pending["passed"], false);
    assert!(!s.can_release_production_pack().0);
    s.request_datums();
    wait_for(&mut s, |s| !s.engineering_pending("datum_lock_and_offset"));
    let old = s.active_part().unwrap().metrics.volume_cm3;
    s.toggle_allowance().unwrap();
    let rev = s.engineering_fingerprint();
    assert!(s.active_part().unwrap().metrics.volume_cm3 < old);
    wait_for(&mut s, |s| !s.slicing_in_progress());
    let edited_preview = s.active_slice_summary.as_ref().unwrap().beads_sha256.clone();
    assert_ne!(edited_preview, original_preview);
    assert!(s.undo_engineering_change());
    assert_eq!(s.active_part().unwrap().metrics.volume_cm3, old);
    assert_eq!(
        s.active_slice_summary.as_ref().unwrap().beads_sha256,
        original_preview
    );
    assert!(s.redo_engineering_change());
    assert_eq!(
        s.active_slice_summary.as_ref().unwrap().beads_sha256,
        edited_preview
    );
    assert_eq!(rev, s.engineering_fingerprint());
    s.save_snapshot("allowance").unwrap();
    wait_for(&mut s, |s| !s.saving());
    s.close_active_project();
    s.open_project_dir(&dir).unwrap();
    wait_for(&mut s, |s| s.engine_ready());
    assert_eq!(rev, s.engineering_fingerprint());
    assert_eq!(s.allowance_rules(), vec![rule]);
    let (v, m) = datum_package(&mut s);
    assert_eq!(v["passed"], true, "{}", v["errors"]);
    let expected = m["files"]
        .as_array()
        .unwrap()
        .iter()
        .find(|f| f["format"] == "SBD1")
        .unwrap();
    assert_eq!(expected["sha256"], edited_preview);
    let bore = &v["records"][&s.workspace.part_map[&id]]["measurements"][0];
    assert!((bore["observed_mm"].as_f64().unwrap() - 22.2).abs() < 0.002);
    assert_eq!(bore["toolpath"]["layers"], 60);
    assert!(bore["toolpath"]["diameter_range_mm"]
        .as_array()
        .unwrap()
        .iter()
        .all(|d| (d.as_f64().unwrap() - 22.2).abs() < 0.03));
    assert_eq!(m["all_validated"], true, "{}", m["release_gates"]);
}

#[test]
fn datum_insert_and_directed_plane_are_measured_on_real_powder_builds() {
    let mut s = StudioState::new();
    s.load_cad_path(&plate_with_bore("insert", 3.)).unwrap();
    let id = s.selected_part_id.clone();
    s.assign(&id, ProcessKind::SlsMjf, DecisionState::Exploring, true)
        .unwrap();
    s.enter_adapt_sub_tab(AdaptSubTab::DatumLock);
    wait_for(&mut s, |s| !s.engineering_pending("datum_lock_and_offset"));
    assert_eq!(s.allowance_rules()[0].after_mm, 4.6);
    s.toggle_allowance().unwrap();
    let (v, _) = datum_package(&mut s);
    assert_eq!(v["passed"], true, "{}", v["errors"]);
    assert!(
        (v["records"][&s.workspace.part_map[&id]]["measurements"][0]["observed_mm"]
            .as_f64()
            .unwrap()
            - 4.6)
            .abs()
            < 0.002
    );
    s.load_cad_path(&fixture("relief", [48., 18., 6.], Some(48.05)))
        .unwrap();
    let mut parts = s.graph.as_ref().unwrap().parts.clone();
    parts.sort_by(|a, b| a.metrics.bbox_min_mm[0].total_cmp(&b.metrics.bbox_min_mm[0]));
    let (a, b) = (&parts[0].part_id, &parts[1].part_id);
    s.assign(a, ProcessKind::Cnc, DecisionState::Exploring, false)
        .unwrap();
    s.assign(b, ProcessKind::SlsMjf, DecisionState::Exploring, false)
        .unwrap();
    s.select_part_in_adapt(b);
    s.enter_adapt_sub_tab(AdaptSubTab::DatumLock);
    s.request_datums();
    wait_for(&mut s, |s| !s.engineering_pending("datum_lock_and_offset"));
    let rows = s.allowance_rules();
    assert_eq!(
        rows.len(),
        1,
        "{:?} {}",
        s.datum_lock.clearance_rows,
        s.engineering_error()
    );
    assert!((rows[0].after_mm - 48.15).abs() < 0.002);
    s.toggle_allowance().unwrap();
    let g = s.graph.as_ref().unwrap();
    assert!((g.part_by_id(a).unwrap().metrics.bbox_max_mm[0] - 48.).abs() < 0.002);
    assert!((g.part_by_id(b).unwrap().metrics.bbox_min_mm[0] - 48.15).abs() < 0.002);
    let (v, _) = datum_package(&mut s);
    assert!(
        v["records"][&s.workspace.part_map[b]]["measurements"]
            .as_array()
            .is_some_and(|v| !v.is_empty()),
        "{}",
        v["errors"]
    );
}
