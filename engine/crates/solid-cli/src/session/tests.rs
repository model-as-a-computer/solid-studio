use crate::{study_files, EngineSession};
use solid_domain::{GatePoint, ProposalStatus, Stage, ViewportMode, ZoneKind, ZoomLevel};
use std::path::Path;

#[test]
fn engine_session_zones_and_proposal_state_transitions() {
    let mut s = EngineSession::adora_reference();
    let zones = s
        .update_zone(
            ZoneKind::Grow,
            vec!["left_shoulder".into(), "right_shoulder".into()],
            "@left_shoulder_mount".into(),
            "双侧轴承环强化".into(),
        )
        .unwrap();
    assert_eq!(s.viewport_mode, ViewportMode::Zones);
    assert!(zones
        .iter()
        .any(|z| z.anchor == "@left_shoulder_mount" && !z.locked));

    let g = s
        .review_proposal("prop_so102_shoulder_v4", "preview_ghost")
        .unwrap();
    assert_eq!(g.status, ProposalStatus::GhostPreview);
    assert!(g.temp_tab_active);

    let acc = s
        .review_proposal("prop_so102_shoulder_v4", "accept")
        .unwrap();
    assert_eq!(acc.status, ProposalStatus::Accepted);
    assert!(!acc.temp_tab_active);
    assert_eq!(s.active_stage, Stage::Tune);
    let ver_after_first = acc.version;
    let acc2 = s
        .review_proposal("prop_so102_shoulder_v4", "accept")
        .unwrap();
    assert_eq!(
        acc2.version, ver_after_first,
        "repeated accept must be idempotent"
    );
}

#[test]
fn blank_project_cannot_inherit_example_signoff_or_artifacts() {
    let scratch = study_files::StudyFiles::new().unwrap();
    let mut session = EngineSession::default();
    session
        .project_new("Blank", scratch.path(), "blank", false)
        .unwrap();
    let output = scratch.path().join("demo");
    assert!(session.deliver(output.to_str().unwrap(), None).is_err());
    assert!(session
        .dfm_apply_decision("m02_sliders", "alu_steel_insert")
        .is_err());
    assert!(session.snapshot_state().gates.is_empty());
    assert!(!output.exists());
    assert!(session.project_status().delivery_stale);
}

#[test]
fn engine_session_snapshot_state_is_consistent() {
    let s = EngineSession::adora_reference();
    let st = s.snapshot_state();
    assert_eq!(st.batch_volume, 200);
    assert_eq!(st.candidates.len(), 4);
    assert_eq!(st.gates.len(), 8);
    assert!((st.bom.unit_tco_cny - 1680.0).abs() < 1e-6);
    assert!((st.baseline_physics.tip_deflection_mm - 7.5).abs() < 0.25);
    assert_eq!(st.zoom.current_level, ZoomLevel::L0System);
}

#[test]
fn unpriced_custom_layout_and_preview_never_mutate_or_charge_the_reference() {
    let mut session = EngineSession::adora_reference();
    let gate = GatePoint {
        id: "A".into(),
        label: "first".into(),
        pos_mm: [0., 0., 12.],
        diameter_mm: 2.5,
        valve_delay_s: 0.,
    };
    for id in ["Prototype-1", "G1"] {
        let result = session
            .run_moldflow_fast("pc_abs", id, Some(vec![gate.clone()]), None, false)
            .unwrap();
        assert_eq!(result.price_basis, "custom_layout_unpriced");
        assert!(result.m02_piece_cost_cny.is_none() && result.robot_tco_cny.is_none());
        assert!(result.alu_7075_expected_shots.is_none() && result.m02_piece_delta_cny.is_none());
        assert_eq!(result.candidate_id, id);
    }
    let mut near = gate.clone();
    near.id = "B".into();
    assert!(session
        .run_moldflow_fast(
            "pc_abs",
            "Probe",
            Some(vec![gate.clone(), near]),
            None,
            false
        )
        .is_err());
    assert!(session
        .run_moldflow_fast("pc_abs", "G1", Some(vec![gate]), None, true)
        .is_err());
    assert_eq!(session.active_stage, Stage::Brief);
    assert!(session.model.moldflow_gate_id.is_none());
}

