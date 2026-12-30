use super::*;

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
fn l1_groups_chassis_leaves_steps_siblings_and_drills_without_dead_spin() {
    let path = fixture("chassis-l1", [20., 14., 8.], None).with_file_name("robot.urdf");
    let doc = r#"<robot name="dual_arm_bot">
  <link name="base_link"><visual><geometry><mesh filename="part.stl" scale=".001 .001 .001"/></geometry></visual></link>
  <link name="base_cover"><visual><geometry><mesh filename="part.stl" scale=".001 .001 .001"/></geometry></visual></link>
  <link name="cross_beams"><visual><geometry><mesh filename="part.stl" scale=".001 .001 .001"/></geometry></visual></link>
  <link name="head_mount"><visual><geometry><mesh filename="part.stl" scale=".001 .001 .001"/></geometry></visual></link>
  <link name="head_pan"><visual><geometry><mesh filename="part.stl" scale=".001 .001 .001"/></geometry></visual></link>
  <link name="left_shoulder"><visual><geometry><mesh filename="part.stl" scale=".001 .001 .001"/></geometry></visual></link>
  <link name="left_arm"><visual><geometry><mesh filename="part.stl" scale=".001 .001 .001"/></geometry></visual></link>
  <link name="right_shoulder"><visual><geometry><mesh filename="part.stl" scale=".001 .001 .001"/></geometry></visual></link>
  <link name="right_arm"><visual><geometry><mesh filename="part.stl" scale=".001 .001 .001"/></geometry></visual></link>
  <joint type="fixed" name="j_cover"><parent link="base_link"/><child link="base_cover"/><origin xyz="0 0 .015"/></joint>
  <joint type="fixed" name="j_beams"><parent link="base_link"/><child link="cross_beams"/><origin xyz="0 0 .008"/></joint>
  <joint type="fixed" name="j_head"><parent link="base_link"/><child link="head_mount"/><origin xyz="0 0 .030"/></joint>
  <joint type="revolute" name="j_pan"><parent link="head_mount"/><child link="head_pan"/><origin xyz="0 0 .015"/><limit lower="-1" upper="1" effort="1" velocity="1"/></joint>
  <joint type="fixed" name="j_lsh"><parent link="base_link"/><child link="left_shoulder"/><origin xyz="0 .040 .015"/></joint>
  <joint type="revolute" name="j_larm"><parent link="left_shoulder"/><child link="left_arm"/><origin xyz="0 .025 0"/><limit lower="-1" upper="1" effort="1" velocity="1"/></joint>
  <joint type="fixed" name="j_rsh"><parent link="base_link"/><child link="right_shoulder"/><origin xyz="0 -.040 .015"/></joint>
  <joint type="revolute" name="j_rarm"><parent link="right_shoulder"/><child link="right_arm"/><origin xyz="0 -.025 0"/><limit lower="-1" upper="1" effort="1" velocity="1"/></joint>
</robot>"#;
    fs::write(&path, doc).unwrap();
    let mut s = StudioState::new();
    s.load_cad_path(&path).unwrap();
    wait_for(&mut s, |s| s.engine_ready());
    s.enter_import_stage();

    // 1. Drilling base_cover from L0 enters the 3-part chassis L1 branch (base_link + base_cover + cross_beams).
    s.drill_part("base_cover");
    wait_for(&mut s, |s| !s.brief.busy());
    let l1 = s.context();
    assert_eq!(l1.level, 1);
    assert_eq!(l1.ids.len(), 3, "{:?}", l1.ids);
    assert!(l1.ids.contains("base_link") && l1.ids.contains("base_cover") && l1.ids.contains("cross_beams"));
    assert_eq!(s.zoom_sibling_status(), Some((1, 4)));

    // 2. Sibling stepping cycles cleanly across all 4 robot subsystems (chassis, head, left arm, right arm).
    let mut visited = vec![s.context().title];
    for _ in 0..3 {
        s.step_zoom_sibling(1);
        wait_for(&mut s, |s| !s.brief.busy());
        visited.push(s.context().title);
    }
    assert_eq!(visited.len(), 4);
    assert!(visited.iter().any(|t| t.contains("base_link")));
    assert!(visited.iter().any(|t| t.contains("head_mount")));
    assert!(visited.iter().any(|t| t.contains("left_shoulder")));
    assert!(visited.iter().any(|t| t.contains("right_shoulder")));

    // 3. Clicking a ghost/sidebar part outside current L1 switches the L1 branch directly to it.
    s.switch_zoom_anchor("base_cover");
    wait_for(&mut s, |s| !s.brief.busy());
    assert_eq!(s.context().level, 1);
    assert!(s.context().ids.contains("base_cover") && s.context().ids.len() == 3);

    // 4. Double-clicking base_cover again skips redundant L2 and goes straight to L3 (1 part).
    s.drill_part("base_cover");
    wait_for(&mut s, |s| !s.brief.busy());
    assert_eq!(s.context().level, 3);
    assert_eq!(s.context().ids.len(), 1);
    assert!(s.context().ids.contains("base_cover"));

    // 5. Double-clicking once more at L3 opens 3 Adapt directly on base_cover!
    s.drill_part("base_cover");
    assert_eq!(s.top_stage, TopStage::Adapt);
    assert_eq!(s.selected_part_id, "base_cover");
}
