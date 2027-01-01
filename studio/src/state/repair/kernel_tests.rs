use super::*;
use crate::cad_loader;
use crate::model::{AssemblyGraph, PartNode, ProcessKind};
use crate::state::{ChatMessage, StudioState};

fn box_mesh() -> Vec<Triangle> {
    solid_ingest::assembly::make_box_triangles([20., 20., 20.])
        .into_iter()
        .map(|face| face.map(|p| p.map(|x| x as f32)))
        .collect()
}

fn wait(st: &mut StudioState) {
    let start = std::time::Instant::now();
    while st.phase7.job_active {
        st.poll_async_job();
        assert!(
            start.elapsed() < Duration::from_secs(110),
            "{}",
            st.last_dcad_summary
        );
        std::thread::sleep(Duration::from_millis(15));
    }
}

#[test]
fn repair_hot_reload_keeps_the_document_and_recovers_from_bad_source() {
    // Only run this end-to-end test inside the launcher's isolated overlay.
    if std::env::var_os("SOLID_ISOLATED_WORKSPACE").is_none() {
        return;
    }
    let mut dev = Development::runtime().expect("missing JIT runtime");
    let root = std::env::temp_dir().join(format!("repair-reload-{}", std::process::id()));
    let files = repair_sources(&dev.source).unwrap();
    dev.source = root.join("src");
    for (path, source) in files {
        let dest = dev.source.join(path);
        fs::create_dir_all(dest.parent().unwrap()).unwrap();
        fs::write(dest, source).unwrap();
    }
    let source = dev.source.join("repair/precision.rs");
    let original = fs::read_to_string(&source).unwrap();
    let revision = |tag: &str| {
        let edited = original.replace("自适应缝合上限", &format!("{tag} 自适应缝合上限"));
        assert_ne!(edited, original);
        fs::write(&source, edited).unwrap();
    };
    let mut mesh = box_mesh();
    mesh[0].swap(1, 2);
    let input = root.join("flipped.meshbin");
    cad_loader::triangles_to_trimesh(&mesh)
        .write_meshbin(&input)
        .unwrap();
    let mut st = StudioState::new();
    st.repair_development = Some(dev.clone());
    st.graph = Some(AssemblyGraph {
        units: vec![crate::model::ManufacturingUnit {
            unit_id: "unit".into(),
            display_name: "unit".into(),
            process: ProcessKind::Fdm,
            part_ids: vec!["probe".into()],
            total_count: 1,
            ..Default::default()
        }],
        parts: vec![PartNode {
            unit_id: "unit".into(),
            part_id: "probe".to_owned(),
            assigned_process: ProcessKind::Fdm,
            meshbin_path: input.display().to_string(),
            metrics: cad_loader::compute_part_metrics(&mesh, "probe", None),
            ..Default::default()
        }],
        bbox_min_mm: [-10.; 3],
        bbox_max_mm: [10.; 3],
        ..Default::default()
    });
    st.selected_part_id = "probe".into();
    st.cam_yaw = 0.73;
    st.cam_pitch = 0.32;
    st.cam_distance = 3.2;
    st.cam_pan_x = 0.66;
    st.cam_pan_y = -0.12;
    st.graph.as_mut().unwrap().peel_factor = 0.3;
    st.chat.push(ChatMessage {
        from_user: true,
        speaker: None,
        text: "keep this conversation".into(),
    });
    st.push_undo_snapshot();
    st.record_journal("human", "before", "original action", serde_json::json!({}));
    let initial = std::process::id();
    let unchanged = |st: &StudioState| {
        assert_eq!(initial, std::process::id());
        assert_eq!(st.selected_part_id, "probe");
        assert_eq!(
            [
                st.cam_yaw,
                st.cam_pitch,
                st.cam_distance,
                st.cam_pan_x,
                st.cam_pan_y,
                st.graph.as_ref().unwrap().peel_factor
            ],
            [0.73, 0.32, 3.2, 0.66, -0.12, 0.3]
        );
        assert_eq!(st.chat.last().unwrap().text, "keep this conversation");
        assert_eq!(st.phase9.action_journal[0].action, "before");
        assert_eq!(st.graph.as_ref().unwrap().parts.len(), 1);
    };
    assert!(dev.prepare().unwrap().1.is_none());
    revision("revision_A");
    st.check_repair_kernel_async().unwrap();
    wait(&mut st);
    assert!(
        st.repair_kernel_status.contains("JIT "),
        "{}",
        st.last_dcad_summary
    );
    unchanged(&st);
    assert_eq!(st.undo_stack.len(), 1);
    assert_eq!(st.phase9.action_journal.len(), 1);
    assert_eq!(st.read_part_triangles("probe").unwrap(), mesh);
    st.start_repair_all_async().unwrap();
    wait(&mut st);
    let job = st.phase9.action_journal.last().unwrap();
    assert!(
        job.args["entries"].to_string().contains("revision_A"),
        "{}",
        st.last_dcad_summary
    );
    let version_a = job.args["kernel_version"].as_str().unwrap().to_owned();
    assert!(version_a.starts_with("JIT "));
    assert_eq!(st.undo_stack.len(), 2);
    unchanged(&st);
    assert!(st.undo_engineering_change());
    assert_eq!(st.read_part_triangles("probe").unwrap(), mesh);

    // A save during a batch must only affect the NEXT batch. Simulate a
    // document change between staging and delivery of this result too.
    let epoch = st.octos_bridge.project_epoch;
    let probe = ("probe".to_owned(), input.display().to_string(), repair::RepairProcess::Fdm);
    let opts = RepairOptions {
        strategy: RepairStrategy::Precision,
        ..Default::default()
    };
    let mut processed = 0;
    let pinned = super::super::prepare_batch(
        &[probe.clone(), probe],
        ([-10.; 3], [10.; 3]),
        &opts,
        Some(&dev),
        &AtomicBool::new(false),
        || {
            processed += 1;
            if processed == 1 {
                fs::write(&source, "fn incomplete(]").unwrap();
            }
        },
    )
    .unwrap();
    assert_eq!(pinned.version.as_deref(), Some(version_a.as_str()));
    assert_eq!(pinned.staged.len(), 2);
    for item in &pinned.staged {
        assert!(item.entry.steps_applied.join(" ").contains("revision_A"));
    }
    st.octos_bridge.cancel_and_bump_epoch();
    st.apply_staged_async_repairs(2, epoch, Ok(pinned));
    assert_eq!(st.undo_stack.len(), 1);
    assert_eq!(st.redo_stack.len(), 1);
    assert_eq!(st.read_part_triangles("probe").unwrap(), mesh);
    unchanged(&st);

    st.start_repair_all_async().unwrap();
    wait(&mut st);
    assert!(
        st.last_dcad_summary.contains("加载失败"),
        "{}",
        st.last_dcad_summary
    );
    assert_eq!(st.undo_stack.len(), 1);
    assert_eq!(st.redo_stack.len(), 1);
    assert_eq!(st.read_part_triangles("probe").unwrap(), mesh);
    revision("revision_B");
    let batch = st.repair_all_invalid_solids().unwrap();
    assert_ne!(batch.kernel_version.as_deref(), Some(version_a.as_str()));
    assert_eq!(batch.repaired_count, 1);
    assert!(batch.entries[0]
        .steps_applied
        .join(" ")
        .contains("revision_B"));
    assert_eq!(st.undo_stack.len(), 2);
    unchanged(&st);
    assert!(st.undo_engineering_change());
    fs::write(&source, original).unwrap();
    assert!(dev.prepare().unwrap().1.is_none());
    assert!(st.redo_engineering_change());
    assert_eq!(st.graph.as_ref().unwrap().invalid_solids(), 0);
}

#[test]
fn repair_hot_reload_rechecks_geometry_in_the_host() {
    let mesh = box_mesh();
    let opts = RepairOptions {
        strategy: RepairStrategy::Precision,
        ..Default::default()
    };
    let mut bad = repair::repair_mesh(&mesh, opts.clone()).unwrap();
    bad.method = "precision_sheet".into();
    assert!(repair::recheck_repair(&mesh, &opts, &mut bad).is_err());
    bad.method = "precision".into();
    for p in bad.triangles.iter_mut().flatten() {
        p[0] += 1.;
    }
    assert!(repair::recheck_repair(&mesh, &opts, &mut bad)
        .unwrap_err()
        .contains("偏差超限"));
    bad.triangles.pop();
    assert!(repair::recheck_repair(&mesh, &opts, &mut bad)
        .unwrap_err()
        .contains("水密"));
}
