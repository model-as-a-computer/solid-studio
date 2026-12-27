use crate::{study_files, EngineSession};
use solid_domain::{GatePoint, ProposalStatus, Stage, ViewportMode, ZoneKind, ZoomLevel};
use std::path::Path;

#[test]
fn engine_session_zones_and_proposal_state_transitions() {
    let mut s = EngineSession::default();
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
    let s = EngineSession::default();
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
    let mut session = EngineSession::default();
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
    let mut s = EngineSession::default();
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
