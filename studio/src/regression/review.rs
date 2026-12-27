//! Reproductions for issues found during the independent desktop review.
use super::*;

#[test]
fn review_filename_reopens_and_branch_drops_issuer_state() {
    let original = fixture("review-label", [50., 25., 13.], None);
    let path = original.with_file_name("sample plate 01.stl");
    fs::rename(original, &path).unwrap();
    let mut s = StudioState::new();
    s.load_cad_path(&path).unwrap();
    wait_for(&mut s, |s| s.engine_ready());
    let g = s.graph.as_ref().unwrap();
    let mut groups = groups::membership(g);
    assert_eq!(groups[0].name, "组 1 · sample plate");
    groups[0].name.push(' ');
    assert!(groups::validate_save(g, &groups).is_err());
    assert_eq!(
        groups::restore(g, &groups).unwrap()[0].display_name,
        "组 1 · sample plate"
    );
    groups[0].name = "user group ".into();
    assert!(groups::restore(g, &groups).is_err());
    s.set_global_batch(1000);
    let dir = s.save_project_as().unwrap();
    wait_for(&mut s, |s| !s.saving());
    assert_eq!(
        s.active_project_dir.as_ref(),
        Some(&dir),
        "{}",
        s.last_save_error
    );
    s.close_active_project();
    s.open_project_dir(&dir).unwrap();
    wait_for(&mut s, |s| s.engine_ready());
    assert_eq!(s.batch_qty, 1000);
    s.last_delivery = Some(Default::default());
    s.exported_fingerprint = s.engineering_fingerprint();
    s.printer_job.status = "queued".into();
    s.save_active_project_verified().unwrap();
    wait_for(&mut s, |s| !s.saving());
    assert!(s.last_delivery.is_some());
    let child = s
        .save_as_named(&format!("review-fork-{}", std::process::id()))
        .unwrap();
    wait_for(&mut s, |s| !s.saving());
    assert_eq!(
        s.active_project_dir.as_ref(),
        Some(&child),
        "{}",
        s.last_save_error
    );
    assert!(s.last_delivery.is_none() && s.exported_fingerprint.is_empty());
    assert_ne!(s.printer_job.status, "queued");
    assert!(s.dispatch_to_printer_queue().is_err());
}

#[test]
fn review_advice_tracks_quantity_without_overwriting_manual_assignment() {
    let path = fixture("review-rail", [200., 12., 4.], None);
    let mut s = StudioState::new();
    s.load_cli(&[
        "studio".into(),
        "--batch".into(),
        "10".into(),
        "--load".into(),
        path.to_string_lossy().into_owned(),
    ]);
    let p = &s.graph.as_ref().unwrap().parts[0];
    assert_eq!(p.recommended_process, ProcessKind::Fdm);
    assert_eq!(p.assigned_process, ProcessKind::Fdm);
    s.set_global_batch(200);
    let p = &s.graph.as_ref().unwrap().parts[0];
    assert_eq!(p.recommended_process, ProcessKind::Mold);
    assert_eq!(p.assigned_process, ProcessKind::Fdm);
    s.apply_global_strategy(GlobalStrategy::HybridOptimal);
    assert_eq!(
        s.graph.as_ref().unwrap().parts[0].assigned_process,
        ProcessKind::Mold
    );
    s.set_global_batch(50);
    s.apply_global_strategy(GlobalStrategy::HybridOptimal);
    assert_eq!(
        s.graph.as_ref().unwrap().parts[0].assigned_process,
        ProcessKind::Fdm
    );
}

#[test]
fn review_launch_material_and_cooling_reprice_and_reopen_commitments() {
    let path = fixture("review-resin", [230., 42., 20.], None);
    let mut s = StudioState::new();
    s.load_cad_path(&path).unwrap();
    let part = &mut s.graph.as_mut().unwrap().parts[0];
    assert_eq!(part.assigned_process, ProcessKind::Mold);
    part.decision_state = DecisionState::Committed;
    s.refresh_tco();
    let old = s.tco_cache.active_unit_tco_cny;
    s.load_cli(&["studio".into(), "--material".into(), "pom_500p".into()]);
    assert_eq!(s.mold.material_id, "pom_500p");
    assert_ne!(s.tco_cache.active_unit_tco_cny, old);
    assert_eq!(
        s.graph.as_ref().unwrap().parts[0].decision_state,
        DecisionState::Exploring
    );
    s.graph.as_mut().unwrap().parts[0].decision_state = DecisionState::Committed;
    s.load_cli(&["studio".into(), "--material".into(), "pom_500p".into()]);
    assert_eq!(
        s.graph.as_ref().unwrap().parts[0].decision_state,
        DecisionState::Committed
    );
    let new = if s.cooling_layout() == "conformal" {
        "straight"
    } else {
        "conformal"
    };
    s.load_cli(&["studio".into(), "--cooling".into(), new.into()]);
    assert_eq!(s.cooling_layout(), new);
    assert_eq!(
        s.graph.as_ref().unwrap().parts[0].decision_state,
        DecisionState::Exploring
    );
}