#[test]
fn reference_preview_isolation_failed_commits_and_unsigned_budget_roundtrip() {
    use std::fs;
    let scratch = study_files::StudyFiles::new().unwrap();
    let mut s = EngineSession::default();
    s.project_new("Unsigned", scratch.path(), "adora_nano", false)
        .unwrap();
    let root = s.projects.active_root().unwrap().to_path_buf();
    let before = serde_json::to_value(&s.projects.manifest).unwrap();
    let camera = |s: &mut EngineSession, id: &str| {
        s.viewport_control(Some("front"), None, None, Some(0.25), None, None, Some(id))
    };
    let drag = |s: &mut EngineSession, apply: bool| {
        s.moldflow_drag_gate("pc_abs", "G3", 2, None, Some([0., 18., 0.]), apply)
    };
    let a = drag(&mut s, false).unwrap().mfield_path.unwrap();
    let b = drag(&mut s, false).unwrap().mfield_path.unwrap();
    assert_ne!(a, b);
    for path in [a, b] {
        assert!(fs::metadata(&path).unwrap().len() > 100);
        fs::remove_file(&path).unwrap();
        fs::remove_dir(Path::new(&path).parent().unwrap()).unwrap();
    }
    assert!(camera(&mut s, "invalid").is_err());
    let log = root.join("agent_log/audit.jsonl");
    fs::rename(&log, scratch.path().join("audit-copy")).unwrap();
    fs::create_dir(&log).unwrap();
    assert!(camera(&mut s, "G3").is_err());
    assert!(drag(&mut s, true).is_err());
    assert_eq!(s.viewport.camera_preset, "iso");
    assert_eq!(s.active_stage, Stage::Brief);
    assert_eq!(serde_json::to_value(&s.projects.manifest).unwrap(), before);
    assert!(s.model.moldflow_gate_id.is_none());
    assert!(!root
        .join("03_tune/moldflow_3d_fields/m02_g3_field.mfield")
        .exists());
    fs::remove_dir(&log).unwrap();
    fs::rename(scratch.path().join("audit-copy"), &log).unwrap();
    camera(&mut s, "G2").unwrap();
    let changed = drag(&mut s, true).unwrap();
    let field = changed.mfield_path.unwrap();
    assert!(Path::new(&field).starts_with(&root) && Path::new(&field).is_file());
    s.project_save(None).unwrap();
    s.project_close(false, false).unwrap();
    assert_eq!(s.viewport.camera_preset, "iso");
    s.project_load(&root, false).unwrap();
    assert_eq!(s.viewport.camera_preset, "front");
    assert_eq!(s.viewport.candidate_id, "G3");
    assert_eq!(s.model.moldflow_gate_id.as_deref(), Some("G3"));
    assert!(!s.model.m02_confirmed);
    assert_eq!(s.model.compute_bom_ledger().unit_tco_cny, 1665.);
    let next = s
        .moldflow_drag_gate("pc_abs", "g3", 1, None, Some([0., 8., 0.]), true)
        .unwrap();
    assert_eq!(next.candidate.gates[1].pos_mm, changed.snapped_pos_mm);
    assert_eq!(next.before_clamping_ton, changed.after_clamping_ton);
    s.project_save(None).unwrap();
    s.project_new("Next", scratch.path(), "blank", false)
        .unwrap();
    assert_eq!(s.viewport.camera_preset, "iso");
    assert!(drag(&mut s, true).is_err());
    assert!(s.model.moldflow_gate_id.is_none());
}

