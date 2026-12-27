use super::*;

fn project() -> (ProjectManager, PathBuf, PathBuf) {
    let ws = std::env::temp_dir().join(fresh_project_id("recovery"));
    let mut pm = ProjectManager::default();
    pm.project_new("Base", &ws, "blank", blank_studio_state("Base"), false)
        .unwrap();
    let root = pm.active_root().unwrap().to_owned();
    (pm, root, ws)
}

#[test]
fn blank_projects_and_repeated_gates_never_certify_a_release() {
    let (mut pm, root, ws) = project();
    let m = pm.manifest.as_ref().unwrap();
    assert_eq!(m.ui_compat["signed_off"], false);
    assert_eq!(m.ui_compat["snapshots"].as_array().unwrap().len(), 0);
    assert!(!list_projects_in_workspace(&ws)[0].all_gates_passed);
    let mut gates = vec![
        solid_domain::GateCheck {
            id: "G1".into(),
            code: "test".into(),
            title: String::new(),
            passed: true,
            detail: String::new(),
            remediation_stage: Stage::Brief,
        };
        8
    ];
    assert!(!solid_domain::passed_all_gates(&gates));
    for (i, g) in gates.iter_mut().enumerate() {
        g.id = format!("G{}", i + 1);
    }
    assert!(solid_domain::passed_all_gates(&gates));
    gates[7].passed = false;
    assert!(!solid_domain::passed_all_gates(&gates));
    pm.manifest.as_mut().unwrap().studio_state.gates = gates;
    pm.project_save(None).unwrap();
    let manifest: serde_json::Value =
        serde_json::from_slice(&fs::read(root.join("project.json")).unwrap()).unwrap();
    assert_eq!(manifest["signed_off"], false);
    fs::remove_dir_all(ws).unwrap();
}

#[test]
fn inactive_markers_are_reusable_active_locks_and_stale_sessions_are_exclusive() {
    let (mut pm, root, ws) = project();
    fs::write(root.join(".studio-saving"), b"").unwrap();
    let guard = sandbox::lock_project(&root).unwrap();
    assert!(pm.project_save(None).is_err());
    assert!(pm
        .project_save_as(&ws.join("Branch.solidproj"), "Branch")
        .is_err());
    assert!(pm.fs_write("demo.txt", "no", None).is_err());
    drop(guard);
    let mut other = pm.clone();
    pm.project_save(Some("checkpoint")).unwrap();
    pm.project_save(Some("checkpoint")).unwrap();
    let saved = pm.project_save(None).unwrap();
    let entries = saved.ui_compat["snapshots"].as_array().unwrap();
    assert_eq!(entries.len(), 2);
    assert_ne!(entries[0]["file_name"], entries[1]["file_name"]);
    for item in entries {
        assert!(root
            .join("snapshots")
            .join(item["file_name"].as_str().unwrap())
            .is_file());
    }
    assert!(other.project_save(None).is_err());
    fs::write(root.join("04_ship/parent.gcode"), "parent").unwrap();
    assert!(pm
        .project_save_as(&root.join("deep/child.solidproj"), "nested")
        .is_err());
    assert!(!root.join("deep").exists());
    let branch = ws.join("Branch.solidproj");
    let cloned = pm.project_save_as(&branch, "Branch").unwrap();
    assert!(cloned.delivery_stale && cloned.studio_state.gates.is_empty());
    assert_eq!(cloned.ui_compat["signed_off"], false);
    assert!(!branch.join("04_ship/parent.gcode").exists());
    fs::remove_dir_all(ws).unwrap();
}

#[test]
fn failed_audit_rolls_back_project_and_snapshot_and_keeps_changes_dirty() {
    let (mut pm, root, ws) = project();
    pm.fs_write("memo.txt", "draft", None).unwrap();
    let file = root.join("project.json");
    let before = fs::read(&file).unwrap();
    let log = root.join("agent_log/audit.jsonl");
    fs::rename(&log, ws.join("original-log")).unwrap();
    fs::create_dir(&log).unwrap();
    assert!(pm.project_save(Some("pending")).is_err());
    assert!(pm.project_status().dirty);
    assert_eq!(fs::read(&file).unwrap(), before);
    assert_eq!(fs::read_dir(root.join("snapshots")).unwrap().count(), 0);
    fs::remove_dir(&log).unwrap();
    fs::rename(ws.join("original-log"), &log).unwrap();
    assert!(!pm.project_save(Some("retry")).unwrap().dirty);
    fs::remove_dir_all(ws).unwrap();
}

#[test]
fn controls_links_and_damaged_chat_are_never_overwritten() {
    let (mut pm, root, ws) = project();
    for name in [
        "ProJect.json",
        "Agent_Log/audit.jsonl",
        "SNAPSHOTS/x",
        "01_BRIEF/Assembly_Graph.json",
        "01_brief/MESHES/part.meshbin",
        "02_explore/ZOOM_L0_L3_VARIANTS.JSON",
        "03_tune/Bom_Tco_Ledger.json",
        "04_SHIP/Signoff_8gates.json",
        ".STUDIO-SAVING",
        "Studio_UI.json",
        "CHAT_HISTORY.json",
        ".Trash/x",
        "project.json.",
        "project.json:ads",
    ] {
        assert!(pm.fs_write(name, "x", None).is_err(), "{name}");
        assert!(pm.fs_delete(name, false).is_err(), "{name}");
    }
    pm.fs_write("01_brief/customer/project.json", "{}", None)
        .unwrap();
    let chat = root.join("chat_history.json");
    fs::write(&chat, b"[broken").unwrap();
    assert!(
        lifecycle_op::project_lifecycle_op(&lifecycle_op::ProjectLifecycleOpRequest {
            project_dir: Some(&root),
            action: "append_chat",
            project_name: None,
            source_path: None,
            role: Some("user"),
            content: Some("memo"),
        })
        .is_err()
    );
    assert_eq!(fs::read(chat).unwrap(), b"[broken");
    #[cfg(unix)]
    {
        let alias = root.join("01_brief/shared");
        fs::hard_link(root.join("project.json"), &alias).unwrap();
        assert!(pm.fs_write("01_brief/shared", "x", None).is_err());
        assert!(pm.project_load(&root, true).is_err());
        fs::remove_file(&alias).unwrap();
        std::os::unix::fs::symlink("../../absent", root.join("01_brief/link")).unwrap();
        assert!(pm.fs_write("01_brief/link/test", "demo", None).is_err());
        assert!(pm.project_load(&root, true).is_err());
        assert!(pm
            .project_save_as(&ws.join("Branch.solidproj"), "Branch")
            .is_err());
        assert!(!ws.join("Branch.solidproj").exists());
    }
    fs::remove_dir_all(ws).unwrap();
}
