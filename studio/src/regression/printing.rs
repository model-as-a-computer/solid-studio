use super::*;

fn export_fdm(s: &mut StudioState) -> Value {
    s.commit_all_parts_for_release();
    s.export_atomic_units();
    wait_for(s, |s| !s.exporting_in_progress);
    let d = s
        .last_delivery
        .as_ref()
        .unwrap_or_else(|| panic!("{}", s.status_toast));
    let m: Value = serde_json::from_slice(&fs::read(&d.manifest_path).unwrap()).unwrap();
    assert!(
        s.can_release_production_pack().0,
        "{:?} {:?}",
        m["release_gates"],
        m["files"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|f| f["validated"] != true)
            .map(|f| f["validation_note"].clone())
            .collect::<Vec<_>>()
    );
    m
}

#[test]
fn fdm_variant_preview_archive_and_queue_agree_and_tampering_closes_release() {
    let path = fixture("fine", [30., 20., 2.], None);
    let mut s = StudioState::new();
    s.load_cad_path(&path).unwrap();
    // A thin plate is a light-load part. The high-load case is checked separately.
    s.fea_load_kg = 0.1;
    let id = s.selected_part_id.clone();
    s.assign(&id, ProcessKind::Fdm, DecisionState::Exploring, true)
        .unwrap();
    s.enter_adapt_process(AdaptProcess::Fdm, Some(&id));
    s.select_fdm_variant(FdmVariant::FastDraftPla);
    s.set_fdm_nozzle(0.6);
    s.wait_for_pending_fab_jobs();
    let quick = s.active_slice_summary.clone().unwrap();
    assert_eq!(quick.nozzle_mm, 0.6);
    assert_eq!(quick.layer_height_mm, 0.28);
    assert_eq!(quick.infill_pattern, "grid");
    wait_for(&mut s, |s| s.preset_result(FdmVariant::FineDetail).is_some());
    let estimate = s
        .preset_result(FdmVariant::FineDetail)
        .unwrap()
        .as_ref()
        .unwrap()
        .clone();
    assert_eq!(estimate.nozzle_mm, 0.6);
    assert_eq!(estimate.layer_height_mm, 0.16);
    assert!(s.preset_matches(FdmVariant::FastDraftPla));
    assert!(!s.preset_matches(FdmVariant::FineDetail));
    let price = estimate.usage().unit_cny(0., s.batch_qty);
    assert!(s
        .preset_label(FdmVariant::FineDetail)
        .contains(&format!("¥{price:.2}")));
    let generation = s.slice_gen;
    s.select_fdm_variant(FdmVariant::FineDetail);
    assert_eq!(s.slice_gen, generation, "already measured preset ran the planner again");
    assert!(s.current_fdm_slice());
    s.wait_for_pending_fab_jobs();
    let preview = s.active_slice_summary.clone().unwrap();
    assert_eq!(preview.beads_sha256, estimate.beads_sha256);
    assert_eq!(preview.print_time_min, estimate.print_time_min);
    assert_eq!(preview.material_cost_cny, estimate.material_cost_cny);
    assert_eq!(preview.nozzle_mm, 0.6);
    assert_eq!(preview.layer_height_mm, 0.16);
    assert!(preview.layer_count > quick.layer_count);
    assert_ne!(preview.beads_path, quick.beads_path);
    let m = export_fdm(&mut s);
    delivery::challenge_issuer(&s, &m);
    assert_eq!(
        s.active_part()
            .unwrap()
            .price_at(ProcessKind::Fdm, s.batch_qty as f64, false)
            .0,
        price
    );
    let key = &s.workspace.part_map[&id];
    assert_eq!(
        m["inputs"]["settings"]["quotes"][key]["fdm"][0],
        estimate.usage().base_cny(0.)
    );
    assert_eq!(m["inputs"]["fdm"]["filament"], "PLA+");
    assert_eq!(m["inputs"]["fdm"]["wall_loops"], 3);
    let published = m["files"]
        .as_array()
        .unwrap()
        .iter()
        .find(|f| f["format"] == "SBD1")
        .unwrap();
    let d = s.last_delivery.clone().unwrap();
    let path = d.out_dir.join(published["relative_path"].as_str().unwrap());
    let (pack, digest) = d.archive.as_ref().unwrap();
    assert_eq!(crate::cad_loader::file_digest(pack).unwrap(), *digest);
    let mut zip = zip::ZipArchive::new(fs::File::open(pack).unwrap()).unwrap();
    assert_eq!(zip.len(), d.total_files + 1);
    assert_eq!(
        serde_json::from_reader::<_, Value>(zip.by_name("manifest.json").unwrap()).unwrap(),
        m
    );
    assert_eq!(
        BeadsFile::load_file(&path).unwrap().layer_count,
        preview.layer_count
    );
    assert_eq!(
        crate::cad_loader::file_digest(&preview.beads_path).unwrap(),
        published["sha256"]
    );
    s.dispatch_to_printer_queue().unwrap();
    wait_for(&mut s, |s| s.printer_job.status != "pending");
    assert_eq!(s.printer_job.status, "queued", "{}", s.printer_dispatch_ack);
    assert_eq!(s.printer_job.layer_count, preview.layer_count);
    let external = solid_fab::printer_link::entry_counts();
    assert!(s.virtual_detail().is_empty());
    assert!(!s.printer_job.active);
    s.start_virtual().unwrap();
    assert!(s.start_virtual().is_err());
    assert!(s.dispatch_to_printer_queue().is_err());
    s.set_printer_profile(PrinterProfile::FormlabsForm4);
    s.export_atomic_units();
    assert_eq!(s.printer_profile, PrinterProfile::BambuX1C);
    assert!(!s.exporting_in_progress);
    assert!(s.printer_job.active);
    wait_for(&mut s, |s| {
        matches!(s.printer_job.status.as_str(), "running" | "rejected")
    });
    assert_eq!(s.printer_job.status, "running", "{}", s.printer_dispatch_ack);
    assert!(s.virtual_detail().contains("AMS 1 · PLA+"));
    s.control_virtual("pause").unwrap();
    wait_for(&mut s, |s| s.printer_job.status == "paused");
    let (shown, layer) = s.virtual_layer().expect("published SBD1");
    assert!(layer > 0 && layer <= preview.layer_count);
    assert_eq!(shown.to_bytes(), fs::read(&path).unwrap());
    s.set_ship_view_mode(ShipViewMode::AssemblyGuide);
    assert!(s.virtual_layer().is_none());
    s.view_virtual_layer(true);
    assert_eq!(s.virtual_layer().unwrap().1, layer);
    let held = s.printer_job.progress_pct;
    assert!(s.control_virtual("pause").is_err());
    assert!(s.control_virtual("finish").is_err());
    assert_eq!(s.printer_job.progress_pct, held);
    s.control_virtual("resume").unwrap();
    wait_for(&mut s, |s| s.printer_job.status == "running");
    s.control_virtual("stop").unwrap();
    wait_for(&mut s, |s| s.printer_job.status == "cancelled");
    assert!(s.printer_job.progress_pct < 100.);
    assert!(!s.virtual_layer_available());
    assert!(!s.printer_job.active);
    s.start_virtual().unwrap();
    wait_for(&mut s, |s| s.printer_job.status == "running");
    s.control_virtual("finish").unwrap();
    wait_for(&mut s, |s| !s.printer_job.active);
    assert_eq!(s.printer_job.status, "finished", "{}", s.printer_dispatch_ack);
    assert_eq!(s.printer_job.progress_pct, 100.);
    assert_eq!(s.virtual_layer().unwrap().1, preview.layer_count);
    assert_eq!(external, solid_fab::printer_link::entry_counts());
    // Tamper with an unrelated member. A valid G-code file is insufficient.
    fs::write(&path, b"damaged").unwrap();
    let _ = s.dispatch_to_printer_queue();
    wait_for(&mut s, |s| s.printer_job.status != "pending");
    assert_eq!(s.printer_job.status, "rejected");
    assert!(!s.can_release_production_pack().0);
    assert!(s.last_delivery.is_none());
}

