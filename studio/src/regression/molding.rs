use super::*;

#[test]
fn mold_evidence_matches_the_selected_grade_part_and_controls() {
    let src = fixture("cooling", [48., 28., 12.], Some(66.));
    let mut s = StudioState::new();
    s.create_new_project_from_source(Some(&src)).unwrap();
    wait_for(&mut s, |s| s.engine_ready() && !s.saving());
    let id = s.graph.as_ref().unwrap().parts[0].part_id.clone();
    let other = s.graph.as_ref().unwrap().parts[1].part_id.clone();
    s.enter_adapt_process(AdaptProcess::Mold, Some(&id));
    s.set_mold_sub_mode(MoldSubMode::CoolingWarpage);
    s.set_mold_material("abs");
    s.set_mold_material("pom");
    s.set_mold_cooling_type(CoolingChannelKind::StraightDrilled);
    s.fix_ejector_pin_whitening();
    let settled = |s: &StudioState| {
        [cooling::PACK, cooling::WARP, cooling::EJECT]
            .iter()
            .all(|t| !s.engineering_pending(t))
    };
    wait_for(&mut s, settled);
    let Some(rep) = s.cooling_report() else {
        panic!("no evidence: {}", s.engineering_error())
    };
    assert_eq!(rep.warp["cooling_layout"], "straight");
    assert_eq!(rep.packing["selected_layout"], "straight");
    let mut expected = json!({
        "mesh_sha256": rep.packing["mesh_sha256"], "studio_revision": rep.packing["studio_revision"],
        "mesh_path": rep.packing["mesh_path"], "material_id": rep.packing["material_id"],
        "batch_qty": s.batch_qty, "cooling_layout": "straight",
        "mold_inputs": rep.cycle["thermal"]["start"]["mold_inputs"],
        "coolant_flow_lpm": 6., "coolant_inlet_c": 22., "packing_pressure_mpa": 65.,
    });
    let packing_ok = |args: &Value, reply: &Value| {
        cooling::validate(cooling::PACK, &s.workspace.part_map[&id], args, reply).is_ok()
    };
    assert!(packing_ok(&expected, rep.packing));
    let mut altered = rep.packing.clone();
    altered["selected_cycle_s"] = json!(0.);
    assert!(!packing_ok(&expected, &altered));
    for key in ["coolant_inlet_c", "coolant_flow_lpm", "packing_pressure_mpa"] {
        let prior = expected[key].clone();
        expected[key] = json!(prior.as_f64().unwrap() + 1.);
        assert!(!packing_ok(&expected, rep.packing), "{key} request mismatch accepted");
        expected[key] = prior;
    }
    assert_eq!(rep.cycle["thermal"]["start"]["mold_inputs"]["tool"], "Alu7075");
    assert!(rep.cycle["thermal"]["start"]["mold_inputs"]["feed"].is_null());
    assert_eq!(rep.pins["cooling_layout"], "straight");
    assert_eq!(rep.packing["mesh_sha256"], rep.pins["mesh_sha256"]);
    assert_eq!(rep.cycle["thermal"], rep.warp["thermal"]);
    assert_eq!(rep.warp["studio_revision"], s.engineering_fingerprint());
    if std::env::var_os("SOLID_CCX").is_some() {
        assert_eq!(
            rep.warp["calculix_comparison"]["nodes_checked"],
            rep.warp["node_count"]
        );
    }
    for i in 0..4 {
        assert_eq!(rep.phase_index(rep.midpoint(i)), i)
    }
    let phases = rep.phases();
    assert!((phases.iter().sum::<f32>() - rep.cycle["total_cycle_s"].as_f64().unwrap() as f32).abs() < 1e-4);
    assert_eq!(rep.pins["ejector_pins"][0]["dia_mm"], 6.);
    for v in [rep.packing, rep.pins, rep.warp] {
        assert_eq!(v["material_id"], "pom_500p");
        assert_eq!(v["mesh_path"], s.active_part().unwrap().meshbin_path);
        assert_eq!(v["part_id"], s.workspace.part_map[&id]);
    }
    assert!(!rep.passes(), "12 mm solid must not get a green release");
    s.apply_cooling_warpage_optimization();
    assert!(s.active_part().unwrap().decision_state != DecisionState::Committed);
    s.select_part_in_adapt(&other);
    assert!(s.cooling_report().is_none());
    wait_for(&mut s, settled);
    assert_eq!(
        s.cooling_report().unwrap().pins["part_id"],
        s.workspace.part_map[&other]
    );
    let before = s.engineering_fingerprint();
    s.set_mold_material("unknown_custom");
    assert_eq!(before, s.engineering_fingerprint());
    s.set_mold_material("abs");
    assert!(s.cooling_report().is_none());
    wait_for(&mut s, settled);
    assert_eq!(s.cooling_report().unwrap().packing["material_id"], "abs_pa757");
    assert!(s.undo_engineering_change());
    wait_for(&mut s, settled);
    assert_eq!(s.cooling_report().unwrap().warp["material_id"], "pom_500p");
    s.set_mold_material("sla_rigid_10k");
    assert!(s.cooling_report().is_none() && settled(&s));
    assert!(s.cooling_status().contains("缺少注塑物性"));
    s.commit_active_node();
    assert_ne!(s.active_part().unwrap().decision_state, DecisionState::Committed);
    s.set_mold_material("abs");
    wait_for(&mut s, settled);
    assert!(s.cooling_report().is_some());
}