#[test]
fn review_routes_reject_oversize_pool_and_lock_bypasses_before_mutation() {
    let path = fixture("review-oversize", [300., 25., 8.], None);
    let mut s = StudioState::new();
    s.load_cad_path(&path).unwrap();
    let id = s.graph.as_ref().unwrap().parts[0].part_id.clone();
    s.select_part(&id);
    let before = s.engineering_fingerprint();
    let n = s.undo_stack.len();
    assert!(!s.process_availability().allows(AdaptProcess::Fdm));
    assert!(s.open_part_process(&id, Some(AdaptProcess::Fdm)));
    assert_eq!(s.selected_part_id, id);
    s.commit_active_node();
    assert!(!s.reviewing_prints());
    assert_eq!(s.engineering_fingerprint(), before);
    s.run_ai_prompt("set process to fdm");
    assert!(s.proposal_text().is_none());
    assert!(s.chat.last().unwrap().text.contains("超出设备"));
    s.resolve_prompt(true);
    assert_eq!(s.engineering_fingerprint(), before);
    assert_eq!(s.undo_stack.len(), n);
    s.apply_global_strategy(GlobalStrategy::ZeroMold);
    let p = s.active_part().unwrap();
    assert!(matches!(
        p.assigned_process,
        ProcessKind::Cnc | ProcessKind::SlsMjf
    ));
    assert_eq!(
        s.tco_cache.active_unit_tco_cny,
        s.tco_cache.zero_mold_tco_at_batch
    );
    let preferred = p.assigned_process;
    s.advisor_goal.locked_part_ids.push(id.clone());
    let other = if preferred == ProcessKind::Cnc {
        ProcessKind::SlsMjf
    } else {
        ProcessKind::Cnc
    };
    assert!(s
        .assign(&id, other, DecisionState::Exploring, false)
        .is_none());
    s.advisor_goal.locked_part_ids.clear();
    s.brief.draft_pool = Some(vec![ProcessKind::Sla]);
    s.confirm_intent("", "", "2", "200", "1000", "0")
        .unwrap_err();
    s.confirm_intent("", "0.05", "2", "200", "1000", "0")
        .unwrap();
    let before = s.engineering_fingerprint();
    let n = s.undo_stack.len();
    assert_eq!(s.tco_cache.available, [false; 3]);
    assert!(s.open_part_process(&id, None));
    assert_eq!(s.selected_part_id, id);
    assert!(!s.process_availability().allows(s.adapt_process));
    s.commit_active_node();
    assert!(!s.reviewing_prints() && !s.adapting());
    assert!(s.review_prints(None).is_err());
    s.run_ai_prompt("set process to cnc");
    assert!(s.proposal_text().is_none());
    for k in [
        GlobalStrategy::ZeroMold,
        GlobalStrategy::HybridOptimal,
        GlobalStrategy::AllSteel,
    ] {
        s.apply_global_strategy(k);
        assert_eq!(s.engineering_fingerprint(), before);
        assert_eq!(s.undo_stack.len(), n);
    }
}

#[test]
fn sourcing_small_custom_part_issues_real_fdm_then_purchase_requires_explicit_spec() {
    let path = fixture("review-insert", [8.; 3], None);
    let mut s = StudioState::new();
    s.load_cad_path(&path).unwrap();
    wait_for(&mut s, |s| s.engine_ready());
    let p = s.active_part().unwrap();
    assert!(p.metrics.is_tiny_hardware && !p.is_purchased());
    assert_eq!(p.assigned_process, ProcessKind::Fdm);
    assert!(s.process_availability().allows(AdaptProcess::Fdm));
    let local = p.part_id.clone();
    let id = s.workspace.part_map[&local].clone();
    s.set_fea_load_kg(0.05);
    s.commit_all_parts_for_release();
    wait_for(&mut s, |s| !s.reviewing_prints());
    assert!(s.print_proofs.contains_key(&local), "{}", s.status_toast);
    s.export_atomic_units();
    wait_for(&mut s, |s| !s.exporting_in_progress);
    let d = s
        .last_delivery
        .as_ref()
        .unwrap_or_else(|| panic!("{}", s.status_toast));
    let m: Value = serde_json::from_slice(&fs::read(&d.manifest_path).unwrap()).unwrap();
    assert_eq!(m["part_processes"][&id], "fdm");
    assert!(m["files"]
        .as_array()
        .unwrap()
        .iter()
        .any(|v| v["format"] == "GCODE"));
    let report: Value = serde_json::from_slice(
        &fs::read(d.out_dir.join("07_assembly/member_static_load.json")).unwrap(),
    )
    .unwrap();
    assert_eq!(report["members"][&id]["process"], "fdm");
    let old = s.engineering_fingerprint();
    assert!(s.choose_sourcing(Some(" ")).is_err());
    assert!(s.choose_sourcing(Some("=invalid")).is_err());
    assert_eq!(old, s.engineering_fingerprint());
    s.choose_sourcing(Some("Fixture spacer 8x8x8, POM"))
        .unwrap();
    assert!(s.active_part().unwrap().is_purchased());
    assert!(!s.print_proofs.contains_key(&local));
    assert_ne!(s.engineering_fingerprint(), old);
    assert!(s.undo_engineering_change());
    assert_eq!(old, s.engineering_fingerprint());
    assert!(s.redo_engineering_change());
    let dir = s.save_project_as().unwrap();
    wait_for(&mut s, |s| !s.saving());
    s.close_active_project();
    s.open_project_dir(&dir).unwrap();
    wait_for(&mut s, |s| s.engine_ready());
    assert_eq!(s.purchase_spec(&local), "Fixture spacer 8x8x8, POM");
    assert!(s.active_part().unwrap().is_purchased());
    s.export_atomic_units();
    wait_for(&mut s, |s| !s.exporting_in_progress);
    let d = s
        .last_delivery
        .as_ref()
        .unwrap_or_else(|| panic!("{}", s.status_toast));
    let m: Value = serde_json::from_slice(&fs::read(&d.manifest_path).unwrap()).unwrap();
    assert_eq!(m["release_gates"][0]["passed"], true);
    assert!(fs::read_to_string(d.bom_csv_path.as_ref().unwrap())
        .unwrap()
        .contains("Fixture spacer 8x8x8, POM"));
    assert_eq!(m["part_processes"][&id], "standard_hardware");
    s.choose_sourcing(None).unwrap();
    assert!(!s.active_part().unwrap().is_purchased());
    assert_eq!(s.purchase_spec(&local), "");
}

