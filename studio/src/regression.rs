//! Acceptance controls crossing the desktop, workspace, real MCP and archive boundary.
use super::tests::wait_for;
use super::*;
use serde_json::{json, Value};
use solid_geometry::Region;
use std::fs;

fn fixture(name: &str, size: [f32; 3], second_x: Option<f32>) -> PathBuf {
    let mut members = vec![(0., size)];
    if let Some(x) = second_x {
        members.push((x, size));
    }
    component_boxes(name, members)
}

fn component_boxes(name: &str, members: Vec<(f32, [f32; 3])>) -> PathBuf {
    let path = std::env::temp_dir()
        .join(format!("studio-{}-{}", std::process::id(), name))
        .join("part.stl");
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    let mut bytes = vec![0; 80];
    bytes.extend((members.len() as u32 * 12).to_le_bytes());
    for (x, size) in members {
        for quad in [
            [0, 2, 3, 1],
            [4, 5, 7, 6],
            [0, 1, 5, 4],
            [1, 3, 7, 5],
            [3, 2, 6, 7],
            [2, 0, 4, 6],
        ] {
            for tri in [[0, 1, 2], [0, 2, 3]] {
                bytes.extend([0u8; 12]);
                for j in tri {
                    for a in 0..3 {
                        let v = (if a == 0 { x } else { 0. })
                            + if quad[j] & (1 << a) != 0 { size[a] } else { 0. };
                        bytes.extend(v.to_le_bytes());
                    }
                }
                bytes.extend([0u8; 2]);
            }
        }
    }
    fs::write(&path, bytes).unwrap();
    path
}

#[test]
fn preliminary_prices_and_roles_depend_on_geometry_and_quantity_only() {
    let dir = fixture("neutral", [58., 32., 12.], None);
    let root = dir.parent().unwrap();
    for batch in [1, 199, 200, 1000, 5000] {
        let mut first = None;
        for stem in [
            "plain", "gear", "bracket", "camera", "housing", "valve", "bearing", "bolt",
        ] {
            let path = root.join(format!("{stem}.stl"));
            fs::copy(&dir, &path).unwrap();
            let graph = crate::cad_loader::load_assembly_scaled(&path, batch, 1.).unwrap();
            let eng = solid_ingest::assembly::load_universal_assembly(&path, batch, &root.join("out"), None)
                .unwrap()
                .assembly;
            let part = &graph.parts[0];
            let expected = &eng.parts[0];
            assert_eq!(
                part.assigned_process.wire_key(),
                expected.assigned_process.as_str()
            );
            assert_eq!(part.metrics.is_outer_cover, expected.metrics.is_outer_cover);
            for q in &part.options {
                let price = expected
                    .options
                    .iter()
                    .find(|r| r.process.as_str() == q.process.wire_key())
                    .unwrap();
                assert_eq!(
                    part.price_at(q.process, batch as f64, false),
                    (price.unit_cost_cny, price.tooling_cost_cny)
                );
            }
            let result = (
                part.assigned_process,
                part.metrics.clone(),
                part.peel_vector_mm,
                part.options.clone(),
            );
            assert_eq!(first.get_or_insert_with(|| result.clone()), &result);
        }
    }
}

#[test]
fn face_edits_and_frozen_interfaces_round_trip() {
    let src = fixture("edit", [58., 32., 12.], None);
    let mut s = StudioState::new();
    let dir = s.create_new_project_from_source(Some(&src)).unwrap();
    wait_for(&mut s, |s| {
        s.engine_ready() && s.active_project_dir.is_some() && !s.saving()
    });
    let id = s.selected_part_id.clone();
    s.enter_adapt_sub_tab(AdaptSubTab::DatumLock);
    s.drop_spatial_comment_pin(&id, [100., 100., 80.], None);
    assert!(s.datum_lock.pins.is_empty());
    s.select_brush(Region::Avoid);
    s.drop_spatial_comment_pin(&id, [15., 12., 0.], Some("keep clear"));
    assert!(s.apply_pin_offset("0.4").is_err());
    s.select_brush(Region::Note);
    s.drop_spatial_comment_pin(&id, [12., 9., 12.000003], Some("offset 0.4 mm"));
    let pin = s.datum_lock.pins.last().unwrap();
    assert_eq!(pin.world_pos, [12., 9., 12.]);
    assert_eq!(pin.region.as_ref().unwrap().xyz, pin.world_pos);
    s.apply_pin_offset("0.4").unwrap();
    assert_eq!(s.datum_lock.pins.last().unwrap().offset.as_ref().unwrap().at, [12., 9., 12.]);
    let height = |s: &StudioState| s.active_part().unwrap().metrics.bbox_size_mm[2];
    assert_eq!(height(&s), 12.4);
    assert!(s.undo_engineering_change());
    assert_eq!(height(&s), 12.);
    assert!(s.redo_engineering_change());
    assert_eq!(height(&s), 12.4);
    s.select_brush(Region::Interface);
    s.drop_spatial_comment_pin(&id, [12., 9., 12.4], None);
    let rev = s.engineering_fingerprint();
    assert!(s.apply_pin_offset("-0.25").is_err());
    assert_eq!(s.engineering_fingerprint(), rev);
    s.save_snapshot("pinned").unwrap();
    wait_for(&mut s, |s| !s.saving());
    let pins: Value =
        serde_json::from_slice(&fs::read(dir.join("03_tune/spatial_pins.json")).unwrap()).unwrap();
    assert_eq!(pins["revision"], rev);
    assert_eq!(pins["spatial_pins"][1]["offset"]["before_mm"], 12.);
    assert!(pins["spatial_pins"][1]["face_id"].is_number());
    s.request_close_or_switch(PendingCloseAction::CloseToHub);
    s.open_project_dir(&dir).unwrap();
    wait_for(&mut s, |s| s.engine_ready());
    assert_eq!(rev, s.engineering_fingerprint());
    assert_eq!(height(&s), 12.4);
    assert!(s.apply_pin_offset("+0.1").is_err());
    s.request_datums();
    wait_for(&mut s, |s| !s.engineering_pending("datum_lock_and_offset"));
    assert!(
        s.current_report("datum_lock_and_offset").is_some(),
        "{}",
        s.engineering_error()
    );
    assert!(s.datum_lock.datums.is_empty());
    assert_eq!(s.datum_lock.pins.len(), 3);
    let report = s.current_report("datum_lock_and_offset").unwrap();
    let mut dropped = report.clone();
    dropped["spatial_pins"].as_array_mut().unwrap().pop();
    assert!(s.validate_datums(&dropped).is_err());
    let mut moved = report.clone();
    moved["spatial_pins"][0]["xyz"][2] = serde_json::json!(1200.0);
    assert!(s.validate_datums(&moved).is_err());
    assert!(s
        .active_drawing
        .assembly_steps
        .iter()
        .all(|(a, b)| !a.contains("H7") && !b.contains("H7")));
}

#[test]
fn fit_uses_the_initial_pose_and_independent_bodies() {
    let mut s = StudioState::new();
    for (name, x, expected) in [
        ("one", None, None),
        ("apart", Some(158.), Some(100.)),
        ("overlap", Some(48.), Some(-10.)),
    ] {
        let path = fixture(name, [58., 32., 12.], x);
        s.load_cad_path(&path).unwrap();
        s.enter_adapt_sub_tab(AdaptSubTab::PhysicalFit);
        wait_for(&mut s, |s| {
            s.engine_ready()
                && ![
                    "assembly_verify_deformed_fit",
                    "assembly_monte_carlo_yield",
                    "assembly_simulate_contact_fit",
                ]
                .iter()
                .any(|t| s.engineering_pending(t))
        });
        let f = &s.physical_fit;
        assert_eq!(f.nominal_min, expected, "{}", s.engineering_error());
        assert_eq!(f.pair_count, Some(usize::from(x.is_some())));
        assert_eq!(f.mc_runs, if x.is_some() { 1000 } else { 0 });
        assert!(f.snap_force_n.is_none());
        if let Some(gap) = expected {
            assert_eq!(f.frames, 26);
            assert_eq!(f.sweep_pass, gap >= 0.);
            assert_eq!(f.histogram.iter().map(|b| b.1).sum::<u32>(), 1000);
            let mc = s.current_report("assembly_monte_carlo_yield").unwrap();
            assert_eq!(mc["worst_contributors"][0]["variance_share_pct"], 100.);
            let static_report: solid_domain::AssemblyDeformedFitReport =
                serde_json::from_value(s.current_report("assembly_verify_deformed_fit").unwrap().clone())
                    .unwrap();
            let mut stats: solid_domain::AssemblyMonteCarloYieldReport =
                serde_json::from_value(mc.clone()).unwrap();
            assert!(stats.matches_fit(&static_report));
            assert_eq!(f.failed_samples.iter().sum::<u32>(), 1000);
            stats.worst_contributors[0].expected_mm += 0.1;
            assert!(!stats.matches_fit(&static_report));
            assert_eq!(mc["post_fix_yield_pct"], mc["pre_fix_yield_pct"]);
            let motion = s.current_report("assembly_simulate_contact_fit").unwrap();
            assert_eq!(motion["frames"][0]["min_clearance_mm"], gap);
            if gap < 0. {
                s.trigger_try_sweep();
                assert!(s.step_active_animation());
                assert!(s.physical_fit.scrubbed && !s.physical_fit.try_sweep_active);
                assert_eq!(s.physical_fit.phase_t,0.);
                assert!(s.status_toast.contains("起点检出穿透"));
                s.trigger_try_sweep();
                assert!(s.step_active_animation());
                assert!(s.physical_fit.phase_t>0.);
            }
        }
    }
}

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
fn explicit_stl_units_reach_engine_and_survive_save_as() {
    let path = fixture("source-units", [3., 2., 1.], None);
    let mut s = StudioState::new();
    s.load_cad_path(&path).unwrap();
    assert!(s.graph.is_none() && s.stl_confirmation.is_some());
    s.confirm_stl_units(Some(1.));
    wait_for(&mut s, |s| s.engine_ready());
    assert_eq!(
        s.graph.as_ref().unwrap().parts[0].metrics.bbox_size_mm,
        [3., 2., 1.]
    );
    let original = s.engineering_fingerprint();
    s.load_cad_path(&path).unwrap();
    s.confirm_stl_units(Some(10.));
    wait_for(&mut s, |s| s.engine_ready());
    assert_ne!(s.engineering_fingerprint(), original);
    let scaled = s.engineering_fingerprint();
    let dir = s.save_project_as().unwrap();
    wait_for(&mut s, |s| {
        s.active_project_dir.as_ref() == Some(&dir) && !s.saving()
    });
    s.close_active_project();
    s.open_project_dir(&dir).unwrap();
    assert!(s.stl_confirmation.is_none());
    wait_for(&mut s, |s| s.engine_ready());
    assert_eq!(s.engineering_fingerprint(), scaled);
    assert_eq!(s.workspace.stl_unit_mm, Some(10.));
    assert_eq!(
        s.graph.as_ref().unwrap().parts[0].metrics.bbox_size_mm,
        [30., 20., 10.]
    );
}

#[test]
fn urdf_per_visual_identity_and_reference_change_block_save() {
    let mesh = fixture("robot", [30., 10., 7.], None);
    let src = mesh.with_file_name("robot.urdf");
    fs::write(
        &src,
        r#"<robot name="fixture">
      <link name="fixed"><visual><geometry><box size=".01 .02 .03"/></geometry></visual></link>
      <link name="arm">
        <visual><geometry><mesh filename="part.stl" scale=".001 .001 .001"/></geometry></visual>
        <visual><origin xyz=".12 0 0"/><geometry><box size=".04 .01 .02"/></geometry></visual>
      </link>
      <joint name="j" type="fixed"><parent link="fixed"/><child link="arm"/><origin xyz="6 0 0"/></joint>
    </robot>"#,
    )
    .unwrap();
    let mut s = StudioState::new();
    let dir = s.create_new_project_from_source(Some(&src)).unwrap();
    wait_for(&mut s, |s| {
        s.active_project_dir.is_some() && s.engine_ready() && !s.saving()
    });
    let g = s.graph.as_ref().unwrap();
    assert_eq!(g.parts.len(), 3);
    assert_eq!(g.part_by_id("arm_v1").unwrap().metrics.bbox_min_mm[0], 6000.);
    assert_eq!(g.part_by_id("arm_v2").unwrap().metrics.bbox_max_mm[0], 6140.);
    let saved = fs::read(dir.join("project.json")).unwrap();
    s.set_global_batch(999);
    let replacement = fixture("different", [31., 10., 7.], None);
    fs::copy(replacement, mesh).unwrap();
    s.save_active_project_verified().unwrap();
    wait_for(&mut s, |s| !s.saving());
    assert!(!s.last_save_error.is_empty() && s.engineering_dirty);
    assert_eq!(fs::read(dir.join("project.json")).unwrap(), saved);
    assert!(s.open_project_dir(&dir).is_err());
}

