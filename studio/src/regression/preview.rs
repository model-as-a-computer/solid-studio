use super::*;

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
