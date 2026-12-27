use super::*;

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
    // Keep the retired parent outside the project root in this test's own
    // input directory, also when the same JIT workspace is exercised twice.
    let retired = src.with_file_name("retired");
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
    fs::rename(&dir, retired).unwrap();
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
fn offline_model_fails_export_and_analysis_without_waiting_and_can_reconnect() {
    let path = fixture("offline-retry", [40., 15., 10.], None);
    let mut state = StudioState::new();
    wait_for(&mut state, |s| s.octos_bridge.mcp_connected);
    // The worker has already stopped before restore clears all per-project
    // errors. No later disconnect event can clear a queued operation.
    state.octos_bridge.shutdown();
    state.load_cad_path(&path).unwrap();
    assert!(state.graph.is_some());
    assert!(!state.engine_ready() && state.can_retry_engine());
    assert!(!state.workspace.loading && !state.workspace.engine_error.is_empty());
    state.export_atomic_units();
    assert!(!state.exporting_in_progress && state.last_delivery.is_none());
    assert!(state.delivery_stale);
    assert!(state.status_toast.contains(&state.workspace.engine_error));
    state.request_advisor_mix();
    assert!(!state.engineering_pending(engineering::ADVISE));
    assert_eq!(state.engineering_error(), state.workspace.engine_error);
    assert!(!state.poll_analyses() && !state.poll_delivery());

    state.retry_engine();
    wait_for(&mut state, |s| s.engine_ready());
    assert!(state.workspace.engine_error.is_empty() && !state.can_retry_engine());
    state.request_advisor_mix();
    wait_for(&mut state, |s| !s.engineering_pending(engineering::ADVISE));
    assert!(state.current_report(engineering::ADVISE).is_some(), "{}", state.status_toast);
    assert!(state.last_delivery.is_none());
}