#[test]
fn launch_part_selection_is_unambiguous_before_edits_or_export() {
    let path = fixture("cli-select", [58., 32., 12.], Some(80.));
    let mut s = StudioState::new();
    let launch = |hint: &str, suffix:&str| {
        let mut values = vec!["studio".to_owned(), "--load".into(), path.to_string_lossy().into_owned()];
        values.extend(format!("--stl-unit mm --batch 750 --part {hint} --pin Bore_22_H7 {suffix}").split_whitespace().map(str::to_owned));
        values
    };
    for hint in ["missing_id","part"] {
        s.load_cli(&launch(hint, "--stage ship --commit-all --optimize --export-units --dispatch-print"));
        assert!(s.hub_status_is_err && s.hub_status.contains("--part"), "{}",s.hub_status);
        assert_eq!(s.batch_qty, 200);
        assert!(s.graph.is_none() && !s.workspace.loading && s.deferred_cli.is_none());
        assert!(s.datum_lock.pins.is_empty() && s.last_delivery.is_none());
        assert!(!s.printer_job.active && !s.exporting_in_progress && s.optimizer_result.is_none());
    }
    s.load_cli(&launch("02","--stage adapt --process sls --subtab datum"));
    assert!(!s.hub_status_is_err,"{}",s.hub_status);
    assert_eq!(s.batch_qty,750);
    assert!(s.selected_part_id.ends_with("_02"));
    assert_eq!(s.datum_lock.pins.len(),1);
    assert_eq!(s.datum_lock.pins[0].part_id,s.selected_part_id);
    assert!(s.datum_lock.pins[0].note.contains("Bore_22_H7"));
}

#[test]
fn launch_ambiguous_scale_defers_component_confirmation_and_cancel_drops_all_edits() {
    let path=fixture("cli-scale",[3.,2.,1.],None);
    let mut s=StudioState::new();
    let args = ["studio","--load",path.to_str().unwrap(),"--part","absent","--batch","350","--pin","wrong","--export-units"].map(str::to_owned);
    s.load_cli(&args);
    assert!(s.stl_confirmation.is_some() && s.deferred_cli.is_some());
    s.confirm_stl_units(None);
    assert!(s.deferred_cli.is_none() && s.graph.is_none());
    s.load_cli(&args);
    s.confirm_stl_units(Some(10.));
    assert!(s.hub_status_is_err && s.hub_status.contains("--part"));
    assert!(s.deferred_cli.is_none() && s.graph.is_none() && !s.exporting_in_progress);
    assert!(s.datum_lock.pins.is_empty());
    s.load_cad_path(&path).unwrap();
    s.confirm_stl_units(Some(1.));
    assert!(s.graph.is_some() && s.datum_lock.pins.is_empty());
    assert_eq!(s.batch_qty,200);
}

#[test]
fn launch_lost_worker_clears_creation_and_quantity_for_wait_and_poll() {
    let path = fixture("cli-interrupted", [45., 22., 12.], None);
    let mut s = StudioState::new();
    for wait in [false, true] {
        let mut request = launch::Intent::default();
        request.batch = Some(890);
        s.deferred_cli = Some(request);
        s.creating_after_step = Some(path.with_extension("solidproj"));
        let (tx, rx) = mpsc::channel();
        s.step_rx = Some(rx);
        s.step_loading_in_progress = true;
        drop(tx);
        if wait {
            s.wait_for_pending_step_job();
        } else {
            assert!(s.poll_live_bridges());
        }
        assert!(s.hub_status_is_err && s.hub_status.contains("已中断"));
        assert!(s.step_rx.is_none() && !s.step_loading_in_progress);
        assert!(s.creating_after_step.is_none() && s.deferred_cli.is_none());
    }
    s.load_cad_path(&path).unwrap();
    assert_eq!(s.batch_qty, 200);
    assert!(s.active_project_dir.is_none() && !path.with_extension("solidproj").exists());
}

#[test]
fn launch_rejects_replaced_bytes_between_geometry_and_display() {
    let path = fixture("changed-before-display", [55., 35., 12.], Some(82.));
    let old = crate::cad_loader::load_assembly_scaled(&path, 200, 1.).unwrap();
    let old_size = fs::metadata(&path).unwrap().len();
    let mut s = StudioState::new();
    let mut request = launch::Intent::default();
    request.batch = Some(700);
    s.deferred_cli = Some(request);
    s.step_loading_in_progress = true;
    s.step_gen = 9;
    s.finish_step(StepLoadEvent { gen: 8, source_path: path.clone(), project_dir: None, result: Err("obsolete".into()) });
    assert!(s.step_loading_in_progress && s.deferred_cli.is_some());
    let revised = fixture("changed-before-display", [51., 36., 12.], Some(82.));
    assert_eq!(path, revised);
    assert_eq!(old_size, fs::metadata(&path).unwrap().len());
    s.finish_step(StepLoadEvent { gen: 9, source_path: path.clone(), project_dir: None, result: Ok(old) });
    assert!(s.hub_status_is_err && s.hub_status.contains("已更改"), "{}", s.hub_status);
    assert!(!s.hub_status.contains("解析失败"));
    assert!(s.graph.is_none() && s.deferred_cli.is_none() && !s.step_loading_in_progress);
    s.load_cad_path(&path).unwrap();
    assert_eq!(s.batch_qty, 200);
    assert_eq!(s.graph.as_ref().unwrap().loaded_source_sha256, s.workspace.source_sha256);
    for p in &mut s.graph.as_mut().unwrap().parts {
        p.display_name = "placement".into();
    }
    for p in &s.graph.as_ref().unwrap().parts {
        assert_eq!(s.member_caption(p), p.part_id);
    }
}

#[test]
fn launch_stress_callout_names_the_governing_limit_on_the_highlighted_part() {
    let mut summary = FeaAssemblySummary {complete:true, target:2.5, weakest_part_id:"selected".into(), weakest_fos:3.,..Default::default()};
    summary.parts.insert("selected".into(),crate::model::FeaPartStress{ min_fos:11.9,tip_deflection_mm:1.206,deflection_limit_mm:1.,at_risk:true,..Default::default() });
    assert_eq!(summary.critical_check().as_deref(),Some("挠度超限 · 1.206/1.00 mm"));
    summary.parts.get_mut("selected").unwrap().min_fos=1.5;
    assert_eq!(summary.critical_check().as_deref(),Some("强度不足 · 1.50/2.50×"));
    summary.complete=false;
    assert!(summary.critical_check().is_none());
}

#[test]
fn on_cold_start_the_loaded_quantity_is_the_requested_quantity() {
    let path = fixture("cli-qty", [55., 22., 11.], None);
    let mut s = StudioState::new();
    s.load_cli(&[
        "studio".into(),
        "--batch".into(),
        "5000".into(),
        "--load".into(),
        path.to_string_lossy().into_owned(),
    ]);
    wait_for(&mut s, |s| s.engine_ready());
    assert_eq!(s.graph.as_ref().unwrap().batch_qty, 5000);
    assert!(s.chat.iter().any(|m| m.text.contains("5000")));
    assert!(!s.chat.iter().any(|m| m.text.contains("200 台")));
}

#[test]
fn composer_previews_commands_in_two_languages_and_rejects_stale_or_ambiguous_text() {
    let path = fixture("bilingual", [58., 32., 12.], Some(90.));
    let mut s = StudioState::new();
    s.load_cad_path(&path).unwrap();
    let rev = s.engineering_fingerprint();
    for raw in [
        "不允许改成5000台",
        "请问可以改为5000台吗",
        "拒绝下发打印",
        "我在想5000台",
        "不要把批量改为5000",
        "5000 units",
        "should we change batch to 5000",
        "without changing the batch to 5000",
        "can you set batch to 5000?",
        "no, set batch to 5000",
        "reslice at 30% gyroid and export",
        "Don't print now",
        "set batch to -1",
        "set batch to 1,2",
        "set batch to 250 and submit",
        "procurement commitments",
        "What happens if I commit current part",
        "打印队列",
        "not now",
    ] {
        s.run_ai_prompt(raw);
        assert!(s.proposal_text().is_none(), "unexpected action for {raw}");
        assert_eq!(rev, s.engineering_fingerprint());
        assert!(!s.exporting_in_progress && !s.printer_job.active);
    }
    for raw in ["请把批量改为5,000台", "please set batch to 5,000 units"] {
        s.run_ai_prompt(raw);
        assert!(s.proposal_text().unwrap().contains("200 → 5000"));
        assert_eq!(s.batch_qty, 200);
        s.resolve_prompt(true);
        assert_eq!(s.batch_qty, 5000);
        s.run_ai_prompt("undo");
        assert_eq!(s.batch_qty, 200);
        s.run_ai_prompt("redo");
        assert_eq!(s.batch_qty, 5000);
        s.run_ai_prompt("撤销");
        assert_eq!(s.batch_qty, 200);
    }
    s.run_ai_prompt("改成123台");
    s.set_global_batch(333);
    s.resolve_prompt(true);
    assert_eq!(s.batch_qty, 333);
    s.run_ai_prompt("改成499台");
    s.run_ai_prompt("取消");
    s.resolve_prompt(true);
    assert_eq!(s.batch_qty, 333);
    let target = s
        .graph
        .as_ref()
        .unwrap()
        .parts
        .iter()
        .find(|p| p.part_id != s.selected_part_id)
        .unwrap()
        .part_id
        .clone();
    s.ai_follow = false;
    let stage = s.top_stage;
    s.run_ai_prompt(&format!("highlight @{target}"));
    assert_ne!(s.selected_part_id, target);
    assert_eq!(stage, s.top_stage);
    s.resolve_prompt(true);
    assert_eq!(s.selected_part_id, target);
    assert_eq!(stage, s.top_stage);
    s.run_ai_prompt("export package");
    assert!(s.proposal_text().is_some() && !s.exporting_in_progress);
    s.clear_chat();
    assert!(s.proposal_text().is_none());
}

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

#[test]
fn blocked_print_preview_preserves_source_and_refuses_playback() {
    let src = fixture("preview-shell", [617., 32., 20.], None);
    let mut bytes = fs::read(&src).unwrap();
    bytes[80..84].copy_from_slice(&11_u32.to_le_bytes());
    bytes.truncate(84 + 11 * 50);
    fs::write(&src, bytes).unwrap();
    let mut s = StudioState::new();
    s.load_cad_path(&src).unwrap();
    wait_for(&mut s, |s| s.engine_ready());
    let id = s.selected_part_id.clone();
    for process in [AdaptProcess::Sla, AdaptProcess::Sls] {
        s.enter_adapt_process(process, Some(&id));
        wait_for(&mut s, |s| s.preview_notice().is_some_and(|n| !n.busy));
        let notice = s.preview_notice().unwrap();
        assert!(notice.reason.contains("3 条异常边"), "{}", notice.reason);
        assert!(notice.reason.contains("617.0 mm 超限"));
        assert!(notice.hint.contains("拆分") && notice.hint.contains("修复"));
        assert!(notice.envelope.contains(if process == AdaptProcess::Sla { "218.88" } else { "340" }));
        assert!(s.active_sla_stack.is_none() && !s.sla_slicing_in_progress);
        assert!(s.sls.preview.is_none() && !s.powder_ready());
        let previous = s.engineering_fingerprint();
        let phase = (s.sla.sub_beat_t, s.sla.phase_t, s.sls.phase_t);
        s.toggle_sim_play();
        s.set_sim_phase(0.95);
        s.set_sla_layer_phase(0.9);
        assert!(!s.sla.playing && !s.sla.sla_move_playing && !s.sls.playing);
        assert_eq!(phase, (s.sla.sub_beat_t, s.sla.phase_t, s.sls.phase_t));
        let camera = (s.cam_distance, s.cam_pan_x, s.cam_pan_y, s.orthographic);
        s.inspect_print_source();
        assert!(s.current_section().is_some());
        s.change_camera(crate::model::CameraView::Orthographic);
        assert!(s.orthographic);
        s.move_section(SectionAxis::Y, 0.35, true, true);
        assert_eq!(s.current_section().unwrap().axis, SectionAxis::Y);
        s.inspect_print_source();
        assert!(s.inspecting().is_none() && s.current_section().is_none());
        assert_eq!(camera, (s.cam_distance, s.cam_pan_x, s.cam_pan_y, s.orthographic));
        assert_eq!(s.selected_part_id, id);
        s.commit_active_node();
        assert!(!s.reviewing_prints());
        assert_eq!(previous, s.engineering_fingerprint());
        s.set_adapt_scope(AdaptScopeMode::IndivisibleUnit);
        assert!(!s.print_model_only() && s.preview_notice().is_none());
        s.set_adapt_scope(AdaptScopeMode::SinglePart);
    }
    s.enter_adapt_process(AdaptProcess::Fdm, None);
    assert!(!s.print_model_only() && matches!(s.fdm_preview(), FdmPreview::Blocked(Some(3))));
}