#[test]
fn engine_session_zoom_and_moldflow_fast_linkage() {
    let mut s = EngineSession::adora_reference();
    let z2 = s
        .zoom_navigate(
            ZoomLevel::L2SubAssembly,
            Some("left_shoulder_assembly"),
            true,
            Some("V2"),
        )
        .unwrap();
    assert!(z2.fullscreen);
    assert!((z2.bubble_up_chain.l0_whole_robot_tco_cny - 1914.0).abs() < 1e-6);

    let g1 = s
        .run_moldflow_fast("pc_abs_pc345k", "G1", None, None, true)
        .unwrap();
    assert!((g1.m02_piece_cost_cny.unwrap() - 54.0).abs() < 1e-6);
    assert!((s.model.compute_bom_ledger().unit_tco_cny - 1666.0).abs() < 1e-6);
}

#[test]
fn assembly_previews_and_invalid_assignments_leave_live_prices_and_approvals_intact() {
    use solid_domain::{DecisionState, ProcessKind as K};
    let dir = study_files::StudyFiles::new().unwrap();
    let path = dir.path().join("rail.stl");
    solid_occt::dfm_mesh::write_binary_stl(
        &solid_ingest::assembly::make_box_triangles([300., 25., 10.]),
        &path,
    )
    .unwrap();
    let mut s = EngineSession::default();
    let model = s
        .cad_load_assembly(&path, 200, Some(dir.path()), None)
        .unwrap();
    let id = &model.assembly.parts[0].part_id;
    let before = serde_json::to_value(&s.assembly).unwrap();
    let cache = std::fs::read(&model.assembly_json_path).unwrap();
    let (quote, _, _, batch) = s.node_explore_options(id, Some(5000)).unwrap();
    assert_eq!(batch, 5000);
    assert_ne!(
        quote.selected_quote().unwrap().unit_cost_cny,
        model.assembly.parts[0]
            .selected_quote()
            .unwrap()
            .unit_cost_cny
    );
    assert!(s.node_explore_options("missing", Some(5000)).is_err());
    for kind in [K::Fdm, K::Sla, K::StandardHardware] {
        assert!(s
            .node_commit_decision(Some(id), None, kind, None, DecisionState::Committed)
            .is_err());
        assert!(s
            .assembly_group_atomic(Some("locked"), "locked", &[id.clone()], true, Some(kind))
            .is_err());
    }
    assert!(s
        .node_commit_decision(
            Some(id),
            None,
            K::Cnc,
            Some("pc_abs"),
            DecisionState::Committed
        )
        .is_err());
    assert_eq!(before, serde_json::to_value(&s.assembly).unwrap());
    assert_eq!(cache, std::fs::read(&model.assembly_json_path).unwrap());
    s.node_commit_decision(
        Some(id),
        None,
        K::Cnc,
        Some("al6061"),
        DecisionState::Committed,
    )
    .unwrap();
    assert_eq!(s.assembly.as_ref().unwrap().rollup.committed_parts, 1);
}

#[test]
fn member_study_open_panel_never_receives_a_production_price() {
    let scratch = study_files::StudyFiles::new().unwrap();
    let mut s = EngineSession::default();
    s.project_new("Panel", scratch.path(), "blank", false)
        .unwrap();
    let path = scratch.path().join("visor.stl");
    let mut faces = solid_ingest::assembly::make_box_triangles([40., 30., 10.]);
    faces.pop();
    solid_occt::dfm_mesh::write_binary_stl(&faces, &path).unwrap();
    let loaded = s.cad_load_assembly(&path, 200, None, None).unwrap();
    let a = &loaded.assembly;
    assert!(a.parts[0].options.is_empty());
    assert_eq!(a.rollup.unpriced_part_ids, vec!["visor"]);
    assert_eq!(a.rollup.total_unit_cost_cny, 0.);
    assert!(s.project_status().unit_tco_cny.is_none());
    let (p, u, _, qty) = s.node_explore_options("visor", None).unwrap();
    assert!(p.options.is_empty());
    let trial = s.member_study(&p, &u, qty).unwrap();
    assert_eq!(trial.budget_basis, "solid_stock");
    assert_eq!(trial.estimated_volume_cm3, Some(12.));
    assert!(trial.processes.iter().all(|r| r.unit_cost_cny.is_some()
        && r.difference_per_piece_cny.is_none()
        && r.geometry_block.is_some()));
    assert!(s.project_save(None).unwrap().studio_state.gates.is_empty());
    let dir = s.projects.active_root().unwrap().to_owned();
    s.project_close(false, false).unwrap();
    s.project_load(&dir, false).unwrap();
    assert!(s.project_status().unit_tco_cny.is_none());
}

