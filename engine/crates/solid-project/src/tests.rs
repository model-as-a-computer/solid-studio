use super::*;
use solid_dfm_tco::adora_reference::{default_proposal_snapshot, DfmTcoModel};
use solid_domain::{default_spatial_zones, DesignBrief, ViewportMode};
use solid_physics::adora_reference::solve_variant_physics;

fn sample_studio_state() -> StudioState {
    let model = DfmTcoModel::default();
    let baseline = solve_variant_physics("orig_10_31", 300.0, &model.constraints);
    let candidates = model.explore_pareto(300.0, 3.5);
    let zoom = model.zoom_scope(ZoomLevel::L0System, "adora_nano_robot", false, None);
    StudioState {
        active_stage: Stage::Tune,
        viewport_mode: ViewportMode::Dfm,
        batch_volume: 200,
        selected_plan_id: "plan_b".into(),
        brief: DesignBrief::default(),
        zones: default_spatial_zones(),
        zoom,
        baseline_physics: baseline,
        candidates,
        active_proposal: default_proposal_snapshot(),
        dfm: model.dfm_inspect("plan_b"),
        bom: model.compute_bom_ledger(),
        gates: model.reference_checks(),
        last_delivery: None,
    }
}

#[test]
fn failed_receipt_restores_existing_asset_and_removes_new_entries() {
    let ws = std::env::temp_dir().join(format!("solid_proj_receipt_{}", std::process::id()));
    fs::create_dir(&ws).unwrap();
    let mut pm = ProjectManager::default();
    pm.project_new("Receipt", &ws, "adora_nano", sample_studio_state(), false)
        .unwrap();
    let root = pm.active_root().unwrap().to_path_buf();
    let target = root.join("03_tune/candidate.mfield");
    let source = ws.join("next.mfield");
    fs::write(&target, b"original").unwrap();
    fs::write(&source, b"replacement").unwrap();
    let before = serde_json::to_value(&pm.manifest).unwrap();
    let log = root.join("agent_log/audit.jsonl");
    fs::rename(&log, ws.join("audit.jsonl")).unwrap();
    fs::create_dir(&log).unwrap();
    let result = pm.fs_import_asset(
        &source,
        "tune",
        "copy",
        Some("candidate.mfield"),
        None,
        None,
    );
    assert!(result.is_err());
    assert_eq!(fs::read(target).unwrap(), b"original");
    assert!(pm.fs_write("03_tune/new.json", "{}", Some("tune")).is_err());
    assert!(!root.join("03_tune/new.json").exists());
    assert_eq!(serde_json::to_value(&pm.manifest).unwrap(), before);
    assert!(fs::read_dir(root.join("03_tune")).unwrap().all(|item| !item
        .unwrap()
        .file_name()
        .to_string_lossy()
        .starts_with(".solid.")));
    fs::remove_dir_all(ws).unwrap();
}

#[test]
fn full_lifecycle_roundtrip_with_dirty_guard_save_as_trash_restore_and_audit() {
    let ws = std::env::temp_dir().join(format!("solid_proj_lifecycle_{}", std::process::id()));
    let _ = fs::remove_dir_all(&ws);
    fs::create_dir_all(&ws).unwrap();

    let ext_asset = ws.join("external_sample.md");
    fs::write(&ext_asset, "# External Reference Asset\n460.0 mm locked\n").unwrap();

    let mut pm = ProjectManager::default();

    // 1. project_new
    let m = pm
        .project_new(
            "Adora Test Alpha",
            &ws,
            "adora_nano",
            sample_studio_state(),
            false,
        )
        .expect("project_new must succeed");
    assert_eq!(m.schema_version, "1.2");
    assert!(!m.dirty);
    assert_eq!(count_manifest_stages(&m.manifest_entries).total, 4);

    // 2. fs_import_asset & fs_write -> sets dirty=true & delivery_stale=true
    let imp = pm
        .fs_import_asset(&ext_asset, "brief", "copy", None, None, None)
        .expect("fs_import_asset must succeed");
    assert_eq!(imp.stage, "brief");
    assert_eq!(imp.path, "01_brief/external_sample.md");

    let wr = pm
        .fs_write(
            "03_tune/mold_notes.md",
            "G1 4-pt hot runner 285T",
            Some("tune"),
        )
        .expect("fs_write must succeed");
    assert_eq!(wr.stage, "tune");
    let st = pm.project_status();
    assert!(st.dirty);
    assert!(st.delivery_stale);

    // 3. project_close rejected with dirty_guard_required!
    let close_err = pm.project_close(false, false).unwrap_err();
    assert_eq!(close_err.error_code(), "dirty_guard_required");

    // 4. project_save with named snapshot
    let saved = pm.project_save(Some("v1.2_checkpoint")).unwrap();
    assert!(!saved.dirty);
    assert!(pm
        .project_status()
        .recent_snapshots
        .iter()
        .any(|s| s.starts_with("v1_2_checkpoint")));

    // 5. project_save_as -> independent fork with fresh project_id
    let fork_dir = ws.join("Adora_Fork_5k.solidproj");
    let forked = pm.project_save_as(&fork_dir, "Adora Fork 5k").unwrap();
    assert_ne!(forked.project_id, saved.project_id);
    assert!(!forked.dirty);
    assert!(fork_dir.join("03_tune/mold_notes.md").is_file());

    // 6. fs_move_or_copy (copy + move)
    let copied = pm
        .fs_move_or_copy(
            "03_tune/mold_notes.md",
            "03_tune/mold_notes_copy.md",
            "copy",
        )
        .unwrap();
    assert_eq!(copied.path, "03_tune/mold_notes_copy.md");
    let moved = pm
        .fs_move_or_copy(
            "03_tune/mold_notes_copy.md",
            "02_explore/moved_notes.md",
            "move",
        )
        .unwrap();
    assert_eq!(moved.stage, "explore");
    assert!(!fork_dir.join("03_tune/mold_notes_copy.md").exists());

    // 7. fs_read text & binary metadata
    let rd = pm.fs_read("02_explore/moved_notes.md", Some(1024)).unwrap();
    assert!(!rd.is_binary);
    assert!(rd.content.unwrap().contains("285T"));

    // 8. fs_delete -> .trash/ (NEVER hard delete!) + restore_from_trash
    let del = pm.fs_delete("02_explore/moved_notes.md", false).unwrap();
    assert!(del.recoverable);
    assert!(fork_dir.join(&del.trash_rel_path).is_file());
    assert!(!fork_dir.join("02_explore/moved_notes.md").exists());

    let rest = pm.fs_delete(&del.trash_id, true).unwrap();
    assert_eq!(rest.op, "restored_from_trash");
    assert!(fork_dir.join("02_explore/moved_notes.md").is_file());

    // 9. project_close(save_before_close=true) -> project_load verifies all SHA-256
    let closed = pm.project_close(true, false).unwrap();
    assert_eq!(closed.status, "closed");
    assert!(!pm.is_open());

    let (reloaded, integrity) = pm.project_load(&fork_dir, false).unwrap();
    assert_eq!(reloaded.name, "Adora Fork 5k");
    assert!(integrity.all_verified);
    assert_eq!(integrity.missing, 0);
    assert_eq!(integrity.modified, 0);

    // 10. Audit log recorded all operations
    let audit_text = fs::read_to_string(fork_dir.join("agent_log/audit.jsonl")).unwrap();
    assert!(audit_text.contains("project_save_as"));
    assert!(audit_text.contains("fs_delete_to_trash"));
    assert!(audit_text.contains("fs_restore_from_trash"));
    assert!(audit_text.contains("project_load"));

    let _ = fs::remove_dir_all(&ws);
}