#[test]
fn blocked_print_preview_clears_when_the_current_job_succeeds() {
    // A closed body can exceed the selected pose without an invalid mesh.
    // Its bounding box diagonal exceeds the bed diagonal, but no single span does.
    let src = component_boxes("preview-parts", vec![(0., [310., 210., 8.]), (400., [30., 18., 6.])]);
    let mut s = StudioState::new();
    s.load_cad_path(&src).unwrap();
    wait_for(&mut s, |s| s.engine_ready());
    let members = &s.graph.as_ref().unwrap().parts;
    let id = |large| members.iter().find(|p| (p.metrics.bbox_size_mm[0] > 300.) == large)
        .unwrap().part_id.clone();
    let (big, small) = (id(true), id(false));
    s.enter_adapt_process(AdaptProcess::Sla, Some(&big));
    assert!(s.preview_notice().unwrap().busy);
    s.inspect_print_source();
    assert!(s.inspecting().is_none());
    wait_for(&mut s, |s| !s.sla_slicing_in_progress);
    let failure = s.preview_notice().unwrap();
    assert!(!failure.busy && failure.reason.contains("超出打印范围"), "{}", failure.reason);
    assert!(!failure.reason.contains("网格") && !failure.hint.contains("拆分"));
    s.inspect_print_source();
    assert!(s.inspecting().is_some());
    s.select_part_in_adapt(&small);
    wait_for(&mut s, |s| s.active_sla_stack.is_some());
    assert!(s.inspecting().is_none() && s.preview_notice().is_none() && s.sla.slice_error.is_empty());
    assert_eq!(s.active_sla_stack.as_ref().unwrap().part_id, small);
    s.toggle_sim_play();
    assert!(s.sla.playing);
    s.select_part_in_adapt(&big);
    assert!(s.active_sla_stack.is_none() && !s.sla.playing);
    assert_eq!((s.sla.active_laser_move, s.sla.total_laser_moves, s.sla.live_support_count), (0, 0, 0));
    s.select_part_in_adapt(&small);
    assert!(s.preview_notice().is_none());
    assert_eq!(s.active_sla_stack.as_ref().unwrap().part_id, small);
}

#[test]
fn process_availability_checks_the_real_oriented_vertices_on_import_and_edit() {
    for (name, size, fits) in [
        ("pose-sheet", [200., 120., 2.], [false, false, true]),
        ("pose-side", [20., 154., 8.], [false, true, false]),
        ("pose-beam", [260., 8., 4.], [false; 3]),
        ("pose-any", [36., 14., 4.], [true; 3]),
    ] {
        let path = fixture(name, size, None);
        let graph = crate::cad_loader::load_assembly_scaled(&path, 200, 1.).unwrap();
        let part = &graph.parts[0];
        assert_eq!(part.metrics.sla_fits, Some(fits), "{name}");
        let triangles = crate::cad_loader::parse_stl_triangles(&path).unwrap();
        let recomputed = crate::cad_loader::compute_part_metrics(&triangles, name, None);
        assert_eq!(recomputed.sla_fits, Some(fits), "edited {name}");
    }
}

#[test]
fn sla_job_tracks_physical_layer_and_selected_architecture() {
    let mut s = StudioState::new();
    s.load_cad_path(&fixture("sla-profile", [30., 24., 20.], None))
        .unwrap();
    wait_for(&mut s, |s| s.engine_ready());
    s.enter_adapt_process(AdaptProcess::Sla, None);
    for (variant, arch) in [
        (SlaVariant::Tilt35Hollow, SlaPrinterArch::BottomUpMsla),
        (SlaVariant::Tilt45Cosmetic, SlaPrinterArch::BottomUpMsla),
        (SlaVariant::Flat0Solid, SlaPrinterArch::BottomUpMsla),
        (SlaVariant::Flat0Solid, SlaPrinterArch::TopDownLaser),
    ] {
        if s.sla.variant != variant {
            s.set_sla_variant(variant);
        }
        if s.sla.printer_arch != arch {
            s.set_sla_printer_arch(arch);
        }
        wait_for(&mut s, |s| !s.sla_slicing_in_progress);
        let current = s
            .active_sla_stack
            .clone()
            .unwrap_or_else(|| panic!("{}", s.status_toast));
        assert_eq!(s.process_review_enabled(), current.suction_cups_active == 0);
        assert!(s.process_availability().allows_sla(variant));
        s.jump_sla_to_peak_peel_layer();
        let peak = s.sla.compute_metrics(s.active_sla_stack.as_ref());
        assert_eq!(peak.current_layer, current.peak_layer_idx as u32 + 1);
        assert_eq!(peak.active_area_cm2, peak.peak_area_cm2);
        assert_eq!(
            peak.peel_force_n,
            current.layers[current.peak_layer_idx].peel_force_n
        );
        assert!(current.layers.iter().all(|l| l.area_cm2 <= peak.active_area_cm2));
        let laser = arch == SlaPrinterArch::TopDownLaser;
        if variant == SlaVariant::Flat0Solid {
            assert_eq!(peak.current_layer, 1);
            assert_eq!(peak.total_layers, if laser { 200 } else { 400 });
            assert!((peak.active_area_cm2 - 7.2).abs() < 0.02);
            let revision = s.engineering_fingerprint();
            s.set_sla_sub_mode(SlaSubMode::HollowSection);
            assert_eq!(s.engineering_fingerprint(), revision);
            wait_for(&mut s, |s| !s.sla_slicing_in_progress);
        }
        s.commit_active_node();
        assert_eq!(s.active_part().unwrap().assigned_process, ProcessKind::Sla);
        s.export_atomic_units();
        wait_for(&mut s, |s| !s.exporting_in_progress);
        let d = s
            .last_delivery
            .as_ref()
            .unwrap_or_else(|| panic!("{}", s.status_toast));
        let dir = d.out_dir.join("05_sla");
        let json = |name: &str| serde_json::from_slice::<Value>(&fs::read(dir.join(name)).unwrap()).unwrap();
        let audit = json("sla_dfm_audit.json");
        let spec = json("sla_exposure_spec.json");
        let a = &audit["parts"][0];
        let p = &spec["parts"][0];
        assert_eq!(a["peak_area_layer_1_based"], peak.current_layer);
        assert_eq!(p["total_layers"], peak.total_layers);
        assert_eq!(p["tilt_deg"].as_f64(), Some(peak.tilt_deg as f64));
        assert_eq!(p["ctb_slice_file"].is_null(), laser);
        if !laser {
            assert_eq!(p["exposure_profile"]["layer_count"], peak.total_layers);
        }
        let masks =
            solid_moldflow::sla_slicer::read_sld1(&d.out_dir.join(a["sld_file"].as_str().unwrap())).unwrap();
        let manifest: Value = serde_json::from_slice(&fs::read(&d.manifest_path).unwrap()).unwrap();
        let proof =
            &manifest["inputs"]["settings"]["sla_previews"][&s.workspace.part_map[&s.selected_part_id]];
        assert_eq!(proof["sha256"], current.stream_sha256);
        assert_eq!(proof["sha256"], a["sld_sha256"]);
        assert_eq!(proof["layers"], peak.total_layers);
        assert_eq!(masks.rects.as_slice(), current.rects.as_slice());
        assert_eq!(masks.layers.len(), current.layers.len());
        for (expected, actual) in current.layers.iter().zip(&masks.layers) {
            assert_eq!(actual.area_cm2, expected.area_cm2);
            assert_eq!(actual.peel_force_n, expected.peel_force_n);
        }
        assert!(!s.can_release_production_pack().0);
        s.enter_adapt_process(AdaptProcess::Sla, None);
    }
}

#[test]
fn powder_grades_pack_by_member_and_reopen() {
    let src = fixture("powder", [58., 32., 12.], Some(87.));
    let mut s = StudioState::new();
    let dir = s.create_new_project_from_source(Some(&src)).unwrap();
    wait_for(&mut s, |s| {
        s.engine_ready() && s.active_project_dir.is_some() && !s.saving()
    });
    let ids = s
        .graph
        .as_ref()
        .unwrap()
        .parts
        .iter()
        .map(|p| p.part_id.clone())
        .collect::<Vec<_>>();
    assert_eq!(ids.len(), 2);
    s.enter_adapt_process(AdaptProcess::Sls, Some(&ids[0]));
    s.set_adapt_scope(AdaptScopeMode::SinglePart);
    let locked = |s: &StudioState| s.graph.as_ref().unwrap().units[0].locked_indivisible;
    if !locked(&s) {
        s.toggle_active_unit_lock();
    }
    wait_for(&mut s, |s| s.powder_ready());
    assert_eq!(s.sls.preview.as_ref().unwrap().triangles.len(), 24);
    s.commit_active_node();
    let original = s.engineering_fingerprint();
    let before = s.tco_cache.active_unit_tco_cny;
    s.set_sls_material_gf(false);
    assert!(!s.powder_ready());
    assert!(s.tco_cache.active_unit_tco_cny < before);
    assert!(s
        .graph
        .as_ref()
        .unwrap()
        .parts
        .iter()
        .all(|p| s.sls.grade(&p.part_id) == "PA12" && p.decision_state != DecisionState::Committed));
    assert!(s.undo_engineering_change());
    assert_eq!(s.engineering_fingerprint(), original);
    s.toggle_active_unit_lock();
    assert!(!locked(&s));
    s.set_sls_material_gf(false);
    wait_for(&mut s, |s| s.powder_ready());
    assert_eq!(s.sls.preview.as_ref().unwrap().triangles.len(), 12);
    assert_eq!(s.sls.grade(&ids[1]), "PA12-GF");
    s.commit_active_node();
    let rev = s.engineering_fingerprint();
    s.select_part(&ids[1]);
    assert!(s.sls.material_pa12_gf);
    assert_eq!(s.engineering_fingerprint(), rev);
    s.save_snapshot("materials").unwrap();
    wait_for(&mut s, |s| !s.saving());
    s.request_close_or_switch(PendingCloseAction::CloseToHub);
    s.open_project_dir(&dir).unwrap();
    wait_for(&mut s, |s| s.engine_ready());
    assert_eq!(s.engineering_fingerprint(), rev);
    assert_eq!(s.sls.grade(&ids[0]), "PA12");
    assert_eq!(s.sls.grade(&ids[1]), "PA12-GF");
    s.export_atomic_units();
    wait_for(&mut s, |s| !s.exporting_in_progress);
    let d = s
        .last_delivery
        .as_ref()
        .unwrap_or_else(|| panic!("{}", s.status_toast));
    let m: Value = serde_json::from_slice(&fs::read(&d.manifest_path).unwrap()).unwrap();
    assert_eq!(
        m["release_gates"][4]["passed"], true,
        "{:?}",
        m["release_gates"][4]
    );
    let archives = fs::read_dir(d.out_dir.join("06_sls_mjf"))
        .unwrap()
        .flatten()
        .filter(|x| x.path().extension().is_some_and(|e| e == "3mf"))
        .count();
    assert_eq!(archives, 2);
    let bom = fs::read_to_string(d.out_dir.join("01_bom/procurement_bom.csv")).unwrap();
    assert!(
        bom.contains(",\"PA12\",") && bom.contains(",\"PA12-GF\","),
        "{bom}"
    );
}

