use super::*;

#[test]
fn gate_requests_bind_one_reviewed_solution_to_the_selected_face() {
    let src = fixture("typed-gate", [58., 32., 12.], None);
    let mut s = StudioState::new();
    s.create_new_project_from_source(Some(&src)).unwrap();
    wait_for(&mut s, |s| {
        s.engine_ready() && s.active_project_dir.is_some() && !s.saving()
    });
    let valid = "move gate 1 to (8, 18, 12) mm";
    s.run_ai_prompt(valid);
    assert!(s.proposal_text().is_none());
    s.enter_adapt_process(AdaptProcess::Mold, None);
    s.set_mold_sub_mode(MoldSubMode::Moldflow);
    wait_for(&mut s, |s| s.fill_preview().is_some());
    s.select_fill_layout(1);
    let revision = s.engineering_fingerprint();
    let original = s.fill_preview().unwrap().clone();
    for text in [
        "move gate 1 to 8,18,11 mm",
        "移动浇口5到 8 18 12 毫米",
        "move gate 0 to (8,18,12) mm",
        "move gate 1 to (8,18,12)",
        "move gate 1 to (8,18,12) cm",
        "move gate 1 to NaN,18,12 mm",
        "do not move gate 1 to (8,18,12) mm",
        "移动浇口1到8,18,12 mm？",
        "移动浇口1到8，18毫米",
        "move gate 1 to (8,18,12,13) mm",
        "move gate 1 to 42.92,23.68,12 mm",
    ] {
        s.run_ai_prompt(text);
        assert!(s.proposal_text().is_none(), "{}", text);
        assert_eq!(revision, s.engineering_fingerprint());
    }
    s.ai_follow = true;
    s.run_ai_prompt(valid);
    let details = s.proposal_text().unwrap().to_string();
    for keyword in ["G1", "浇口 1", "(8, 18, 12)", "锁模", "充模", "单件估算"] {
        assert!(details.contains(keyword), "{details}");
    }
    assert_eq!(revision, s.engineering_fingerprint());
    assert_eq!(s.fill_preview().unwrap().gates(), original.gates());
    s.resolve_prompt(false);
    assert_eq!(revision, s.engineering_fingerprint());
    s.run_ai_prompt("移动浇口1到8，18，12毫米");
    assert_eq!(s.proposal_text(), Some(details.as_str()));
    s.select_fill_layout(1); // even reselecting the same variant invalidates the reviewed generation
    assert_eq!(revision, s.engineering_fingerprint());
    s.resolve_prompt(true);
    assert_eq!(s.fill_preview().unwrap().gates(), original.gates());
    s.run_ai_prompt(valid);
    s.resolve_prompt(true);
    let next = s.fill_preview().unwrap();
    assert_eq!(next.gates()[0].point_mm, [8., 18., 12.]);
    assert_eq!(next.gates()[1..], original.gates()[1..]);
    assert_ne!(next.selected().scalars, original.selected().scalars);
    assert!(next.selected().metrics.thermal.is_some());
    for i in [0, 2, 3] {
        assert_eq!(next.results[i].metrics, original.results[i].metrics);
    }
    assert_ne!(s.engineering_fingerprint(), revision);
    assert!(s.undo_engineering_change());
    assert_eq!(s.engineering_fingerprint(), revision);
    wait_for(&mut s, |s| s.fill_preview().is_some());
    assert_eq!(s.fill_preview().unwrap().gates(), original.gates());
}