#[test]
fn release_checks_every_molded_body_and_preserves_the_selected_layout() {
    let src = fixture("mold-pack", [55., 35., 22.], Some(100.));
    let mut s = StudioState::new();
    s.load_cad_path(&src).unwrap();
    wait_for(&mut s, |s| s.engine_ready());
    let ids = s
        .graph
        .as_ref()
        .unwrap()
        .parts
        .iter()
        .map(|p| p.part_id.clone())
        .collect::<Vec<_>>();
    for id in ids {
        s.assign(&id, ProcessKind::Mold, DecisionState::Exploring, true)
            .unwrap();
    }
    s.set_mold_material("pom");
    s.set_mold_cooling_type(CoolingChannelKind::StraightDrilled);
    s.fix_ejector_pin_whitening();
    s.commit_all_parts_for_release();
    s.export_atomic_units();
    wait_for(&mut s, |s| !s.exporting_in_progress);
    let d = s
        .last_delivery
        .as_ref()
        .unwrap_or_else(|| panic!("{}", s.status_toast));
    let m: Value = serde_json::from_slice(&fs::read(&d.manifest_path).unwrap()).unwrap();
    let mut seen = std::collections::BTreeSet::new();
    for file in m["files"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|f| f["format"] == "THERMAL")
    {
        let rep: Value = serde_json::from_slice(
            &fs::read(d.out_dir.join(file["relative_path"].as_str().unwrap())).unwrap(),
        )
        .unwrap();
        assert_eq!(rep["material_id"], "pom_500p");
        assert_eq!(rep["warpage"]["cooling_layout"], "straight");
        assert_eq!(rep["ejection"]["ejector_pins"][0]["dia_mm"], 6.);
        assert!(seen.insert(rep["part_id"].as_str().unwrap().to_owned()));
    }
    assert_eq!(seen.len(), 2);
    assert_eq!(m["release_gates"][4]["passed"], false);
    assert_eq!(m["release_gates"][4]["mold_review"].as_array().unwrap().len(), 2);
    assert!(!s.can_release_production_pack().0);
}

#[test]
fn shell_and_through_measurements_survive_replay_and_save() {
    let src = fixture("shell", [58., 32., 12.], None);
    let mut s = StudioState::new();
    let dir = s.create_new_project_from_source(Some(&src)).unwrap();
    wait_for(&mut s, |s| s.engine_ready() && !s.saving());
    s.enter_adapt_process(AdaptProcess::Mold, None);
    s.set_mold_sub_mode(MoldSubMode::DfmMorph);
    let id = s.selected_part_id.clone();
    let volume = |s: &StudioState| s.active_part().unwrap().metrics.volume_cm3 as f64;
    let apply = |s: &mut StudioState| {
        s.commit_active_node();
        wait_for(s, |s| !s.adapting());
        assert!(s.status_toast.contains("已确认"), "{}", s.status_toast);
        s.last_dfm_export_path.clone().unwrap()
    };
    let primary = apply(&mut s);
    assert!((volume(&s) - 22.272).abs() < 0.01);
    s.toggle_morph(3);
    assert!(s.pending_edits());
    let shell = apply(&mut s);
    assert_ne!(shell, primary);
    let v = volume(&s);
    assert!((v - 7.152).abs() < 0.005, "{v}");
    s.toggle_morph(2);
    let through = apply(&mut s);
    let after = volume(&s);
    assert!((v - after - 0.036).abs() < 0.002, "{after}");
    assert_ne!(fs::read(&through).unwrap(), fs::read(&shell).unwrap());
    assert!(s.undo_engineering_change());
    assert_eq!(volume(&s), v);
    assert!(s.redo_engineering_change());
    assert_eq!(volume(&s), after);
    let rev = s.engineering_fingerprint();
    s.save_snapshot("mold").unwrap();
    wait_for(&mut s, |s| !s.saving());
    assert!(s.last_save_error.is_empty(), "{}", s.last_save_error);
    s.request_close_or_switch(PendingCloseAction::CloseToHub);
    s.open_project_dir(&dir).unwrap();
    wait_for(&mut s, |s| s.engine_ready());
    assert_eq!(s.engineering_fingerprint(), rev);
    assert_eq!(volume(&s), after);
    let rep = s.engineering.plans[&id].applied.as_ref().unwrap();
    assert!(rep.through_open);
    assert_eq!(rep.wall_after_mm, Some(2.));
}