#[test]
fn member_study_prices_a_shared_tool_once_and_restores_independent_costs() {
    use solid_domain::ProcessKind;
    let scratch = study_files::StudyFiles::new().unwrap();
    let root = scratch.path();
    let pair = root.join("clamp");
    std::fs::create_dir(&pair).unwrap();
    for (name, size) in [("jaw", [48., 30., 9.]), ("base", [63., 22., 11.])] {
        solid_occt::dfm_mesh::write_binary_stl(
            &solid_ingest::assembly::make_box_triangles(size),
            &pair.join(format!("{name}.stl")),
        )
        .unwrap();
    }
    let mut s = EngineSession::default();
    let asm = s
        .cad_load_assembly(&pair, 200, Some(&root.join("out")), None)
        .unwrap()
        .assembly;
    let ids: Vec<_> = asm.parts.iter().map(|p| p.part_id.clone()).collect();
    assert_eq!(ids.len(), 2);
    let quote = |s: &EngineSession, qty, shared| {
        let (part, unit, _, n) = s.node_explore_options(&ids[0], Some(qty)).unwrap();
        let trial = s.member_study(&part, &unit, n).unwrap();
        assert_eq!(trial.shared_tooling, shared);
        assert_eq!(trial.note.contains("共模"), shared);
        assert_eq!(trial.assignment_members.len(), if shared { 2 } else { 1 });
        let row = trial
            .processes
            .iter()
            .find(|p| p.process == ProcessKind::Mold)
            .unwrap();
        (
            row.unit_cost_cny.unwrap(),
            row.tooling_included_cny.unwrap(),
        )
    };
    let independent = quote(&s, 200, false);
    for lock in [true, true, false, true] {
        let (unit, _, total, _) = s
            .assembly_group_atomic(Some("clamp"), "Clamp", &ids, lock, Some(ProcessKind::Mold))
            .unwrap();
        let (cost, tool) = quote(&s, 200, lock);
        let factor = if lock { 0.68 } else { 1. };
        assert!((tool - independent.1 * factor).abs() < 0.011);
        let current = s.assembly.as_ref().unwrap().parts[0]
            .selected_quote()
            .unwrap();
        assert_eq!(
            (cost, tool),
            (current.unit_cost_cny, current.tooling_cost_cny)
        );
        assert_eq!(unit.tooling_cost_cny, total.total_tooling_cny);
        assert_eq!(unit.unit_cost_cny, total.total_unit_cost_cny);
        assert_eq!(quote(&s, 500, lock).1, tool);
        assert!(quote(&s, 500, lock).0 < cost);
        assert_eq!(quote(&s, 200, lock), (cost, tool));
        assert_eq!(s.assembly.as_ref().unwrap().batch_qty, 200);
    }
}