#[test]
fn sourcing_candidates_stay_pending_and_role_changes_do_not_leak_to_siblings() {
    let path = fixture("review-spacers", [8.; 3], Some(23.));
    let mut s = StudioState::new();
    s.load_cad_path(&path).unwrap();
    wait_for(&mut s, |s| s.engine_ready());
    let g = s.graph.as_ref().unwrap();
    assert_eq!(g.parts.len(), 2);
    assert!(g.parts.iter().all(|p| p.is_purchased()));
    let first = g.parts[0].part_id.clone();
    let other = g.parts[1].part_id.clone();
    s.select_part(&first);
    assert!(s.review_prints(None).unwrap_err().contains("采购规格"));
    s.export_atomic_units();
    wait_for(&mut s, |s| !s.exporting_in_progress);
    let d = s
        .last_delivery
        .as_ref()
        .unwrap_or_else(|| panic!("{}", s.status_toast));
    let m: Value = serde_json::from_slice(&fs::read(&d.manifest_path).unwrap()).unwrap();
    assert!(!d.all_validated);
    assert_eq!(m["release_gates"][0]["passed"], false);
    assert_eq!(
        m["release_gates"][0]["missing_purchase_specs"]
            .as_array()
            .unwrap()
            .len(),
        2
    );
    let prior = s.engineering_fingerprint();
    s.choose_sourcing(None).unwrap();
    let g = s.graph.as_ref().unwrap();
    assert_eq!(g.units.len(), 2);
    assert!(!g.part_by_id(&first).unwrap().is_purchased());
    assert!(g.part_by_id(&other).unwrap().is_purchased());
    assert!(s.undo_engineering_change());
    assert_eq!(prior, s.engineering_fingerprint());
    assert_eq!(s.graph.as_ref().unwrap().units.len(), 1);
}

#[test]
fn review_chat_retains_external_and_older_turns_across_window_and_save_conflict() {
    let dir = fixture("chat", [50., 25., 10.], None).with_extension("solidproj");
    fs::create_dir_all(&dir).unwrap();
    fs::write(dir.join("project.json"), "{}").unwrap();
    let mut s = StudioState::new();
    s.active_project_dir = Some(dir.clone());
    s.chat.clear();
    for i in 0..26 {
        s.push_chat(true, format!("user{i}"));
    }
    assert_eq!(s.chat.len(), 24);
    let lock = solid_domain::storage::lock_project(&dir).unwrap();
    s.push_chat(true, "deferred".into());
    assert!(s.status_toast.contains("未保存"));
    drop(lock);
    let other = solid_domain::ChatHistoryTurn {
        turn_id: 0,
        role: "system".into(),
        content: "external".into(),
        timestamp_unix: 20,
    };
    solid_domain::chat::append(&dir, &[other]).unwrap();
    s.push_chat(true, "after".into());
    let turns = solid_domain::chat::read(&dir).unwrap();
    assert_eq!(turns.len(), 29);
    assert_eq!(turns[0].content, "user0");
    assert_eq!(turns[26].role, "system");
    assert_eq!(turns[27].content, "deferred");
    assert_eq!(turns[28].content, "after");
    assert_eq!(fs::read_to_string(dir.join("project.json")).unwrap(), "{}");
    s.close_active_project();
    assert_eq!(solid_domain::chat::read(&dir).unwrap().len(), 29);
}
