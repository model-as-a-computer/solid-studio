use super::*;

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
    assert!(
        s.status_toast.contains("仅预览")
            && s.status_toast.contains("3 条异常边")
            && s.status_toast.contains("修复"),
        "{}",
        s.status_toast
    );
    assert_eq!(s.engineering_fingerprint(), previous);
    assert!(!s.slicing_in_progress() && !s.reviewing_prints() && s.print_proofs.is_empty());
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
    assert_eq!(m["unpriced_part_ids"], json!(["panel"]));
    assert!(m["inputs"]["settings"]["quotes"].get("panel").is_none());
    assert_eq!(s.graph.as_ref().unwrap().rollup.total_unit_cost_cny, 0.);
    let inspection = fs::read_to_string(d.out_dir.join("01_bom/inspection_only.csv")).unwrap();
    let fields:Vec<_> = inspection.lines().nth(1).unwrap().split(',').collect();
    assert!(fields[5..11].iter().all(|v|v.is_empty()) && fields[12].is_empty());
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