#[test]
fn neutral_session_survives_reference_switch_cad_reload_and_close() {
    use solid_occt::dfm_mesh::write_binary_stl;
    let scratch = study_files::StudyFiles::new().unwrap();
    let mut s = EngineSession::default();
    let st = s.snapshot_state();
    assert!(st.brief.intent_text.is_empty() && st.brief.constraints.servo_model.is_empty());
    assert!(st.zones.is_empty() && st.gates.is_empty() && st.candidates.is_empty());
    assert!(!st.dfm.all_resolved && !st.baseline_physics.deflection_pass);
    assert_eq!(st.baseline_physics.fracture_risk, "unassessed");
    assert!(s.model.process_overrides.is_empty() && s.adora_dir.as_os_str().is_empty());
    assert!(s
        .zoom_navigate(ZoomLevel::L3Part, Some("left_shoulder"), false, None)
        .is_err());
    assert!(s
        .run_moldflow_fast("pc_abs", "G1", None, None, false)
        .is_err());
    let ws = scratch.path();
    s.project_new("Demo", ws, "adora_nano", false).unwrap();
    assert_eq!(s.snapshot_state().gates.len(), 8);
    let sample = serde_json::to_value(&s.projects.manifest).unwrap();
    assert!(s.project_new("Unknown", ws, "misspelled", true).is_err());
    assert!(!ws.join("Unknown.solidproj").exists());
    assert!(s
        .cad_load_assembly(&ws.join("absent.stl"), 3, None, None)
        .is_err());
    assert_eq!(serde_json::to_value(&s.projects.manifest).unwrap(), sample);
    let path = ws.join("铰链.stl");
    write_binary_stl(
        &solid_ingest::assembly::make_box_triangles([58., 24., 9.]),
        &path,
    )
    .unwrap();
    let model = s.cad_load_assembly(&path, 3, None, Some("Hinge")).unwrap();
    let id = model.assembly.parts[0].part_id.clone();
    assert!(s.model.process_overrides.is_empty());
    assert!(s.zones.is_empty() && s.snapshot_state().gates.is_empty());
    assert!(s.require_reference().is_err() && s.project_status().delivery_stale);
    assert_eq!(s.snapshot_state().zoom.target_id, "Hinge");
    assert_eq!(s.snapshot_state().bom.batch_volume, 3);
    s.update_zone(
        ZoneKind::Preserve,
        vec![id.clone()],
        "@pin".into(),
        "留间隙".into(),
    )
    .unwrap();
    s.cad_load_assembly(&path, 7, None, Some("Hinge")).unwrap();
    assert_eq!(s.zones.len(), 1);
    s.zoom_navigate(ZoomLevel::L3Part, Some(&id), true, None)
        .unwrap();
    let saved = s.project_save(Some("Hinge")).unwrap();
    assert_eq!(saved.template, "blank");
    assert!(saved.studio_state.gates.is_empty());
    assert_eq!(saved.studio_state.zoom.target_id, id);
    assert!(saved.studio_state.zoom.fullscreen);
    assert!(saved.ui_compat["snapshot"].get("bom_arm_proc").is_none());
    assert!(saved.ui_compat["snapshot"].get("zone_scope").is_none());
    let project = s.projects.active_root().unwrap().to_owned();
    s.project_close(false, false).unwrap();
    assert!(s.assembly.is_none() && s.require_reference().is_err());
    assert!(s.snapshot_state().gates.is_empty() && s.zones.is_empty());
    s.project_load(&project, false).unwrap();
    let restored = s.snapshot_state();
    assert_eq!(restored.zoom.target_id, id);
    assert_eq!(restored.bom.batch_volume, 7);
    assert_eq!(restored.zones.len(), 1);
    assert!(restored.gates.is_empty());
    assert!(s
        .dfm_apply_decision("m02_sliders", "alu_steel_insert")
        .is_err());
    write_binary_stl(
        &solid_ingest::assembly::make_box_triangles([22., 7., 12.]),
        &path,
    )
    .unwrap();
    s.cad_load_assembly(&path, 7, None, Some("Jaw")).unwrap();
    assert!(s.zones.is_empty());
    assert_eq!(s.snapshot_state().zoom.target_id, "Jaw");
    for t in ["", "empty", " Blank ", "universal", "v3"] {
        let next = EngineSession::from_template(t, "Fixture", Some(1))
            .unwrap()
            .snapshot_state();
        assert_eq!(next.brief.project_name, "Fixture");
        assert_eq!(
            (
                next.batch_volume,
                next.dfm.batch_volume,
                next.bom.batch_volume
            ),
            (1, 1, 1)
        );
        assert!(next.candidates.is_empty());
    }
    assert!(EngineSession::from_template("blank", "One", Some(0)).is_err());
    assert!(EngineSession::from_template("new", "Other", None).is_err());
}