#[test]
fn sealed_stl_is_one_powder_body_and_cannot_be_issued() {
    use solid_moldflow::bvh_undercut::append_box_tris;
    let mut mesh = vec![];
    append_box_tris(&mut mesh, [0.; 3], [32., 24., 18.]);
    append_box_tris(&mut mesh, [5.; 3], [27., 19., 13.]);
    for t in &mut mesh[12..] {
        t.swap(1, 2);
    }
    let src = std::env::temp_dir().join(format!("powder-sealed-{}.stl", std::process::id()));
    let tris = mesh
        .iter()
        .map(|t| t.map(|p| p.map(|x| x as f32)))
        .collect::<Vec<_>>();
    crate::cad_loader::write_checked_stl(&src, &tris).unwrap();
    let mut s = StudioState::new();
    s.load_cad_path(&src).unwrap();
    wait_for(&mut s, |s| s.engine_ready());
    assert_eq!(s.graph.as_ref().unwrap().parts.len(), 1);
    assert!((s.active_part().unwrap().metrics.volume_cm3 - 11.36).abs() < 0.001);
    s.enter_adapt_process(AdaptProcess::Sls, None);
    s.select_node_option(ProcessKind::SlsMjf);
    wait_for(&mut s, |s| s.sls.preview.is_some());
    assert!(s.preview_notice().is_none(), "a measured tray must remain visible for inspection");
    assert!(
        !s.powder_ready() && s.sls.status.contains("封闭积粉"),
        "{}",
        s.sls.status
    );
    s.commit_active_node();
    assert_ne!(s.active_part().unwrap().decision_state, DecisionState::Committed);
    s.export_atomic_units();
    wait_for(&mut s, |s| !s.exporting_in_progress);
    let d = s
        .last_delivery
        .as_ref()
        .unwrap_or_else(|| panic!("{}", s.status_toast));
    let m: Value = serde_json::from_slice(&fs::read(&d.manifest_path).unwrap()).unwrap();
    assert_eq!(m["release_gates"][4]["passed"], false);
    assert_eq!(
        m["release_gates"][4]["powder_review"][0]["escape"]["status"],
        "sealed"
    );
    assert!(!s.can_release_production_pack().0);
}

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

#[test]
fn strategy_prices_at_discount_boundaries_equal_the_actual_rollup() {
    let src = fixture("quantity-tier", [76., 48., 13.], Some(104.));
    let mut s = StudioState::new();
    s.load_cad_path(&src).unwrap();
    s.toggle_exclusion();
    for batch in [50, 199, 200, 999, 1000, 3000, 3001, 4999, 5000, 8000] {
        s.set_global_batch(batch);
        for strategy in [
            GlobalStrategy::ZeroMold,
            GlobalStrategy::HybridOptimal,
            GlobalStrategy::AllSteel,
        ] {
            let t = &s.tco_cache;
            let proposed = match strategy {
                GlobalStrategy::ZeroMold => t.zero_mold_tco_at_batch,
                GlobalStrategy::HybridOptimal => t.hybrid_tco_at_batch,
                GlobalStrategy::AllSteel => t.steel_tco_at_batch,
            };
            s.apply_global_strategy(strategy);
            assert!((s.tco_cache.active_unit_tco_cny - proposed).abs() < 0.001);
            assert!(s.advisor_goal.scale_batch >= batch);
        }
    }
}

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

#[test]
fn absolute_robot_assets_are_pinned_per_uri_in_a_movable_project() {
    let a = fixture("absolute-a", [46., 13., 17.], None);
    let b = fixture("absolute-b", [11., 12., 16.], None);
    assert_eq!(a.file_name(), b.file_name());
    let src = a.with_file_name("supplier.urdf");
    let xml = format!(
        r#"<robot name="supplier">
      <link name="parent"><visual><geometry><mesh filename="{}" scale=".001 .001 .001"/></geometry></visual></link>
      <link name="child"><visual><geometry><mesh filename="file://{}" scale=".001 .001 .001"/></geometry></visual></link>
      <joint name="mount" type="fixed"><parent link="parent"/><child link="child"/><origin xyz=".060 0 0"/></joint>
      </robot>"#,
        a.display(),
        b.display()
    );
    fs::write(&src, &xml).unwrap();
    let mut state = StudioState::new();
    let dir = state.create_new_project_from_source(Some(&src)).unwrap();
    wait_for(&mut state, |s| {
        s.engine_ready() && s.active_project_dir.is_some() && !s.saving()
    });
    let rev = state.engineering_fingerprint();
    let hash = crate::cad_loader::source_digest(&src).unwrap();
    state.close_active_project();
    let doc: Value = serde_json::from_slice(&fs::read(dir.join("project.json")).unwrap()).unwrap();
    let files = doc["source_archive"]["files"].as_array().unwrap();
    assert_eq!(files.len(), 3);
    assert_eq!(doc["source_archive"]["portable"], true);
    let urdf = dir.join(doc["source_archive"]["path"].as_str().unwrap());
    assert_eq!(fs::read_to_string(&urdf).unwrap(), xml);
    let copy = dir.join(
        files
            .iter()
            .find_map(|row| row["path"].as_str().filter(|p| p.ends_with("part.stl")))
            .unwrap(),
    );
    let bytes = fs::read(&copy).unwrap();
    fs::remove_file(&copy).unwrap();
    assert!(
        crate::cad_loader::source_digest(&urdf).is_err(),
        "must not substitute a live asset"
    );
    fs::write(&copy, bytes).unwrap();
    for input in [a, b, src] {
        fs::remove_file(input).unwrap();
    }
    assert_eq!(crate::cad_loader::source_digest(&urdf).unwrap(), hash);
    state.open_project_dir(&dir).unwrap();
    wait_for(&mut state, |s| s.engine_ready());
    assert_eq!(state.engineering_fingerprint(), rev);
    let fork = state
        .save_as_named(&format!("portable robot {}", std::process::id()))
        .unwrap();
    wait_for(&mut state, |s| !s.saving());
    assert_eq!(state.last_save_error, "");
    state.close_active_project();
    fs::rename(&dir, dir.with_extension("retired")).unwrap();
    state.open_project_dir(&fork).unwrap();
    wait_for(&mut state, |s| s.engine_ready());
    assert_eq!(state.engineering_fingerprint(), rev);
    assert_eq!(state.graph.as_ref().unwrap().parts.len(), 2);
}

#[test]
fn saving_while_inspecting_preserves_the_original_view() {
    let mut s = StudioState::new();
    let mesh = fixture("temporary-view", [58., 24., 7.], Some(72.));
    let dir = s.create_new_project_from_source(Some(&mesh)).unwrap();
    wait_for(&mut s, |s| {
        s.engine_ready() && s.active_project_dir.is_some() && !s.saving()
    });
    s.enter_import_stage();
    let original = s.selected_part_id.clone();
    let target = s
        .graph
        .as_ref()
        .unwrap()
        .parts
        .iter()
        .find(|p| p.part_id != original)
        .unwrap()
        .part_id
        .clone();
    let original_camera = [-0.25, 0.375, 4.75, 0.125, -0.25];
    [s.cam_yaw, s.cam_pitch, s.cam_distance, s.cam_pan_x, s.cam_pan_y] = original_camera;
    let before = s.engineering_fingerprint();
    s.ai_follow = true;
    s.run_ai_prompt(&format!("section @{target}"));
    assert_eq!(s.inspecting().unwrap().part, target);
    s.run_ai_prompt("orthographic");
    assert!(s.orthographic);
    s.run_ai_prompt("俯视图");
    assert_eq!(s.cam_pitch, std::f32::consts::FRAC_PI_2);
    s.cam_yaw += 0.3;
    s.cam_pan_y = 1.25;
    s.save_snapshot("Section in progress").unwrap();
    wait_for(&mut s, |s| !s.saving());
    assert!(s.last_save_error.is_empty(), "{}", s.last_save_error);
    assert_eq!(s.inspecting().unwrap().part, target);
    s.save_ui_prefs_only();
    let record: Value = serde_json::from_slice(&fs::read(dir.join("project.json")).unwrap()).unwrap();
    assert_eq!(record["workspace_revision"]["selected_part"], original);
    let snapshot = dir
        .join("snapshots")
        .join(record["snapshots"][0]["file_name"].as_str().unwrap());
    let snap: Value = serde_json::from_slice(&fs::read(snapshot).unwrap()).unwrap();
    assert_eq!(snap["workspace_revision"]["selected_part"], original);
    let ui = StudioUiPrefs::load_from_project_dir(&dir).unwrap();
    assert_eq!(ui.active_part_id, original);
    assert_eq!(ui.orthographic, Some(false));
    assert_eq!(s.engineering_fingerprint(), before);
    s.close_active_project();
    s.open_project_dir(&dir).unwrap();
    wait_for(&mut s, |s| s.engine_ready());
    assert!(s.inspecting().is_none());
    assert_eq!(s.selected_part_id, original);
    assert_eq!(s.persistent_view().1, original_camera);
    assert!(!s.orthographic);
    s.run_ai_prompt("do not switch to top view");
    s.run_ai_prompt("左视图？");
    assert_eq!(s.persistent_view().1, original_camera);
    s.run_ai_prompt("right view");
    assert_eq!(s.cam_yaw, std::f32::consts::FRAC_PI_2);
    s.run_ai_prompt("复位视角");
    assert_eq!(s.persistent_view().1, [-0.58, 0.38, 6.35, 0., 0.05]);
    assert_eq!(s.engineering_fingerprint(), before);
}