#[test]
fn sandbox_security_rejects_traversal_abs_path_symlink_escape_and_no_active_project() {
    let ws = std::env::temp_dir().join(format!("solid_proj_sec_{}", std::process::id()));
    let _ = fs::remove_dir_all(&ws);
    fs::create_dir_all(&ws).unwrap();

    let mut pm = ProjectManager::default();

    // 1. No open project -> must fail with no_active_project
    let no_proj_err = pm
        .fs_write("03_tune/x.txt", "abc", Some("tune"))
        .unwrap_err();
    assert_eq!(no_proj_err.error_code(), "no_active_project");
    assert_eq!(
        pm.fs_read("01_brief/a.json", None)
            .unwrap_err()
            .error_code(),
        "no_active_project"
    );

    // Open a project
    pm.project_new("SecTest", &ws, "blank", sample_studio_state(), false)
        .unwrap();
    let proj_root = pm.active_root().unwrap().to_path_buf();

    // 2. Reject path traversal (`../etc/passwd`, `03_tune/../../etc/passwd`)
    for bad in [
        "../etc/passwd",
        "03_tune/../../etc/passwd",
        "..\\..\\secret.txt",
    ] {
        assert_eq!(
            pm.fs_read(bad, None).unwrap_err().error_code(),
            "sandbox_violation",
            "Expected sandbox_violation for read '{}'",
            bad
        );
        assert_eq!(
            pm.fs_write(bad, "pwn", None).unwrap_err().error_code(),
            "sandbox_violation",
            "Expected sandbox_violation for write '{}'",
            bad
        );
    }

    // 3. Reject absolute paths (`/etc/hosts`)
    assert_eq!(
        pm.fs_read("/etc/hosts", None).unwrap_err().error_code(),
        "sandbox_violation"
    );
    assert_eq!(
        pm.fs_write("/etc/hosts", "pwn", None)
            .unwrap_err()
            .error_code(),
        "sandbox_violation"
    );

    // 4. Reject direct mutation of internal control files (`project.json`, `agent_log/audit.jsonl`)
    assert_eq!(
        pm.fs_write("project.json", "{}", None)
            .unwrap_err()
            .error_code(),
        "sandbox_violation"
    );
    assert_eq!(
        pm.fs_delete("agent_log/audit.jsonl", false)
            .unwrap_err()
            .error_code(),
        "sandbox_violation"
    );

    // 5. Reject symlink pointing outside .solidproj/
    #[cfg(unix)]
    {
        let outside_secret = ws.join("outside_secret.txt");
        fs::write(&outside_secret, "TOP_SECRET_OUTSIDE_SANDBOX").unwrap();
        let escape_link = proj_root.join("03_tune/evil_link.txt");
        std::os::unix::fs::symlink(&outside_secret, &escape_link).unwrap();

        assert_eq!(
            pm.fs_read("03_tune/evil_link.txt", None)
                .unwrap_err()
                .error_code(),
            "sandbox_violation"
        );
        assert_eq!(
            pm.fs_write("03_tune/evil_link.txt", "overwrite", None)
                .unwrap_err()
                .error_code(),
            "sandbox_violation"
        );
        assert_eq!(
            pm.fs_delete("03_tune/evil_link.txt", false)
                .unwrap_err()
                .error_code(),
            "sandbox_violation"
        );
    }

    let _ = fs::remove_dir_all(&ws);
}