#[test]
fn physical_gate_drag_replay_undo_and_issued_fields_agree() {
    let src = fixture("fill", [58., 32., 12.], None);
    let mut s = StudioState::new();
    let dir = s.create_new_project_from_source(Some(&src)).unwrap();
    wait_for(&mut s, |s| {
        s.engine_ready() && s.active_project_dir.is_some() && !s.saving()
    });
    s.enter_adapt_process(AdaptProcess::Mold, None);
    s.set_mold_sub_mode(MoldSubMode::Moldflow);
    wait_for(&mut s, |s| s.fill_preview().is_some());
    s.select_fill_layout(1);
    let a = s.fill_preview().unwrap().clone();
    assert_ne!(s.fill_cost(0), s.fill_cost(1));
    let rev = s.engineering_fingerprint();
    let g = a.gates()[0];
    let pos = a.surface.original[g.face];
    let at = |t: f32| {
        Some((
            g.face,
            std::array::from_fn(|j| pos[0][j] * t + pos[1][j] * (0.68 - t) + pos[2][j] * 0.32),
        ))
    };
    // The first point overlaps gate 4 and is rejected.
    s.move_fill_gate(&a.key, 0, at(0.25), true);
    assert_eq!(a.gates(), s.fill_preview().unwrap().gates());
    s.move_fill_gate(&a.key, 0, at(0.42), false);
    assert_ne!(a.gates(), s.fill_preview().unwrap().gates());
    assert_eq!(s.engineering_fingerprint(), rev);
    s.move_fill_gate(&a.key, 0, None, true);
    assert_eq!(a.gates(), s.fill_preview().unwrap().gates());
    s.move_fill_gate(&a.key, 0, at(0.42), false);
    s.move_fill_gate(&a.key, 0, at(0.50), true);
    let b = s.fill_preview().unwrap().clone();
    assert_ne!(a.selected().scalars, b.selected().scalars);
    assert!(s.flow_selected());
    let updated = s.engineering_fingerprint();
    assert_ne!(rev, updated);
    assert!(s.undo_engineering_change());
    assert_eq!(s.engineering_fingerprint(), rev);
    assert!(s.redo_engineering_change());
    assert_eq!(s.engineering_fingerprint(), updated);
    wait_for(&mut s, |s| s.flow_selected());
    assert_eq!(s.fill_preview().unwrap().gates(), b.gates());
    s.commit_active_node();
    wait_for(&mut s, |s| !s.adapting());
    assert_eq!(
        s.active_part().unwrap().assigned_process,
        ProcessKind::Mold,
        "{}",
        s.status_toast
    );
    let after = s.engineering_fingerprint();
    s.save_snapshot("gate").unwrap();
    wait_for(&mut s, |s| !s.saving());
    s.request_close_or_switch(PendingCloseAction::CloseToHub);
    s.open_project_dir(&dir).unwrap();
    wait_for(&mut s, |s| s.engine_ready());
    assert_eq!(s.mold.sub_mode, MoldSubMode::Moldflow);
    wait_for(&mut s, |s| s.fill_preview().is_some());
    assert_eq!(s.engineering_fingerprint(), after);
    assert_eq!(s.fill_preview().unwrap().gates(), b.gates());
    assert!(s.flow_selected());
    s.export_atomic_units();
    wait_for(&mut s, |s| !s.exporting_in_progress);
    let d = s
        .last_delivery
        .as_ref()
        .unwrap_or_else(|| panic!("{}", s.status_toast));
    let file = fs::read_dir(d.out_dir.join("03_mold"))
        .unwrap()
        .flatten()
        .find(|e| e.file_name().to_string_lossy().ends_with("_fill.json"))
        .unwrap();
    let job: Value = serde_json::from_slice(&fs::read(file.path()).unwrap()).unwrap();
    assert_eq!(job["mesh_sha256"], b.surface.mesh_sha256);
    assert_eq!(job["layout"]["selected"], 1);
    assert_eq!(job["solutions"].as_array().unwrap().len(), 4);
    let plan = &s.engineering.layouts[&s.selected_part_id];
    let check = |v: &Value| {
        b.surface
            .verify_study(v, plan, s.mold.steel.metal(), s.mold.conformal())
    };
    check(&job).unwrap();
    let mut altered = job.clone();
    for key in [
        "/vertices_mm/0/1",
        "/triangles/1/2",
        "/solutions/0/scalars/37/0",
        "/solutions/3/scalars/1/1",
        "/solutions/2/scalars/3/2",
        "/solutions/1/fronts/meetings/0/endpoints_mm/0/0",
        "/solutions/1/fronts/vent_review/0/point_mm/0",
        "/solutions/1/metrics/weld_length_mm",
        "/solutions/0/source_gate/1",
    ] {
        let original = altered.pointer(key).unwrap().clone();
        *altered.pointer_mut(key).unwrap() = serde_json::json!(900);
        assert!(check(&altered).is_err(), "accepted a changed {key}");
        *altered.pointer_mut(key).unwrap() = original;
    }
    let thermal_path = file.path().with_file_name(
        file.file_name()
            .to_string_lossy()
            .replace("_fill.json", "_thermal.json"),
    );
    let issued = fs::read(&thermal_path).unwrap();
    let report: Value = serde_json::from_slice(&issued).unwrap();
    assert_eq!(report["mold_inputs"], job["mold_inputs"]);
    assert_eq!(
        report["warpage"]["thermal"],
        report["packing"]["conformal"]["thermal"]
    );
    assert_eq!(
        report["packing"]["conformal"]["thermal"]["start"]["mold_inputs"],
        job["mold_inputs"]
    );
    assert_eq!(
        report["packing"]["fill_time_s"],
        job["solutions"][1]["metrics"]["arrival_max_s"]
    );
    assert_eq!(
        report["packing"]["conformal"]["total_cycle_s"],
        job["solutions"][1]["metrics"]["cycle_s"]
    );
    assert_eq!(job["mold_inputs"]["feed"]["gates"], job["layout"]["gates"][1]);
    assert_eq!(report["cost_basis"], "selected_gate_and_cycle");
    let field: Vec<[f32; 3]> = serde_json::from_value(job["solutions"][1]["scalars"].clone()).unwrap();
    assert_eq!(field.as_slice(), b.selected().scalars.as_slice());
    assert!((s.fill_cost(1).unwrap() - job["amortized_unit_cny"].as_f64().unwrap()).abs() < 1e-5);
    let pid = s.selected_part_id.clone();
    let rate = s.active_part().unwrap().active_unit_cost();
    assert_eq!(s.fill_cost(1).unwrap(), rate);
    s.set_mold_sub_mode(MoldSubMode::CoolingWarpage);
    wait_for(&mut s, |s| {
        [cooling::PACK, cooling::WARP, cooling::EJECT]
            .iter()
            .all(|t| !s.engineering_pending(t))
    });
    let selected = s.cooling_report().unwrap_or_else(|| {
        panic!(
            "{} / {:?}",
            s.engineering_error(),
            [cooling::PACK, cooling::WARP, cooling::EJECT].map(|t| s.current_report(t).is_some())
        )
    });
    assert_eq!(selected.cycle["thermal"], report["warpage"]["thermal"]);
    assert_eq!(
        selected.warp["max_warpage_mm"],
        report["warpage"]["max_warpage_mm"]
    );
    s.set_mold_cooling_type(CoolingChannelKind::StraightDrilled);
    assert_eq!(s.active_part().unwrap().decision_state, DecisionState::Exploring);
    wait_for(&mut s, |s| {
        [cooling::PACK, cooling::WARP, cooling::EJECT]
            .iter()
            .all(|t| !s.engineering_pending(t))
    });
    let selected = s.cooling_report().unwrap_or_else(|| {
        panic!(
            "{} / {:?}",
            s.engineering_error(),
            [cooling::PACK, cooling::WARP, cooling::EJECT].map(|t| s.current_report(t).is_some())
        )
    });
    assert_eq!(
        selected.cycle["thermal"],
        report["packing"]["straight"]["thermal"]
    );
    let cheaper_tool = s.active_part().unwrap().active_unit_cost();
    assert_ne!(cheaper_tool, rate);
    assert_eq!(
        s.active_part().unwrap().fill_quote.unwrap()[0],
        b.selected().metrics.thermal.unwrap().straight.piece_cny
    );
    let original = s.engineering.layouts[&pid].clone();
    s.engineering.layouts.get_mut(&pid).unwrap().quote[1] += 900.;
    s.refresh_tco();
    s.export_atomic_units();
    wait_for(&mut s, |s| !s.exporting_in_progress);
    assert!(
        s.last_delivery.is_none() && s.status_toast.contains("报价"),
        "{}",
        s.status_toast
    );
    assert_eq!(issued, fs::read(&thermal_path).unwrap());
    s.engineering.layouts.insert(pid.clone(), original);
    s.set_tooling(crate::model::MoldSteel::P20, 2);
    assert!(s.stale_mold_rate(&pid));
    s.commit_all_parts_for_release();
    assert_ne!(s.active_part().unwrap().decision_state, DecisionState::Committed);
    s.apply_cooling_warpage_optimization();
    assert_eq!(s.mold.sub_mode, MoldSubMode::Moldflow);
    wait_for(&mut s, |s| s.fill_preview().is_some());
    s.select_fill_layout(1);
    assert!(s.flow_selected());
    assert!(!s.stale_mold_rate(&pid));
    let updated = s.fill_cost(1).unwrap();
    assert_eq!(updated, s.active_part().unwrap().active_unit_cost());
    assert_ne!(updated, cheaper_tool);
    s.set_mold_material("pom");
    assert!(!s.flow_selected());
    assert!(s.stale_mold_rate(&pid));
    assert!(!s.can_release_production_pack().0);
}