#[test]
fn linked_files_named_snapshot_restore_branch_and_archive_relocation() {
    let mut s = StudioState::new();
    let mesh = fixture("archived", [62., 27., 5.], None);
    let src = mesh.with_file_name("portable.urdf");
    fs::write(&src,r#"<robot name="portable"><link name="base"><visual><geometry><mesh filename="part.stl" scale=".001 .001 .001"/></geometry></visual></link></robot>"#).unwrap();
    let dir = s.create_new_project_from_source(Some(&src)).unwrap();
    wait_for(&mut s, |s| {
        s.engine_ready() && s.active_project_dir.is_some() && !s.saving()
    });
    s.enter_allocate_stage();
    s.set_global_batch(321);
    let saved = s.engineering_fingerprint();
    s.save_snapshot("First run").unwrap();
    wait_for(&mut s, |s| !s.saving());
    let files = s.file_index().unwrap().scan();
    assert!(files
        .iter()
        .any(|f| f.path.ends_with("part.stl") && f.status == "已核对"));
    let snapshot = files.iter().find(|f| f.snapshot.is_some()).unwrap();
    assert_eq!(snapshot.status, "已核对");
    let name = snapshot.snapshot.as_ref().unwrap();
    s.set_global_batch(782);
    let next = s.engineering_fingerprint();
    assert!(s.restore_snapshot("../project.json").is_err());
    s.restore_snapshot(name).unwrap();
    assert_eq!(s.engineering_fingerprint(), saved);
    assert_eq!(s.top_stage, TopStage::Allocate);
    assert!(s.undo_engineering_change());
    assert_eq!(s.engineering_fingerprint(), next);
    // A branch that cannot archive its inputs must never appear as a
    // partially created project. Verify the next save still has the old owner.
    let stored = files
        .iter()
        .find(|f| f.path.ends_with("part.stl") && f.path.starts_with(&dir))
        .unwrap();
    let original_bytes = fs::read(&stored.path).unwrap();
    let manifest = dir.join("project.json");
    let committed = fs::read(&manifest).unwrap();
    fs::write(&stored.path, b"failed source copy").unwrap();
    s.save_active_project_verified().unwrap();
    wait_for(&mut s, |s| !s.saving());
    assert!(!s.last_save_error.is_empty());
    assert!(s.engineering_dirty);
    assert_eq!(fs::read(&manifest).unwrap(), committed);
    assert_eq!(s.engineering_fingerprint(), next);
    let broken = s
        .save_as_named(&format!("broken demo {}", std::process::id()))
        .unwrap();
    wait_for(&mut s, |s| !s.saving());
    assert!(!broken.exists());
    assert!(!s.last_save_error.is_empty());
    assert!(s.engineering_dirty);
    assert_eq!(s.active_project_dir.as_ref(), Some(&dir));
    assert_eq!(s.engineering_fingerprint(), next);
    fs::write(&stored.path, &original_bytes).unwrap();
    let branch = s
        .save_as_named(&format!("snapshot demo {}", std::process::id()))
        .unwrap();
    wait_for(&mut s, |s| !s.saving());
    assert_eq!(
        s.active_project_dir.as_ref(),
        Some(&branch),
        "{}",
        s.last_save_error
    );
    assert!(s.save_as_named(&branch.to_string_lossy()).is_err());
    s.restore_snapshot(name).unwrap();
    assert_eq!(s.engineering_fingerprint(), saved);
    fs::write(branch.join("snapshots").join(name), b"damaged").unwrap();
    assert!(s.restore_snapshot(name).is_err());
    assert_eq!(s.engineering_fingerprint(), saved);
    s.close_active_project();
    // A changed but still present source needs an explicit choice.
    // Present the exact archived revision, then verify it again on submit.
    fs::write(&mesh, b"changed at the supplier").unwrap();
    assert!(s.open_project_dir(&dir).is_err());
    let request = s.pending_source.clone().expect("expected relink request");
    let copy = request.archive.as_ref().unwrap();
    assert!(copy.starts_with(dir.join("01_brief")));
    assert!(s.relink(&request, &src).is_err());
    fs::write(&stored.path, b"changed during dialog").unwrap();
    assert!(s.relink(&request, copy).is_err());
    fs::write(&stored.path, &original_bytes).unwrap();
    s.relink(&request, copy).unwrap();
    wait_for(&mut s, |s| s.engine_ready());
    assert_eq!(s.engineering_fingerprint(), saved);
    s.close_active_project();
    fs::remove_file(&mesh).unwrap();
    fs::remove_file(&src).unwrap();
    s.open_project_dir(&dir).unwrap();
    wait_for(&mut s, |s| s.engine_ready());
    assert_eq!(s.engineering_fingerprint(), saved);
    let g = s.graph.as_ref().unwrap();
    assert!(Path::new(&g.source_path).starts_with(dir.join("01_brief")));
}

#[test]
fn brief_zoom_parent_freezes_both_sides_and_persists() {
    let path = fixture("semantic", [30., 10., 7.], None).with_file_name("semantic.urdf");
    let mut doc = String::from("<robot name=\"arm\">");
    let mut prev = None;
    for id in ["base", "upper", "elbow", "tip"] {
        doc.push_str(&format!(r#"<link name="{id}"><visual><geometry><mesh filename="part.stl" scale=".001 .001 .001"/></geometry></visual></link>"#));
        if let Some(parent) = prev {
            doc.push_str(&format!(r#"<joint type="fixed" name="{id}_j"><parent link="{parent}"/><child link="{id}"/><origin xyz=".0301 0 0"/></joint>"#));
        }
        prev = Some(id);
    }
    fs::write(&path, doc + "</robot>").unwrap();
    let mut s = StudioState::new();
    let dir = s.create_new_project_from_source(Some(&path)).unwrap();
    wait_for(&mut s, |s| {
        s.engine_ready() && s.active_project_dir.is_some() && !s.saving()
    });
    s.enter_import_stage();
    for level in 0..=3 {
        s.zoom_to(level, "tip");
        wait_for(&mut s, |s| !s.brief.busy());
        let c = s.context();
        assert_eq!(c.level, level, "{}", s.brief.message);
        assert_eq!(
            c.ids.len(),
            (4 - level) as usize,
            "{} {:?} {}",
            c.title,
            c.ids,
            s.graph.as_ref().unwrap().source_format
        );
        let full = s.graph.as_ref().unwrap();
        let outside = full
            .parts
            .iter()
            .filter(|p| !c.ids.contains(&p.part_id))
            .map(|p| p.active_unit_cost())
            .sum::<f64>();
        assert!((full.rollup.total_unit_cost_cny - c.total - outside).abs() < 0.005);
    }
    for id in ["base", "upper", "elbow", "tip"] {
        assert!(
            s.datum_lock
                .pins
                .iter()
                .any(|p| p.part_id == id && p.region.as_ref().unwrap().kind == Region::Interface),
            "{} {}",
            id,
            s.brief.message
        );
    }
    let num = s.datum_lock.pins.len();
    s.zoom_to(3, "tip");
    wait_for(&mut s, |s| !s.brief.busy());
    assert_eq!(num, s.datum_lock.pins.len());
    s.set_panel(brief::Panel::Zones);
    s.select_brush(Region::Note);
    s.drop_spatial_comment_pin("tip", [90.3, 4., 5.], None);
    let before = s.engineering_fingerprint();
    assert!(s.apply_pin_offset("0.4").unwrap_err().contains("冻结"));
    assert_eq!(s.engineering_fingerprint(), before);
    s.drop_spatial_comment_pin("tip", [120.3, 4., 5.], None);
    s.apply_pin_offset("0.4").unwrap();
    let bounds = &s.active_part().unwrap().metrics;
    assert!((bounds.bbox_max_mm[0] - 120.7).abs() < 0.001);
    assert!((bounds.bbox_min_mm[0] - 90.3).abs() < 0.001);
    s.save_snapshot("zoom").unwrap();
    wait_for(&mut s, |s| !s.saving());
    assert!(s.last_save_error.is_empty(), "{}", s.last_save_error);
    let saved = s.engineering_fingerprint();
    s.close_active_project();
    s.open_project_dir(&dir).unwrap();
    wait_for(&mut s, |s| s.engine_ready());
    assert_eq!(saved, s.engineering_fingerprint());
    assert_eq!(s.context().level, 3);
    assert_eq!(s.brief.view.panel, brief::Panel::Zones);
    assert_eq!(s.context().ids.len(), 1);
    assert!(s.context().ids.contains("tip"));
    s.zoom_to(0, "");
    assert_eq!(s.context().ids.len(), 4);
    assert!(!s.engineering_dirty);
}

#[test]
fn intake_draft_changes_nothing_until_confirmed_and_never_migrates_to_another_part() {
    let path = fixture("intake", [53., 18., 11.], Some(75.));
    let mut s = StudioState::new();
    let dir = s.create_new_project_from_source(Some(&path)).unwrap();
    wait_for(&mut s, |s| {
        s.engine_ready() && s.active_project_dir.is_some() && !s.saving()
    });
    let before = s.engineering_fingerprint();
    let prompt = "减重，负载750g，安全系数2，首批300台，放量5k，预算160元，锁定所选外形，锁定所选工艺";
    let fields = s.extract_intent(prompt).unwrap();
    let id = s.selected_part_id.clone();
    assert!(s.datum_lock.pins.is_empty() && s.advisor_goal.locked_part_ids.is_empty());
    assert_eq!(s.engineering_fingerprint(), before);
    let [kg, safety, qty, scale, budget] = fields.map(Option::unwrap);
    let apply = |s: &mut StudioState| s.confirm_intent(prompt, &kg, &safety, &qty, &scale, &budget);
    s.selected_part_id = s
        .graph
        .as_ref()
        .unwrap()
        .parts
        .iter()
        .find(|p| p.part_id != id)
        .unwrap()
        .part_id
        .clone();
    assert!(apply(&mut s).is_err());
    s.selected_part_id = id.clone();
    assert!(s
        .confirm_intent("new request", &kg, &safety, &qty, &scale, &budget)
        .is_err());
    assert!(s
        .confirm_intent(prompt, &kg, &safety, &qty, "20", &budget)
        .is_err());
    assert_eq!(s.engineering_fingerprint(), before);
    apply(&mut s).unwrap();
    let after = s.engineering_fingerprint();
    assert_eq!(s.batch_qty, 300);
    assert_eq!(s.advisor_goal.scale_batch, 5000);
    assert_eq!(s.fea_load_kg, 0.75);
    assert!(s.form_locked());
    assert_eq!(s.advisor_goal.locked_part_ids, [id.clone()]);
    assert!(s.undo_engineering_change());
    assert!(!s.form_locked());
    assert!(s.advisor_goal.locked_part_ids.is_empty());
    assert_eq!(s.engineering_fingerprint(), before);
    assert!(s.redo_engineering_change());
    s.save_active_project_verified().unwrap();
    wait_for(&mut s, |s| !s.saving());
    assert_eq!(s.last_save_error, "");
    s.close_active_project();
    s.open_project_dir(&dir).unwrap();
    wait_for(&mut s, |s| s.engine_ready());
    assert_eq!(s.engineering_fingerprint(), after);
    assert!(s.form_locked());
    assert_eq!(s.advisor_goal.locked_part_ids, [id]);
}

#[test]
fn brief_targets_atomic_pool_advice_and_form() {
    let path = fixture("intent", [53., 18., 11.], None);
    let mut s = StudioState::new();
    let dir = s.create_new_project_from_source(Some(&path)).unwrap();
    wait_for(&mut s, |s| {
        s.engine_ready() && s.active_project_dir.is_some() && !s.saving()
    });
    let before = s.engineering_fingerprint();
    s.brief.draft_pool = Some(vec![]);
    assert!(s
        .confirm_intent("arm", "0.6", "2.0", "180", "1000", "900")
        .is_err());
    s.brief.draft_pool = Some(vec![ProcessKind::Cnc]);
    assert!(s
        .confirm_intent("arm", "0.6", "2.0", "180", "100", "900")
        .is_err());
    assert!(s
        .confirm_intent("arm", "NaN", "2.0", "180", "1000", "900")
        .is_err());
    assert_eq!(s.engineering_fingerprint(), before);
    s.confirm_intent("arm", "0.6", "2.0", "180", "1000", "900")
        .unwrap();
    assert_eq!(s.batch_qty, 180);
    assert!(s.undo_engineering_change());
    assert_eq!(s.engineering_fingerprint(), before);
    assert!(s.redo_engineering_change());
    s.request_advisor_mix();
    wait_for(&mut s, |s| !s.engineering_pending("mdo_recommend_process_mix"));
    assert!(s.engineering_error().is_empty(), "{}", s.engineering_error());
    assert!(s.engineering.explorer.preview.is_some());
    s.resolve_plan(true);
    assert_eq!(s.active_part().unwrap().assigned_process, ProcessKind::Cnc);
    s.toggle_form();
    assert!(s.form_locked());
    let id = s.selected_part_id.clone();
    s.select_brush(Region::Note);
    s.drop_spatial_comment_pin(&id, [53., 9., 5.], None);
    assert!(s.apply_pin_offset("0.1").is_err());
    s.save_active_project_verified().unwrap();
    wait_for(&mut s, |s| !s.saving());
    let saved = s.engineering_fingerprint();
    s.close_active_project();
    s.open_project_dir(&dir).unwrap();
    wait_for(&mut s, |s| s.engine_ready());
    assert!(s.form_locked());
    assert_eq!(s.brief.intent.purpose, "arm");
    assert_eq!(s.brief.intent.pool, vec![ProcessKind::Cnc]);
    assert_eq!(s.engineering_fingerprint(), saved);
    s.toggle_form();
    assert!(!s.form_locked());
    s.apply_pin_offset("0.1").unwrap();
}

#[test]
fn engineering_buttons_follow_the_active_tab_across_all_processes() {
    let path = fixture("matrix", [58., 32., 12.], None);
    let mut s = StudioState::new();
    for process in [
        AdaptProcess::Fdm,
        AdaptProcess::Mold,
        AdaptProcess::Cnc,
        AdaptProcess::Sla,
        AdaptProcess::Sls,
    ] {
        s.load_cad_path(&path).unwrap();
        let id = s.selected_part_id.clone();
        s.enter_adapt_process(process, Some(&id));
        s.enter_adapt_sub_tab(AdaptSubTab::WallSizing);
        wait_for(&mut s, |s| {
            s.engine_ready() && !s.engineering_pending("fea_size_wall_anisotropic")
        });
        assert!(s.wall_checked(), "{process:?} {}", s.engineering_error());
        let shortcuts = s.stage_shortcuts();
        assert_eq!(shortcuts[0].1, "反算壁厚与加强筋");
        let before = s.engineering_fingerprint();
        s.review_engineering(true);
        let revised = s.engineering_fingerprint();
        assert_ne!(revised, before, "{process:?} {:?}", s.receipts);
        assert_eq!(s.adapt_sub_tab, AdaptSubTab::WallSizing);
        s.review_engineering(false);
        assert_eq!(s.adapt_sub_tab, AdaptSubTab::DatumLock);
        assert_eq!(s.stage_shortcuts(), shortcuts);
        s.review_engineering(true);
        wait_for(&mut s, |s| !s.engineering_pending("datum_lock_and_offset"));
        assert!(
            s.current_report("datum_lock_and_offset").is_some(),
            "{}",
            s.engineering_error()
        );
        s.review_engineering(false);
        assert_eq!(s.adapt_sub_tab, AdaptSubTab::PhysicalFit);
        assert_eq!(s.stage_shortcuts(), shortcuts);
        s.review_engineering(true);
        wait_for(&mut s, |s| {
            ![
                "assembly_verify_deformed_fit",
                "assembly_monte_carlo_yield",
                "assembly_simulate_contact_fit",
            ]
            .iter()
            .any(|t| s.engineering_pending(t))
        });
        assert_eq!(s.physical_fit.pair_count, Some(0));
        s.review_engineering(false);
        assert_eq!(s.top_stage, TopStage::Ship);
        assert_eq!(s.adapt_process, process);
        assert_eq!(s.engineering_fingerprint(), revised);
        assert!(s.undo_engineering_change());
        assert_eq!(s.engineering_fingerprint(), before);
    }
}

#[test]
fn playback_stops_on_a_penetration_between_the_requested_frames() {
    let dir = std::env::temp_dir().join(format!("studio-hinge-{}", std::process::id()));
    fs::create_dir_all(&dir).unwrap();
    let path = dir.join("travel.urdf");
    fs::write(&path,r#"<robot name="hinge">
        <link name="pin"><visual><origin xyz="0.06363961 0.06363961 0"/><geometry><box size="0.0004 0.0004 0.012"/></geometry></visual></link>
        <link name="arm"><visual><origin xyz="0.05 0 0"/><geometry><box size="0.1 0.001 0.012"/></geometry></visual></link>
        <joint name="J1" type="revolute"><parent link="pin"/><child link="arm"/>
        <axis xyz="0 0 1"/><limit lower="0" upper="1.5707963267948966"/></joint></robot>"#).unwrap();
    let mut s = StudioState::new();
    s.load_cad_path(&path).unwrap();
    s.enter_adapt_sub_tab(AdaptSubTab::PhysicalFit);
    let ready = |s: &StudioState| {
        s.engine_ready()
            && ![
                "assembly_verify_deformed_fit",
                "assembly_monte_carlo_yield",
                "assembly_simulate_contact_fit",
            ]
            .iter()
            .any(|t| s.engineering_pending(t))
    };
    wait_for(&mut s, ready);
    let revision = s.engineering_fingerprint();
    assert_eq!(
        s.physical_fit.joints.available.len(),
        1,
        "{}",
        s.engineering_error()
    );
    s.change_joint(1);
    wait_for(&mut s, ready);
    let f = &s.physical_fit;
    assert_eq!(f.selected_joint.as_ref().unwrap().name, "J1");
    assert_eq!(f.trace.len(), 26);
    assert!(f.trace.iter().all(|p| p.min_clearance_mm > 0.));
    assert!(f.critical_pose().is_some() && !f.sweep_pass);
    assert!(!f.drift_pass);
    s.scrub_fit(0.4);
    assert!((s.physical_fit.joint_value().unwrap().to_degrees() - 36.).abs() < 1e-6);
    s.trigger_try_sweep();
    for _ in 0..140 {
        if !s.physical_fit.try_sweep_active {
            break;
        }
        s.step_active_animation();
    }
    assert!(s.physical_fit.scrubbed && !s.physical_fit.try_sweep_active);
    let contact = s.physical_fit.current_pose().unwrap();
    assert_eq!(contact.phase, "refined");
    assert!(contact.min_clearance_mm < 0. && contact.penetration_count > 0 && contact.hotspot_mm.is_some());
    s.trigger_try_sweep();
    for _ in 0..140 {
        if !s.physical_fit.try_sweep_active {
            break;
        }
        s.step_active_animation();
    }
    assert_eq!(s.physical_fit.phase_t, 1.);
    s.change_joint(-1);
    wait_for(&mut s, ready);
    assert!(s.physical_fit.selected_joint.is_none() && s.physical_fit.refined.is_empty());
    assert_eq!(revision, s.engineering_fingerprint());
    assert!(!s.can_release_production_pack().0);
    fs::remove_dir_all(dir).unwrap();
}

// Unlabelled, watertight hook and striker. All units mm. Change just one
// dimension between controls to isolate the contact or stiffness effect.
fn clip_fixture(t: f32, offset: f32) -> PathBuf {
    let mut path = fixture(&format!("spring-{t}-{offset}"), [3.7, 4., 21.], None);
    let mut data = fs::read(&path).unwrap();
    for tri in data[84..].chunks_exact_mut(50) {
        for p in tri[12..48].chunks_exact_mut(12) {
            for (k, x) in [14., t + 0.25, offset - 1.].into_iter().enumerate() {
                let bytes = &mut p[k * 4..k * 4 + 4];
                let position = f32::from_le_bytes(bytes[..].try_into().unwrap());
                bytes.copy_from_slice(&(position + x).to_le_bytes());
            }
        }
    }
    let profile = [
        [-4., -4.],
        [0., -4.],
        [0., 0.],
        [24., 0.],
        [24., t],
        [23.5, t],
        [20.5, t + 1.5],
        [19.5, t + 1.5],
        [18., t],
        [-4., t],
    ];
    let mut tri = |pts: [usize; 3]| {
        data.extend([0; 12]);
        for i in pts {
            let [x, y] = profile[i % 10];
            for v in [x, y, if i < 10 { 0. } else { 19. }] {
                data.extend(v.to_le_bytes());
            }
        }
        data.extend([0, 0]);
    };
    for i in 0..10 {
        let j = (i + 1) % 10;
        tri([i, j, 10 + j]);
        tri([i, 10 + j, 10 + i]);
    }
    for [i, j, k] in [
        [0, 1, 2],
        [0, 2, 9],
        [9, 2, 8],
        [2, 3, 8],
        [8, 3, 5],
        [3, 4, 5],
        [8, 5, 6],
        [8, 6, 7],
    ] {
        tri([i + 10, j + 10, k + 10]);
        tri([k, j, i]);
    }
    data[80..84].copy_from_slice(&48u32.to_le_bytes());
    path.set_file_name("assy.stl");
    fs::write(&path, data).unwrap();
    path
}

#[test]
fn measured_clip_handles_retriangulation_multiple_pairs_and_an_obstructed_stroke(){
    let path=clip_fixture(2.5,0.);
    let original=fs::read(&path).unwrap();
    let mut data=vec![0u8;84];
    fn push(data:&mut Vec<u8>,points:[[f32;3];3]){
        data.extend([0u8;12]);
        for p in points.into_iter().flatten(){data.extend(p.to_le_bytes());}
        data.extend([0u8;2]);
    }
    let midpoint=|a:[f32;3],b:[f32;3]|std::array::from_fn(|i|(a[i]+b[i])*0.5);
    let shifted=|tri:&[u8],offset:[f32;3]|->[[f32;3];3]{
        std::array::from_fn(|i|std::array::from_fn(|j|{
            let k=12+i*12+j*4;
            f32::from_le_bytes(tri[k..k+4].try_into().unwrap())+offset[j]
        }))
    };
    for dx in [0.,60.]{
        for tri in original[84..].chunks_exact(50){
            let [a,b,c]=shifted(tri,[dx,0.,0.]);
            let (d,e,f)=(midpoint(a,b),midpoint(b,c),midpoint(c,a));
            for points in [[a,d,f],[d,b,e],[f,e,c],[d,e,f]] {push(&mut data,points);}
        }
    }
    for blocked in [false,true]{
        if blocked {
            let obstacle=fs::read(fixture("blocker",[1.;3],None)).unwrap();
            for t in obstacle[84..].chunks_exact(50){push(&mut data,shifted(t,[22.,5.,7.]));}
        }
        let count=((data.len()-84)/50)as u32;
        data[80..84].copy_from_slice(&count.to_le_bytes());
        let input=path.with_file_name(format!("two-{blocked}.stl"));
        fs::write(&input,&data).unwrap();
        let mut s=StudioState::new();
        s.load_cad_path(&input).unwrap();
        s.enter_adapt_sub_tab(AdaptSubTab::PhysicalFit);
        wait_for(&mut s,|s|s.engine_ready() && !s.engineering_pending("assembly_simulate_contact_fit"));
        let mut report:solid_domain::AssemblyContactFitReport=serde_json::from_value(
            s.current_report("assembly_simulate_contact_fit").expect("contact report").clone()).unwrap();
        assert!(report.snap_matches() && report.frames_match());
        let early=crate::v3_engine::fit_reports(None,None,s.current_report("assembly_simulate_contact_fit"),
            &s.workspace.part_map,crate::v3_engine::FitDisplay::Predicted,&s.selected_part_id);
        assert!(early.snap.is_some() && early.pair_count.is_none() && early.measured_min.is_none());
        wait_for(&mut s,|s| !s.engineering_pending("assembly_verify_deformed_fit")
            && !s.engineering_pending("assembly_monte_carlo_yield"));
        assert_eq!(report.snap_fits.len(),if blocked{1}else{2},"{:?}",report.snap_issues);
        assert_eq!(!report.snap_issues.is_empty(),blocked);
        assert_eq!(report.snap_comfort_pass,!blocked);
        for curve in &report.snap_fits{
            assert!((curve.insertion_force_n-22.15).abs()<0.1);
            let id=s.workspace.part_map.iter().find(|(_,id)|**id==curve.part_id).unwrap().0.clone();
            let before=s.engineering_fingerprint();
            s.select_part_in_adapt(&id);
            assert_eq!(before,s.engineering_fingerprint());
            assert!(report.frames_match());
            assert_eq!(s.physical_fit.snap.as_ref().map(|c|c.part_id.clone()),Some(id),
                "blocked={blocked}, count={}, pair_count={:?}, fit={}, motion={}, reason={}",s.physical_fit.snap_count,
                s.physical_fit.pair_count,s.current_report("assembly_verify_deformed_fit").is_some(),
                s.current_report("assembly_simulate_contact_fit").is_some(),s.engineering_error());
        }
        report.snap_fits.push(report.snap_fits[0].clone());
        assert!(!report.snap_matches());
    }
}

#[test]
fn measured_clip_curve_uses_actual_geometry_and_pause_does_not_edit() {
    let mut s = StudioState::new();
    let mut force = 0.;
    for (t, z) in [(2.5, 0.), (1.25, 0.), (2.5, 42.)] {
        s.load_cad_path(&clip_fixture(t, z)).unwrap();
        s.enter_adapt_sub_tab(AdaptSubTab::PhysicalFit);
        wait_for(&mut s, |s| {
            s.engine_ready()
                && ![
                    "assembly_verify_deformed_fit",
                    "assembly_monte_carlo_yield",
                    "assembly_simulate_contact_fit",
                ]
                .iter()
                .any(|p| s.engineering_pending(p))
        });
        let revision = s.engineering_fingerprint();
        let mut report: solid_domain::AssemblyContactFitReport =
            serde_json::from_value(s.current_report("assembly_simulate_contact_fit").unwrap().clone())
                .unwrap();
        assert!(report.snap_matches());
        if z > 0. {
            assert!(s.physical_fit.snap.is_none() && report.snap_fits.is_empty());
            s.trigger_try_snap();
            assert!(!s.is_any_sim_playing());
            break;
        }
        let p = s.physical_fit.snap.as_ref().unwrap();
        assert!(p.trace_ok() && !s.physical_fit.sweep_pass);
        assert_eq!(p.thickness_mm, t as f64);
        assert!((p.lift_mm - 1.25).abs() < 1e-5 && p.max_flex_error_mm < 0.003);
        assert!((p.retention_force_n / p.insertion_force_n - 2.).abs() < 0.04);
        if t > 2. {
            force = p.insertion_force_n;
            assert!(p.in_comfort_band && report.snap_comfort_pass);
            assert!((force - 22.15).abs() < 0.1);
        } else {
            assert!(!p.in_comfort_band && !report.snap_comfort_pass);
            assert!((force / p.insertion_force_n - 8.).abs() < 0.01);
        }
        report.snap_fits[0].trace[1].force_n = 999.;
        assert!(!report.snap_matches());
        s.trigger_try_snap();
        assert!(s.physical_fit.try_snap_active);
        for _ in 0..21 {
            s.step_active_animation();
        }
        s.trigger_try_snap();
        let p = s.physical_fit.snap_pose().unwrap();
        assert!(p.withdrawing && p.contact && p.flex_mm > 1.);
        assert!(!s.is_any_sim_playing());
        s.scrub_snap(0.75);
        assert!(!s.physical_fit.snap_pose().unwrap().withdrawing);
        s.trigger_try_sweep();
        assert!(s.physical_fit.snap_pose().is_none() && s.physical_fit.try_sweep_active);
        assert_eq!(s.engineering_fingerprint(), revision);
    }
}

#[test]
fn finished_fit_surfaces_remeasure_then_apply_as_one_protected_change() {
    let path = fixture("trial", [40., 21., 12.], Some(40.1));
    let mut s = StudioState::new();
    let dir = s.create_new_project_from_source(Some(&path)).unwrap();
    wait_for(&mut s, |s| {
        s.engine_ready() && s.active_project_dir.is_some() && !s.saving()
    });
    let ids = s
        .graph
        .as_ref()
        .unwrap()
        .parts
        .iter()
        .map(|p| p.part_id.clone())
        .collect::<Vec<_>>();
    for id in &ids {
        s.assign(id, ProcessKind::Fdm, DecisionState::Exploring, false)
            .unwrap();
    }
    let ready = |s: &StudioState| {
        s.engine_ready()
            && ![
                "assembly_verify_deformed_fit",
                "assembly_monte_carlo_yield",
                "assembly_simulate_contact_fit",
            ]
            .iter()
            .any(|t| s.engineering_pending(t))
    };
    s.enter_adapt_sub_tab(AdaptSubTab::PhysicalFit);
    let revision = s.engineering_fingerprint();
    wait_for(&mut s, ready);
    let f = &s.physical_fit;
    assert_eq!(f.nominal_min, Some(0.1), "{}", s.engineering_error());
    let predicted = f.measured_min.unwrap();
    assert!((0.16..0.18).contains(&predicted));
    assert!(f.predicted() && f.hotspot.is_some());
    assert_eq!(f.fields.len(), 2);
    assert_eq!(f.nominal_ok, Some(true));
    assert_eq!(f.predicted_ok, Some(true));
    assert!(s.fit_offer().1, "{:?} {}", s.fit_offer(), s.engineering_error());
    let before = s.physical_fit.active_yield_pct;
    let fit: solid_domain::AssemblyDeformedFitReport =
        serde_json::from_value(s.current_report("assembly_verify_deformed_fit").unwrap().clone()).unwrap();
    let samples: solid_domain::AssemblyMonteCarloYieldReport =
        serde_json::from_value(s.current_report("assembly_monte_carlo_yield").unwrap().clone()).unwrap();
    let mut proposal = fit.proposal.clone().unwrap();
    assert!(proposal.improves(&fit, &samples));
    let after = proposal.sampling.pre_fix_yield_pct as f32;
    let (target, plan) = proposal.plans.first_key_value().unwrap();
    let id = s
        .workspace
        .part_map
        .iter()
        .find(|(_, v)| *v == target)
        .unwrap()
        .0
        .clone();
    let expected = plan.output_sha256.clone();
    proposal.sampling.seed += 1;
    assert!(!proposal.improves(&fit, &samples));
    s.set_fit_display(FitDisplay::Magnified);
    assert_eq!(s.physical_fit.scale(), 5.);
    s.scrub_fit(0.48);
    assert_eq!(s.physical_fit.scale(), 1.);
    let gap = s.physical_fit.current_pose().unwrap().min_clearance_mm;
    s.set_fit_display(FitDisplay::Nominal);
    assert_eq!(s.physical_fit.frame_index(), 12);
    assert!(gap > s.physical_fit.current_pose().unwrap().min_clearance_mm);
    assert_eq!(s.engineering_fingerprint(), revision);
    s.apply_fit_plan().unwrap();
    wait_for(&mut s, ready);
    assert_eq!(
        s.physical_fit.active_yield_pct,
        after,
        "{}",
        s.engineering_error()
    );
    assert!(after > before);
    assert!(s.fit_offer().0.contains("复测符合试算"), "{:?}", s.fit_offer());
    assert!(!s.fit_offer().1 && s.apply_fit_plan().is_err());
    let digest = |s: &StudioState| {
        solid_geometry::dfm::digest(
            &spatial::triangles(s.graph.as_ref().unwrap().part_by_id(&id).unwrap()).unwrap(),
        )
    };
    assert_eq!(digest(&s), expected);
    let changed = s.engineering_fingerprint();
    assert_ne!(revision, changed);
    assert!(s.undo_engineering_change());
    assert_eq!(s.engineering_fingerprint(), revision);
    assert_ne!(digest(&s), expected);
    assert!(s.redo_engineering_change());
    assert_eq!(s.engineering_fingerprint(), changed);
    s.save_snapshot("fit").unwrap();
    wait_for(&mut s, |s| !s.saving());
    s.request_close_or_switch(PendingCloseAction::CloseToHub);
    s.open_project_dir(&dir).unwrap();
    wait_for(&mut s, |s| s.engine_ready());
    assert_eq!(s.engineering_fingerprint(), changed);
    assert_eq!(digest(&s), expected);
    s.selected_part_id = id.clone();
    s.toggle_allowance().unwrap();
    s.request_fit();
    wait_for(&mut s, ready);
    assert!(s.fit_offer().1);
    s.assign(&id, ProcessKind::Fdm, DecisionState::Committed, false)
        .unwrap();
    assert!(s.apply_fit_plan().is_err());
    s.request_fit();
    wait_for(&mut s, ready);
    assert!(!s.fit_offer().1 && s.fit_offer().0.contains("定型"));
    s.assign(&id, ProcessKind::Fdm, DecisionState::Pending, false)
        .unwrap();
    s.select_brush(Region::Interface);
    s.drop_spatial_comment_pin(&id, [plan.rules[0].before_mm, 7., 6.], None);
    assert_eq!(s.datum_lock.pins.len(), 1);
    let locked = s.engineering_fingerprint();
    s.request_fit();
    wait_for(&mut s, ready);
    assert!(
        !s.fit_offer().1 && s.fit_offer().0.contains("冻结"),
        "{:?}",
        s.fit_offer()
    );
    assert!(s.apply_fit_plan().is_err());
    assert_ne!(digest(&s), expected);
    assert_eq!(s.engineering_fingerprint(), locked);
}

#[test]
fn custom_unit_partition_survives_quantity_change_undo_reopen_and_bom() {
    let src = component_boxes(
        "product-groups",
        (0..3).map(|i| (36. * i as f32, [30., 18., 4.])).collect(),
    );
    let mut s = StudioState::new();
    let dir = s.create_new_project_from_source(Some(&src)).unwrap();
    wait_for(&mut s, |s| {
        s.active_project_dir.is_some() && s.engine_ready() && !s.saving()
    });
    let ids = s
        .graph
        .as_ref()
        .unwrap()
        .parts
        .iter()
        .map(|p| p.part_id.clone())
        .collect::<Vec<_>>();
    let selected = [ids[0].clone(), ids[2].clone()].into_iter().collect();
    let before = s.engineering_fingerprint();
    assert!(s.regroup(&selected, "=invalid", true, false).is_err());
    assert_eq!(s.engineering_fingerprint(), before);
    s.regroup(&selected, "内架", true, false).unwrap();
    let expected = s.engineering_fingerprint();
    assert_ne!(expected, before);
    assert!(s.regroup(&selected, "", false, true).is_err());
    assert_eq!(s.engineering_fingerprint(), expected);
    assert!(s.undo_engineering_change());
    assert_eq!(s.engineering_fingerprint(), before);
    assert!(s.redo_engineering_change());
    assert_eq!(s.engineering_fingerprint(), expected);
    s.set_global_batch(5000);
    assert_eq!(
        s.assign(&ids[2], ProcessKind::SlsMjf, DecisionState::Exploring, false),
        Some(2)
    );
    let receipt = s.engineering_fingerprint();
    s.save_active_project_verified().unwrap();
    wait_for(&mut s, |s| !s.saving());
    s.close_active_project();
    s.open_project_dir(&dir).unwrap();
    wait_for(&mut s, |s| s.engine_ready());
    assert_eq!(s.engineering_fingerprint(), receipt);
    let g = s.graph.as_ref().unwrap();
    let u = g.units.iter().find(|u| u.display_name == "内架").unwrap();
    assert!(u.locked_indivisible);
    assert_eq!(u.part_ids, vec![ids[0].clone(), ids[2].clone()]);
    assert_ne!(g.parts[1].unit_id, u.unit_id);
    assert_eq!(g.parts[1].assigned_process, ProcessKind::Fdm);
    assert_eq!(g.units.len(), 2);
    let mut layout = groups::membership(g);
    layout[0].parts.push(ids[0].clone());
    assert!(groups::restore(g, &layout).is_err());
    s.export_atomic_units();
    wait_for(&mut s, |s| !s.exporting_in_progress);
    let d = s
        .last_delivery
        .as_ref()
        .unwrap_or_else(|| panic!("{}", s.status_toast));
    let m: Value = serde_json::from_slice(&fs::read(&d.manifest_path).unwrap()).unwrap();
    assert_eq!(m["batch_qty"], 5000);
    let issued = m["units"]
        .as_array()
        .unwrap()
        .iter()
        .find(|v| v["display_name"] == "内架")
        .unwrap();
    assert_eq!(issued["locked_indivisible"], true);
    assert_eq!(issued["part_ids"], serde_json::json!([ids[0], ids[2]]));
    assert_eq!(m["part_processes"][&ids[1]], "fdm");
    assert_eq!(m["part_processes"][&ids[2]], "sls_mjf");
    s.select_unit(issued["unit_id"].as_str().unwrap());
    s.toggle_active_unit_lock();
    s.regroup(&selected, "", false, true).unwrap();
    assert_eq!(s.graph.as_ref().unwrap().units.len(), 3);
    assert!(s.delivery_stale);
}

#[test]
fn fdm_preview_cancellation_retry_and_cache_are_bound_to_the_active_request() {
    let mut s = StudioState::new();
    s.load_cad_path(&fixture("fdm-cancel", [36., 28., 8.], None)).unwrap();
    let id = s.selected_part_id.clone();
    s.enter_adapt_process(AdaptProcess::Fdm, Some(&id));
    let gen = s.slice_gen;
    let key = s.active_fdm_key.clone().unwrap();
    assert!(matches!(s.fdm_preview(), FdmPreview::Running(_)));
    s.toggle_sim_play();
    assert!(!s.move_playing);
    s.dispatch_fdm_slice_for_active_part();
    assert_eq!(s.slice_gen, gen, "retry must not restart an identical running request");
    assert!(s.handle_fab_event(FabWorkEvent::Stage { gen, stage: solid_fab::SliceStage::Planning }));
    assert_eq!(s.fdm_stage_label(), "规划刀路");
    s.stop_fdm_preview();
    assert!(matches!(s.fdm_preview(), FdmPreview::Idle));
    assert!(!s.slicing_in_progress() && s.active_fdm_key.is_none());
    s.fdm_review_action();
    assert_ne!(s.slice_gen, gen);
    assert!(!s.handle_fab_event(FabWorkEvent::Stage { gen, stage: solid_fab::SliceStage::Writing }));
    assert_eq!(s.fdm_stage_label(), "检查网格");
    assert!(!s.handle_fab_event(FabWorkEvent::SliceDone {
        gen, cache_key: key, part_id: id.clone(), result: Err("stale failure".into())
    }));
    assert!(matches!(s.fdm_preview(), FdmPreview::Running(_)));
    s.wait_for_pending_fab_jobs();
    assert!(s.current_fdm_slice(), "{}", s.status_toast);
    s.stop_fdm_preview();
    assert!(s.current_fdm_slice(), "a late stop must leave the finished preview alone");
    s.toggle_sim_play();
    assert!(s.move_playing);
    let mesh = s.active_part().unwrap().meshbin_path.clone();
    s.graph.as_mut().unwrap().parts[0].meshbin_path = format!("{mesh}.missing");
    s.dispatch_fdm_slice_for_active_part();
    s.push_receipt("另一项操作");
    assert!(matches!(s.fdm_preview(), FdmPreview::Failed(e) if e.contains("网格")));
    assert!(!s.move_playing && s.active_beads.is_none() && s.active_fdm_key.is_none());
    s.graph.as_mut().unwrap().parts[0].meshbin_path = mesh;
    s.fdm_review_action();
    assert!(s.current_fdm_slice() && !s.move_playing, "cached retry did not clear the failure");
}

#[test]
fn fdm_cache_keeps_a_recalled_path_across_the_ninth_profile() {
    let mut s = StudioState::new();
    s.load_cad_path(&fixture("fdm-cache-window", [12., 8., 2.], None)).unwrap();
    let id = s.selected_part_id.clone();
    s.enter_adapt_process(AdaptProcess::Fdm, Some(&id));
    s.wait_for_pending_fab_jobs();
    let mut keys = Vec::new();
    for percent in 11..=18 {
        s.reslice_active_node(percent as f32, "gyroid");
        s.wait_for_pending_fab_jobs();
        let key = s.active_fdm_key.clone().unwrap();
        assert!(s.current_fdm_slice() && !keys.contains(&key));
        assert_eq!(s.active_slice_summary.as_ref().unwrap().infill_pct, percent as f32);
        keys.push(key);
    }
    let first = s.slice_cache.get(&keys[0]).unwrap().0.segments.clone();
    s.reslice_active_node(11., "gyroid");
    assert!(s.current_fdm_slice(), "recall should not start another worker");
    assert!(std::sync::Arc::ptr_eq(&first, &s.active_beads.as_ref().unwrap().segments));
    s.reslice_active_node(19., "gyroid");
    s.wait_for_pending_fab_jobs();
    assert!(s.current_fdm_slice());
    assert!(s.slice_cache.get(&keys[1]).is_none());
    for i in [0, 2, 3, 4, 5, 6, 7] {
        assert!(s.slice_cache.get(&keys[i]).is_some(), "evicted profile {i}");
    }
    s.reslice_active_node(11., "gyroid");
    assert!(std::sync::Arc::ptr_eq(&first, &s.active_beads.as_ref().unwrap().segments));
}

#[test]
fn fdm_preview_reports_worker_failure_without_stale_playback() {
    let mut s = StudioState::new();
    s.load_cad_path(&fixture("fdm-limit", [300., 21., 4.], None)).unwrap();
    let id = s.selected_part_id.clone();
    s.enter_adapt_process(AdaptProcess::Fdm, Some(&id));
    wait_for(&mut s, |s| !s.slicing_in_progress());
    s.push_receipt("另一项操作");
    assert!(matches!(s.fdm_preview(), FdmPreview::Failed(e) if e.contains("256")));
    s.toggle_sim_play();
    assert!(!s.move_playing && !s.current_fdm_slice());
    s.enter_import_stage();
    assert!(matches!(s.fdm_preview(), FdmPreview::Idle));
}

#[test]
fn open_visual_allows_portable_inspection_only_and_binds_collision_assets() {
    let stl = fixture("open-inspection", [30., 18., 4.], None);
    let proxy = stl.with_file_name("body.stl");
    fs::copy(&stl, &proxy).unwrap();
    let mut bytes = fs::read(&stl).unwrap();
    bytes[80..84].copy_from_slice(&11_u32.to_le_bytes());
    bytes.truncate(84 + 11 * 50);
    fs::write(&stl, bytes).unwrap();
    let src = stl.with_file_name("model.urdf");
    fs::write(
        &src,
        r#"<robot name="fixture"><link name="panel">
        <visual><geometry><mesh filename="part.stl" scale=".001 .001 .001"/></geometry></visual>
        <collision><geometry><mesh filename="body.stl" scale=".001 .001 .001"/></geometry></collision>
        </link></robot>"#,
    )
    .unwrap();
    let mut s = StudioState::new();
    let dir = s.create_new_project_from_source(Some(&src)).unwrap();
    wait_for(&mut s, |s| {
        s.active_project_dir.is_some() && s.engine_ready() && !s.saving()
    });
    assert_eq!(s.graph.as_ref().unwrap().invalid_solids(), 1);
    let id = s.selected_part_id.clone();
    s.enter_adapt_process(AdaptProcess::Fdm, Some(&id));
    assert!(!s.slicing_in_progress() && s.active_fdm_key.is_none() && s.active_beads.is_none());
    assert!(matches!(s.fdm_preview(), FdmPreview::Blocked(Some(3))));
    s.toggle_sim_play();
    assert!(!s.move_playing);
    let previous = s.engineering_fingerprint();
    s.fdm_review_action();
    assert!(s.current_section().is_some());
    s.move_section(SectionAxis::Y, 0.35, true, true);
    assert_eq!(s.current_section().unwrap().axis, SectionAxis::Y);
    s.fdm_review_action();
    assert!(s.current_section().is_none() && s.inspecting().is_none());
    assert_eq!(s.selected_part_id, id);
    assert_eq!(s.engineering_fingerprint(), previous);
    s.commit_active_node();
    assert!(s.status_toast.contains("暂停切片"), "{}", s.status_toast);
    s.dispatch_sla_slice_for_active_part();
    assert!(
        !s.sla_slicing_in_progress && s.active_sla_stack.is_none() && s.sla.slice_error.contains("暂停切片")
    );
    let before = s.engineering_fingerprint();
    s.commit_all_parts_for_release();
    assert!(!s.reviewing_prints());
    assert_eq!(s.engineering_fingerprint(), before);
    s.export_atomic_units();
    wait_for(&mut s, |s| !s.exporting_in_progress);
    let d = s
        .last_delivery
        .as_ref()
        .unwrap_or_else(|| panic!("{}", s.status_toast));
    let m: Value = serde_json::from_slice(&fs::read(&d.manifest_path).unwrap()).unwrap();
    assert_eq!(m["inspection_only"], true);
    assert_eq!(m["geometry"]["panel"]["unpaired_or_inconsistent_edges"], 3);
    assert_eq!(m["geometry"]["panel"]["volume_cm3"], Value::Null);
    assert_eq!(m["release_gates"][6]["passed"], false);
    assert!(!d.all_validated && d.archive.is_none() && !s.can_release_production_pack().0);
    assert!(m["files"]
        .as_array()
        .unwrap()
        .iter()
        .all(|f| matches!(f["category"].as_str(), Some("assembly" | "bom"))));
    let packaged = d.out_dir.join("07_assembly/robot/fixture.urdf");
    assert_eq!(
        solid_ingest::assembly::referenced_files(&packaged).unwrap().len(),
        2
    );
    s.close_active_project();
    for file in [&stl, &src, &proxy] {
        fs::remove_file(file).unwrap()
    }
    s.open_project_dir(&dir).unwrap();
    wait_for(&mut s, |s| s.engine_ready());
    assert_eq!(s.engineering_fingerprint(), before);
    assert_eq!(s.graph.as_ref().unwrap().invalid_solids(), 1);
    assert_eq!(
        solid_ingest::assembly::referenced_files(Path::new(&s.graph.as_ref().unwrap().source_path))
            .unwrap()
            .len(),
        2
    );
}

#[test]
fn robot_requirements_are_reproducible_and_simulation_is_a_fresh_local_copy() {
    use solid_ingest::assembly::criteria::Verdict;
    use std::time::Duration;
    let mesh = fixture("criteria", [22., 18., 8.], None);
    let src = mesh.with_file_name("elbow.urdf");
    fs::write(&src,r#"<robot name="elbow">
      <link name="base"/><link name="datum"/><link name="tcp"/>
      <link name="lever"><visual><geometry><mesh filename="part.stl" scale=".001 .001 .001"/></geometry></visual></link>
      <joint name="dat" type="fixed"><parent link="base"/><child link="datum"/><origin xyz="0 .20 0"/></joint>
      <joint name="rot" type="revolute"><parent link="base"/><child link="lever"/>
          <axis xyz="0 0 1"/><limit lower="-1.2" upper="1.2" velocity="1" effort="1"/></joint>
      <joint name="end" type="fixed"><parent link="lever"/><child link="tcp"/><origin xyz=".023 0 0"/></joint>
    </robot>"#).unwrap();
    let mut s = StudioState::new();
    let dir = s.create_new_project_from_source(Some(&src)).unwrap();
    wait_for(&mut s, |s| {
        s.engine_ready() && s.active_project_dir.is_some() && !s.saving()
    });
    let base = s.engineering_fingerprint();
    let profile = mesh.with_file_name("custom.json");
    let mut config = serde_json::json!({"schema":1,"version":3,"name":"elbow load case",
        "source_sha256":s.workspace.source_sha256,
        "mount":{"pivots":["dat","rot"],"span_mm":200,"tolerance_um":0},
        "protected_links":["lever"],"arms":[{"joints":["rot"],"tool":"end","min_travel_deg":170,
            "reference":"calibrated radius","min_reach_um":22000}],
        "full_extension":{"min_payload_g":150,"max_deflection_um":500},
        "purchases":[{"spec":"nut","quantity":3,"members":[]}]});
    for bad in ["unknown", "twice", "model", "joint", "empty"] {
        let mut v = config.clone();
        match bad {
            "unknown" => v["purchases"][0]["members"] = serde_json::json!(["spare"]),
            "twice" => v["purchases"][0]["members"] = serde_json::json!(["lever", "lever"]),
            "model" => v["source_sha256"] = serde_json::json!("f".repeat(64)),
            "joint" => v["arms"][0]["joints"] = serde_json::json!(["dat"]),
            _ => v["name"] = serde_json::json!(""),
        }
        fs::write(&profile, v.to_string()).unwrap();
        assert!(s.change_criteria(&profile).is_err());
        assert_eq!(s.engineering_fingerprint(), base);
    }
    fs::write(&profile, config.to_string()).unwrap();
    s.change_criteria(&profile).unwrap();
    let applied = s.engineering_fingerprint();
    assert_ne!(applied, base);
    assert!(s.undo_engineering_change());
    assert_eq!(s.engineering_fingerprint(), base);
    assert!(s.redo_engineering_change());
    assert_eq!(s.engineering_fingerprint(), applied);
    s.save_active_project_verified().unwrap();
    wait_for(&mut s, |s| !s.saving());
    assert!(s.last_save_error.is_empty(), "{}", s.last_save_error);
    config["version"] = serde_json::json!(4);
    fs::write(&profile, config.to_string()).unwrap();
    s.open_project_dir(&dir).unwrap();
    wait_for(&mut s, |s| s.engine_ready());
    assert_eq!(s.workspace.criteria.as_ref().unwrap().version, 3);
    assert_eq!(s.engineering_fingerprint(), applied);
    s.export_atomic_units();
    wait_for(&mut s, |s| !s.exporting_in_progress);
    let d = s
        .last_delivery
        .as_ref()
        .unwrap_or_else(|| panic!("{}", s.status_toast));
    let r = d.acceptance.as_ref().unwrap();
    assert_eq!((r.failed, r.unverified, r.passed), (1, 2, false));
    assert_eq!(
        r.checks
            .iter()
            .find(|c| c.kind == "kinematic_reach")
            .unwrap()
            .status,
        Verdict::Passed
    );
    assert_eq!(
        r.checks.iter().find(|c| c.kind == "mount").unwrap().status,
        Verdict::Passed
    );
    assert!(!d.gates[4].1 && d.archive.is_none());
    let robot = d.out_dir.join("07_assembly/robot/elbow.urdf");
    let original = fs::read(&robot).unwrap();
    let destination = mesh.with_file_name("handoff");
    fs::create_dir_all(&destination).unwrap();
    let start = |s: &StudioState| {
        s.begin_handoff(Some(destination.clone()))
            .unwrap()
            .recv_timeout(Duration::from_secs(12))
            .unwrap()
    };
    let prepared = start(&s).unwrap();
    s.change_criteria(&profile).unwrap();
    assert!(s.finish_handoff(prepared).is_err());
    assert_eq!(fs::read_dir(&destination).unwrap().count(), 0);
    assert!(s.undo_engineering_change());
    s.export_atomic_units();
    wait_for(&mut s, |s| !s.exporting_in_progress);
    let robot = s
        .last_delivery
        .as_ref()
        .unwrap()
        .out_dir
        .join("07_assembly/robot/elbow.urdf");
    let new = s.finish_handoff(start(&s).unwrap()).unwrap();
    assert_eq!(fs::read(new).unwrap(), original);
    let new = s.finish_handoff(start(&s).unwrap()).unwrap();
    assert!(new.is_file());
    let mut changed = original.clone();
    changed[4] ^= 1;
    fs::write(&robot, changed).unwrap();
    assert!(start(&s).is_err());
    assert_eq!(fs::read(new).unwrap(), original);
    assert_eq!(fs::read_dir(&destination).unwrap().count(), 2);
}

#[path = "regression/review.rs"]
mod review;