#[test]
fn print_request_remains_bound_to_selected_member_even_with_one_gcode_file() {
    let dir = std::env::temp_dir().join(format!("studio-clip-job-{}", std::process::id()));
    fs::create_dir_all(&dir).unwrap();
    let model = dir.join("clip.urdf");
    fs::write(&model, r#"<robot name="Clip and spacer">
        <link name="Spacer"><visual><geometry><box size="0.020 0.026 0.010"/></geometry></visual></link>
        <link name="..Clip.Alpha!"><visual><geometry><box size="0.020 0.018 0.008"/></geometry></visual></link>
        <joint name="left" type="fixed">
          <parent link="Spacer"/><child link="..Clip.Alpha!"/><origin xyz="-0.02022 0 0"/>
        </joint>
    </robot>"#).unwrap();
    let mut s = StudioState::new();
    s.load_cad_path(&model).unwrap();
    wait_for(&mut s, |s| s.engine_ready());
    s.fea_load_kg = 0.05;
    s.batch_qty = 50;
    let parts = &s.graph.as_ref().unwrap().parts;
    let spacer = parts[0].part_id.clone();
    let clip = parts[1].part_id.clone();
    s.enter_adapt_process(AdaptProcess::Cnc, Some(&spacer));
    s.commit_active_node();
    s.wait_for_pending_fab_jobs();
    s.select_part(&clip);
    s.enter_adapt_process(AdaptProcess::Fdm, Some(&clip));
    s.wait_for_pending_fab_jobs();
    s.commit_active_node();
    s.wait_for_pending_fab_jobs();
    s.enter_ship_stage();
    s.export_atomic_units();
    assert!(s.exporting_in_progress, "{}", s.status_toast);
    s.dispatch_to_printer_queue().unwrap();
    s.select_part(&spacer);
    s.wait_for_pending_fab_jobs();
    let (approved, why) = s.can_release_production_pack();
    assert!(approved, "{why}");
    assert_eq!(s.printer_job.status, "rejected", "{}", s.printer_dispatch_ack);
    assert!(s.printer_dispatch_ack.contains("已取消"));
    assert!(s.dispatch_to_printer_queue().is_err());
    assert!(s.printer_dispatch_ack.contains("选中"));
    assert!(s.can_release_production_pack().0);
    s.select_part(&clip);
    s.dispatch_to_printer_queue().unwrap();
    s.wait_for_pending_fab_jobs();
    assert_eq!(s.printer_job.status, "queued", "{}", s.printer_dispatch_ack);
    assert_eq!(s.printer_job.layer_count, 40);
    assert_eq!(s.printer_job.file_label, "clip_alpha.gcode");
}

#[test]
fn print_confirmations_reject_a_failing_peer_without_mutating_the_group() {
    let path = component_boxes(
        "oversize-unit",
        vec![(0., [200., 12., 4.]), (225., [270., 12., 4.])],
    );
    let mut s = StudioState::new();
    s.load_cad_path(&path).unwrap();
    let g = s.graph.as_ref().unwrap();
    assert!(g.units.len() == 1 && !g.units[0].locked_indivisible);
    s.enter_adapt_process(AdaptProcess::Fdm, None);
    s.toggle_active_unit_lock();
    let g = s.graph.as_ref().unwrap();
    assert!(g.units[0].locked_indivisible);
    let id = g
        .parts
        .iter()
        .find(|p| p.metrics.bbox_size_mm[0] < 210.)
        .unwrap()
        .part_id
        .clone();
    let oversize = g
        .parts
        .iter()
        .find(|p| p.metrics.bbox_size_mm[0] > 260.)
        .unwrap()
        .part_id
        .clone();
    for process in [AdaptProcess::Fdm, AdaptProcess::Sla] {
        s.enter_adapt_process(process, Some(&id));
        s.set_adapt_scope(AdaptScopeMode::SinglePart);
        if process == AdaptProcess::Sla {
            s.set_sla_variant(SlaVariant::Flat0Solid);
            wait_for(&mut s, |s| !s.sla_slicing_in_progress);
            assert!(s.active_sla_stack.is_some(), "{}", s.status_toast);
        } else {
            s.wait_for_pending_fab_jobs();
            assert!(s.current_fdm_slice(), "{}", s.status_toast);
        }
        let before = s.engineering_fingerprint();
        let history = s.undo_stack.len();
        assert!(!s.process_availability().allows(process));
        assert!(!s.process_review_enabled());
        s.commit_active_node();
        assert!(!s.reviewing_prints(), "a disabled button started a review");
        assert_eq!(s.engineering_fingerprint(), before);
        assert_eq!(s.undo_stack.len(), history);
        // Direct review and assignment must also fail before scheduling a slice.
        let error = s.review_prints(Some((&id, process.to_process_kind(), false))).unwrap_err();
        assert!(error.contains(&oversize), "{error}");
        assert!(!s.reviewing_prints());
        assert!(s.assign(&id, process.to_process_kind(), DecisionState::Exploring, true).is_none());
        assert_eq!(s.engineering_fingerprint(), before);
        assert_eq!(s.undo_stack.len(), history);
        assert!(s.print_proofs.is_empty());
        assert!(s.receipts.iter().any(|r| r.contains(&oversize)), "{:?}", s.receipts);
        // Simulate reopening an invalid assignment persisted by an older build.
        for p in &mut s.graph.as_mut().unwrap().parts {
            p.assigned_process = process.to_process_kind();
            p.decision_state = DecisionState::Exploring;
        }
        let before = s.engineering_fingerprint();
        s.commit_all_parts_for_release();
        wait_for(&mut s, |s| !s.reviewing_prints());
        assert_eq!(s.engineering_fingerprint(), before);
        assert!(s
            .graph
            .as_ref()
            .unwrap()
            .parts
            .iter()
            .all(|p| p.decision_state == DecisionState::Exploring));
    }
}

#[test]
fn print_confirmations_bind_group_settings_persist_and_reject_a_late_result() {
    let source = fixture("print-unit", [32., 20., 4.], Some(100.));
    let path = source.with_file_name(format!("print_group_{}.stl", std::process::id()));
    fs::rename(&source, &path).unwrap();
    let mut s = StudioState::new();
    let dir = s.create_new_project_from_source(Some(&path)).unwrap();
    wait_for(&mut s, |s| {
        s.engine_ready() && s.active_project_dir.is_some() && !s.saving()
    });
    let id = s.selected_part_id.clone();
    s.enter_adapt_process(AdaptProcess::Fdm, Some(&id));
    s.toggle_active_unit_lock();
    assert!(s.active_unit().unwrap().locked_indivisible);
    s.set_adapt_scope(AdaptScopeMode::SinglePart);
    s.wait_for_pending_fab_jobs();
    s.commit_active_node();
    assert!(s.reviewing_prints());
    s.set_fdm_nozzle(0.6);
    wait_for(&mut s, |s| !s.reviewing_prints());
    assert!(s.print_proofs.is_empty());
    s.wait_for_pending_fab_jobs();
    s.commit_active_node();
    wait_for(&mut s, |s| !s.reviewing_prints());
    let confirmed = s.engineering_fingerprint();
    assert_eq!(s.print_proofs.len(), 2);
    assert!(s
        .graph
        .as_ref()
        .unwrap()
        .parts
        .iter()
        .all(|p| p.decision_state == DecisionState::Committed));
    for change in 0..6 {
        match change {
            0 => s.toggle_fdm_support(),
            1 => s.set_fdm_nozzle(0.4),
            2 => s.set_fdm_filament(FdmFilament::PlaPlus),
            3 => s.reslice_active_node(20., "grid"),
            4 => s.select_fdm_variant(FdmVariant::FineDetail),
            _ => s.set_printer_profile(PrinterProfile::FormlabsForm4),
        }
        assert!(s.print_proofs.is_empty());
        assert!(s
            .graph
            .as_ref()
            .unwrap()
            .parts
            .iter()
            .all(|p| p.decision_state == DecisionState::Exploring));
        assert!(s.undo_engineering_change());
        assert_eq!(s.engineering_fingerprint(), confirmed);
    }
    s.save_snapshot("verified group").unwrap();
    wait_for(&mut s, |s| !s.saving());
    s.request_close_or_switch(PendingCloseAction::CloseToHub);
    s.open_project_dir(&dir).unwrap();
    wait_for(&mut s, |s| s.engine_ready());
    assert_eq!(s.engineering_fingerprint(), confirmed);
    assert_eq!(s.print_proofs.len(), 2);
    s.cancel_in_flight_slice();
    s.active_slice_summary = None;
    s.slice_cache.clear();
    s.export_atomic_units();
    wait_for(&mut s, |s| !s.exporting_in_progress);
    let d = s
        .last_delivery
        .as_ref()
        .unwrap_or_else(|| panic!("{}", s.status_toast));
    let m: Value = serde_json::from_slice(&fs::read(&d.manifest_path).unwrap()).unwrap();
    let proof = m["inputs"]["settings"]["fdm_previews"].as_object().unwrap();
    assert_eq!(proof.len(), 2);
    assert_eq!(m["release_gates"][4]["preview_conflicts"], serde_json::json!([]));
    for (id, p) in proof {
        let path = d.out_dir.join(format!("02_fdm/{id}.sbd"));
        assert_eq!(p["sha256"], crate::cad_loader::file_digest(&path).unwrap());
    }
    s.print_proofs.clear();
    s.export_atomic_units();
    wait_for(&mut s, |s| !s.exporting_in_progress);
    let d = s
        .last_delivery
        .as_ref()
        .unwrap_or_else(|| panic!("{}", s.status_toast));
    assert!(d.archive.is_none());
    let m: Value = serde_json::from_slice(&fs::read(&d.manifest_path).unwrap()).unwrap();
    assert_eq!(
        m["release_gates"][4]["preview_conflicts"]
            .as_array()
            .unwrap()
            .len(),
        2
    );
}

#[test]
fn same_basename_new_geometry_without_preview_uses_the_new_height() {
    let mut s = StudioState::new();
    let mut last = None;
    for (name, size, layers) in [("rev1", [30., 20., 2.], 10), ("rev2", [18., 44., 18.], 90)] {
        s.load_cad_path(&fixture(name, size, None)).unwrap();
        s.fea_load_kg = 0.1;
        let id = s.selected_part_id.clone();
        s.assign(&id, ProcessKind::Fdm, DecisionState::Exploring, true)
            .unwrap();
        let m = export_fdm(&mut s);
        let published = m["files"]
            .as_array()
            .unwrap()
            .iter()
            .find(|f| f["format"] == "SBD1")
            .unwrap();
        let d = s.last_delivery.as_ref().unwrap();
        let path = d.out_dir.join(published["relative_path"].as_str().unwrap());
        let bytes = fs::read(&path).unwrap();
        assert_eq!(BeadsFile::from_bytes(&bytes).unwrap().layer_count, layers);
        if let Some((p, old)) = last {
            assert_ne!(path, p);
            assert_eq!(fs::read(p).unwrap(), old);
        }
        last = Some((path, bytes));
    }
}

#[test]
fn fdm_orientation_changes_both_preview_and_archive_and_unsafe_members_block_release() {
    for dims in [[36., 16., 6.], [16., 36., 6.]] {
        let mut s = StudioState::new();
        let path = fixture("fdm-vertical", dims, None);
        s.load_cad_path(&path).unwrap();
        let id = s.selected_part_id.clone();
        s.assign(&id, ProcessKind::Fdm, DecisionState::Exploring, true)
            .unwrap();
        s.enter_adapt_process(AdaptProcess::Fdm, Some(&id));
        s.wait_for_pending_fab_jobs();
        let first = s.active_slice_summary.clone().unwrap();
        assert_eq!(first.layer_count, 30);
        s.enter_adapt_sub_tab(AdaptSubTab::WallSizing);
        s.cycle_case(2);
        assert!(s.active_beads.is_none());
        s.enter_adapt_process(AdaptProcess::Fdm, Some(&id));
        s.wait_for_pending_fab_jobs();
        let next = s.active_slice_summary.clone().unwrap();
        assert_eq!(next.layer_count, 180);
        assert_ne!(first.beads_path, next.beads_path);
        let issued = export_fdm(&mut s);
        let index = issued["files"].as_array().unwrap();
        let stream = index.iter().find(|f| f["format"] == "SBD1").unwrap();
        assert_eq!(
            crate::cad_loader::file_digest(&next.beads_path).unwrap(),
            stream["sha256"]
        );
        let proof = s
            .last_delivery
            .as_ref()
            .unwrap()
            .out_dir
            .join("07_assembly/member_static_load.json");
        let v: Value = serde_json::from_slice(&fs::read(&proof).unwrap()).unwrap();
        assert_eq!(v["passed"], true);
        assert_eq!(
            v["mechanical_by_part"][&s.workspace.part_map[&id]]["boundary"]["fdm_orientation_deg"],
            90
        );
        assert_eq!(v["revision"], issued["revision"]);
        s.wall_limits("20", "8", "0.1").unwrap();
        assert_ne!(s.active_part().unwrap().decision_state, DecisionState::Committed);
        // Reconfirm the new inputs to isolate structural failure from pending approval.
        s.commit_all_parts_for_release();
        wait_for(&mut s, |s| !s.reviewing_prints());
        assert_eq!(s.active_part().unwrap().decision_state, DecisionState::Committed);
        s.export_atomic_units();
        wait_for(&mut s, |s| !s.exporting_in_progress);
        let d = s
            .last_delivery
            .as_ref()
            .unwrap_or_else(|| panic!("{}", s.status_toast));
        let m: Value = serde_json::from_slice(&fs::read(&d.manifest_path).unwrap()).unwrap();
        assert!(d.archive.is_none());
        assert_eq!(m["release_gates"][4]["structural_passed"], false);
        assert_eq!(
            m["release_gates"][4]["structural_risks"][0],
            s.workspace.part_map[&id]
        );
        assert_eq!(m["pending_parts"], 0);
        assert!(!s.can_release_production_pack().0);
        assert_eq!(
            serde_json::from_slice::<Value>(&fs::read(proof).unwrap()).unwrap(),
            v
        );
    }
}

#[test]
fn subsystem_issue_checks_only_selected_parts_and_never_releases_parent() {
    use subsystems::Action;
    let dir = std::env::temp_dir().join(format!("studio-subsystem-{}", std::process::id()));
    fs::create_dir_all(&dir).unwrap();
    let path = dir.join("arm.urdf");
    fs::write(&path, r#"<robot name="Arm">
        <link name="Wrist"><visual><geometry><box size="0.030 0.020 0.002"/></geometry></visual></link>
        <link name="Excluded"><visual><geometry><box size="0.020 0.018 0.008"/></geometry></visual></link>
        <joint name="left" type="fixed">
          <parent link="Wrist"/><child link="Excluded"/><origin xyz="0.05 0 0"/>
        </joint>
    </robot>"#).unwrap();
    let mut s = StudioState::new();
    s.load_cad_path(&path).unwrap();
    wait_for(&mut s, |s| s.engine_ready());
    s.fea_load_kg = 0.1;
    let id = s.graph.as_ref().unwrap().parts[0].part_id.clone();
    s.assign(&id, ProcessKind::Fdm, DecisionState::Exploring, true).unwrap();
    s.enter_adapt_process(AdaptProcess::Fdm, Some(&id));
    s.wait_for_pending_fab_jobs();
    s.sub_editor.selected.insert(id);
    s.subsystem_action(Action::Move, "Arm/Wrist").unwrap();
    s.subsystem_action(Action::Factory, "").unwrap();
    s.batch_qty += 1;
    wait_for(&mut s, |s| !s.exporting_in_progress);
    assert!(s.sub_editor.message.contains("已更改"), "{}", s.sub_editor.message);
    s.batch_qty -= 1;
    s.subsystem_action(Action::Factory, "").unwrap();
    wait_for(&mut s, |s| !s.exporting_in_progress);
    let draft = &s.sub_editor.message;
    assert!(draft.contains("草稿") && draft.ends_with("manifest.json"), "{draft}");
    let manifest = PathBuf::from(draft.rsplit_once(" · ").unwrap().1);
    assert!(manifest.is_file());
    assert!(!fs::read_dir(manifest.parent().unwrap().parent().unwrap()).unwrap()
        .any(|entry| entry.unwrap().path().extension().is_some_and(|e| e == "zip")));
    s.commit_active_node();
    s.wait_for_pending_fab_jobs();
    let parent = s.engineering_fingerprint();
    s.subsystem_action(Action::Factory, "").unwrap();
    s.sub_editor.selected.clear();
    wait_for(&mut s, |s| !s.exporting_in_progress);
    let result = &s.sub_editor.message;
    assert!(result.ends_with(".zip"), "{result}");
    let archive = result.rsplit_once(" · ").unwrap().1;
    let mut z = zip::ZipArchive::new(fs::File::open(archive).unwrap()).unwrap();
    let name = z.file_names().find(|n| n.ends_with("manifest.json")).unwrap().to_owned();
    let m: Value = serde_json::from_reader(z.by_name(&name).unwrap()).unwrap();
    assert_eq!(m["part_processes"].as_object().unwrap().len(), 1);
    assert_eq!(m["all_validated"], true);
    assert_ne!(m["revision"], parent);
    assert_eq!(m["inputs"]["settings"]["parts_only_subsystem"]["parent_revision"], parent);
    assert!(!m.to_string().contains("Excluded"));
    assert!(!z.file_names().any(|n| n.ends_with(".urdf")));
    assert!(z.file_names().any(|n| n.ends_with(".gcode.3mf")));
    assert!(s.last_delivery.is_none() && !s.can_release_production_pack().0);
}

#[test]
#[ignore = "requires isolated RP1 URDF"]
fn subsystem_rp1_repaired_roll_issues_without_unrelated_invalid_parts() {
    assert!(std::env::var_os("SOLID_ISOLATED_WORKSPACE").is_some());
    let mut s = StudioState::new();
    s.load_cad_path(&PathBuf::from(std::env::var_os("SOLID_REPAIR_URDF").unwrap())).unwrap();
    wait_for(&mut s, |s| s.engine_ready());
    let id = "left_wrist_roll_link".to_string();
    s.repair_parts_geometry(std::slice::from_ref(&id), solid_geometry::repair::RepairStrategy::Precision).unwrap();
    assert!(s.repaired_meshes.contains_key(&id));
    s.sub_editor.selected.insert(id);
    s.issue_subsystem().unwrap();
    wait_for(&mut s, |s| !s.exporting_in_progress);
    let msg = &s.sub_editor.message;
    assert!(msg.contains("草稿") && msg.ends_with("manifest.json"), "{msg}");
    let m: Value = serde_json::from_slice(&fs::read(msg.rsplit_once(" · ").unwrap().1).unwrap()).unwrap();
    assert_eq!(m["part_processes"].as_object().unwrap().len(), 1);
    assert_eq!(m["inspection_only"], false);
    assert_eq!(m["inputs"]["settings"]["precision_repairs"].as_object().unwrap().len(), 1);
}