#[test]
fn cavity_count_and_planned_tool_life_reach_the_receipt() {
    let src = fixture("life", [24., 24., 2.8], None);
    let mut s = StudioState::new();
    s.load_cad_path(&src).unwrap();
    wait_for(&mut s, |s| s.engine_ready());
    s.enter_adapt_process(AdaptProcess::Mold, None);
    s.set_mold_sub_mode(MoldSubMode::Moldflow);
    for (qty, cavities, sets) in [(3000, 1, 1), (3001, 1, 2), (5000, 1, 2), (5000, 2, 1)] {
        s.set_global_batch(qty);
        s.set_tooling(crate::model::MoldSteel::Alu7075, cavities);
        wait_for(&mut s, |s| {
            s.fill_preview()
                .is_some_and(|f| f.selected().metrics.cavities == cavities)
        });
        s.select_fill_layout(1);
        assert!(s.flow_selected());
        let preview = s.fill_cost(1).unwrap();
        s.commit_active_node();
        wait_for(&mut s, |s| !s.adapting());
        let p = s.active_part().unwrap();
        let id = s.workspace.part_map[&p.part_id].clone();
        let (base, tool) = p.base_rates(ProcessKind::Mold, false);
        assert_eq!(p.mold_capacity, 3000 * cavities as u32);
        let expected = solid_geometry::machining::quote(true, base, tool * sets as f64, qty as f64);
        assert_eq!(preview, expected.0);
        assert_eq!(p.active_unit_cost(), expected.0);
        assert_eq!(p.active_tooling_cost(), expected.1);
        s.export_atomic_units();
        wait_for(&mut s, |s| !s.exporting_in_progress);
        let d = s
            .last_delivery
            .as_ref()
            .unwrap_or_else(|| panic!("{}", s.status_toast));
        let m: Value = serde_json::from_slice(&fs::read(&d.manifest_path).unwrap()).unwrap();
        assert_eq!(
            m["inputs"]["settings"]["quotes"][&id]["mold_capacity"],
            3000 * cavities as u32
        );
        let dir = d.out_dir.join("03_mold");
        let job: Value =
            serde_json::from_slice(&fs::read(dir.join(format!("{id}_fill.json"))).unwrap()).unwrap();
        let heat: Value =
            serde_json::from_slice(&fs::read(dir.join(format!("{id}_thermal.json"))).unwrap()).unwrap();
        assert_eq!(job["amortized_unit_cny"], expected.0);
        assert_eq!(job["tooling_cny"], expected.1);
        assert_eq!(heat["tool_sets"], sets);
        assert_eq!(heat["passed"], true);
        assert_eq!(m["release_gates"][4]["mold_missing_source_step"][0], id);
        assert_eq!(m["all_validated"], false);
    }
}
