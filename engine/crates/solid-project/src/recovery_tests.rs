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
    for key in ["proposal_accepted", "m02_confirmed", "m04_fixed"] {
        assert_eq!(m.ui_compat["snapshot"][key], false, "{key}");
    }
    assert!(m.ui_compat["snapshot"]["bom_m02_proc"].is_null());
    assert_eq!(m.ui_compat["snapshots"].as_array().unwrap().len(), 0);
    assert!(!list_projects_in_workspace(&ws)[0].all_gates_passed);
    pm.project_save(Some("Blank")).unwrap();
    let mut restored = ProjectManager::default();
    let (opened, _) = restored.project_load(&root, false).unwrap();
    assert!(opened.ui_compat["snapshots"][0]["summary"]
        .as_str()
        .unwrap()
        .ends_with("待核算"));
    assert_eq!(opened.manifest_entries.len(), 4);
    for entry in opened.manifest_entries {
        for label in ["460 mm", "双臂", "热熔螺母", "签核证书"] {
            assert!(!entry.display_sub.contains(label) && !entry.display_title.contains(label));
        }
    }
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

#[test]
fn interrupted_moves_trash_and_restores_leave_both_file_and_manifest_intact() {
    let (mut pm, root, ws) = project();
    let name = "02_explore/原件__SLASH__%2F.txt";
    let dest = "03_tune/new.txt";
    pm.fs_write(name, "before", None).unwrap();
    pm.project_save(None).unwrap();
    let log = root.join("agent_log/audit.jsonl");
    let take_log = || {
        fs::rename(&log, ws.join("original-log")).unwrap();
        fs::create_dir(&log).unwrap();
    };
    let restore_log = || {
        fs::remove_dir(&log).unwrap();
        fs::rename(ws.join("original-log"), &log).unwrap();
    };
    take_log();
    let before = serde_json::to_value(&pm.manifest).unwrap();
    for mode in ["move", "copy"] {
        assert!(pm.fs_move_or_copy(name, dest, mode).is_err());
        assert!(!root.join(dest).exists());
        assert_eq!(fs::read(root.join(name)).unwrap(), b"before");
    }
    assert!(pm.fs_delete(name, false).is_err());
    assert_eq!(fs::read(root.join(name)).unwrap(), b"before");
    assert!(pm.fs_list("trash", None).unwrap().is_empty());
    assert_eq!(serde_json::to_value(&pm.manifest).unwrap(), before);
    restore_log();
    let saved = pm.fs_delete(name, false).unwrap();
    take_log();
    let before = serde_json::to_value(&pm.manifest).unwrap();
    assert!(pm.fs_delete(&saved.trash_id, true).is_err());
    assert!(!root.join(name).exists());
    assert_eq!(
        fs::read(root.join(&saved.trash_rel_path)).unwrap(),
        b"before"
    );
    assert_eq!(serde_json::to_value(&pm.manifest).unwrap(), before);
    restore_log();
    pm.manifest.as_mut().unwrap().delivery_stale = false;
    pm.fs_delete(name, true).unwrap();
    assert!(pm.project_status().delivery_stale);
    assert_eq!(fs::read(root.join(name)).unwrap(), b"before");
    fs::write(root.join(".trash/2026_1__03_tune__SLASH__old.txt"), b"old").unwrap();
    pm.fs_delete("03_tune/old.txt", true).unwrap();
    assert_eq!(fs::read(root.join("03_tune/old.txt")).unwrap(), b"old");
    fs::remove_dir_all(ws).unwrap();
}

#[test]
fn file_mutations_refuse_stale_sessions_overwrites_and_private_paths() {
    let (mut pm, root, ws) = project();
    let src = "03_tune/Keep.md";
    let copy = "03_tune/Copy.md";
    pm.fs_write(src, "source", None).unwrap();
    pm.fs_write(copy, "copy", None).unwrap();
    for dst in [src, "03_TUNE/keep.MD", copy] {
        for mode in ["move", "copy"] {
            assert_eq!(
                pm.fs_move_or_copy(src, dst, mode).unwrap_err().error_code(),
                "E_DEST_EXISTS"
            );
        }
    }
    assert!(pm.fs_move_or_copy(src, "missing.md", "typo").is_err());
    for dst in [
        "04_ship/Verified-test/files/manifest.json",
        "04_ship/draft-x/jobs.json",
        "03_tune/.SOLID.rollback.123",
        "02_explore/sub/.STAGE-test/backup",
    ] {
        assert_eq!(
            pm.fs_write(dst, "", None).unwrap_err().error_code(),
            "sandbox_violation"
        );
    }
    let mut stale = pm.clone();
    pm.project_save(Some("commit")).unwrap();
    assert!(stale.fs_write(src, "replaced", None).is_err());
    assert!(stale
        .fs_import_asset(
            &root.join(copy),
            "tune",
            "copy",
            Some("Keep.md"),
            None,
            None
        )
        .is_err());
    assert!(stale.fs_move_or_copy(src, "missing.md", "move").is_err());
    assert!(stale.fs_delete(src, false).is_err());
    assert_eq!(fs::read(root.join(src)).unwrap(), b"source");
    assert_eq!(fs::read(root.join(copy)).unwrap(), b"copy");
    assert!(!root.join("missing.md").exists());
    fs::remove_dir_all(ws).unwrap();
}

#[test]
fn previews_stream_hash_all_bytes_and_truncate_at_text_boundaries() {
    let (mut pm, root, ws) = project();
    let text = "a".repeat(63) + &"中".repeat(32000);
    let entry = pm.fs_write("readme.txt", &text, None).unwrap();
    let read = pm.fs_read("readme.txt", Some(64)).unwrap();
    assert!(read.truncated && !read.is_binary);
    assert_eq!(read.content.unwrap(), "a".repeat(63));
    assert_eq!(read.sha256, entry.sha256);
    assert_eq!(read.size_bytes, text.len() as u64);
    assert!(pm.fs_read("readme.txt", Some(usize::MAX)).is_err());
    pm.fs_move_or_copy("readme.txt", "03_tune/binary.stl", "copy")
        .unwrap();
    let data = pm.fs_read("03_tune/binary.stl", None).unwrap();
    assert!(data.is_binary && data.content.is_none());
    assert_eq!(data.sha256, entry.sha256);
    assert_eq!(
        fs::read(root.join("03_tune/binary.stl")).unwrap(),
        text.as_bytes()
    );
    fs::remove_dir_all(ws).unwrap();
}

#[test]
fn moved_assembly_uses_its_own_source_and_refuses_corrupt_embedded_meshes() {
    let (mut pm, root, ws) = project();
    let input = ws.join("fixture.urdf");
    fs::write(&input, r#"<robot name="fixture">
    <link name="body"><visual><geometry><box size="0.023 0.023 0.023"/></geometry></visual></link>
    <link name="pin"><visual><origin xyz="0.085 0 0"/><geometry><box size="0.005 0.013 0.023"/></geometry></visual></link>
    </robot>"#).unwrap();
    let external = ws.join("external");
    let graph = solid_ingest::assembly::load_universal_assembly(&input, 20, &external, None)
        .unwrap()
        .assembly;
    let fingerprint = graph.loaded_source_sha256.clone();
    pm.set_assembly_graph(Some(graph), "loaded");
    pm.project_save(Some("portable")).unwrap();
    let bytes = fs::read_to_string(root.join(solid_ingest::assembly::PROJECT_GRAPH)).unwrap();
    assert!(!bytes.contains(ws.to_str().unwrap()));
    pm.project_close(false, false).unwrap();
    let other = ws.join("Moved.solidproj");
    fs::rename(&root, &other).unwrap();
    fs::remove_file(input).unwrap();
    fs::remove_dir_all(external).unwrap();
    let (_, report) = pm.project_load(&other, false).unwrap();
    assert!(report.all_verified);
    let direct =
        solid_ingest::assembly::read_graph(&other.join(solid_ingest::assembly::PROJECT_GRAPH))
            .unwrap();
    assert_eq!(
        direct.source_path,
        pm.active_assembly.as_ref().unwrap().source_path
    );
    assert_eq!(
        solid_ingest::assembly::source_sha256(Path::new(&direct.source_path)).unwrap(),
        fingerprint
    );
    for part in &direct.parts {
        assert!(Path::new(&part.meshbin_path).starts_with(&other));
        assert!(solid_ingest::indexed_mesh::read_part_mm(part).is_ok());
    }
    let child = ws.join("Child.solidproj");
    pm.project_save_as(&child, "Child").unwrap();
    fs::remove_dir_all(other).unwrap();
    pm.project_save(None).unwrap();
    let stored = PathBuf::from(&pm.active_assembly.as_ref().unwrap().parts[0].meshbin_path);
    let original = fs::read(&stored).unwrap();
    let receipt = fs::read(child.join("project.json")).unwrap();
    for op in 0..4 {
        let mut damaged = original.clone();
        match op {
            0 => damaged[4..8].copy_from_slice(&88u32.to_le_bytes()),
            1 => damaged[12..16].copy_from_slice(&f32::NAN.to_le_bytes()),
            2 => damaged.push(0),
            _ => damaged[12..16].copy_from_slice(&100.5f32.to_le_bytes()),
        }
        fs::write(&stored, &damaged).unwrap();
        assert!(pm.project_save(None).is_err());
        assert!(ProjectManager::default()
            .project_load(&child, false)
            .is_err());
        assert_eq!(fs::read(child.join("project.json")).unwrap(), receipt);
    }
    fs::write(stored, original).unwrap();
    assert!(pm.project_load(&child, false).unwrap().1.all_verified);
    fs::remove_dir_all(ws).unwrap();
}

#[test]
fn project_publication_is_exclusive_and_preserves_the_active_session_on_failure() {
    let (mut pm, root, ws) = project();
    let target = ws.join("Branch.solidproj");
    let prepare = |stage: &Path, dest: &Path| -> Result<()> {
        assert!(!dest.exists());
        fs::write(stage.join("project.json"), "partial").unwrap();
        Err(ProjectError::Io("simulated interrupted import".into()))
    };
    assert!(sandbox::publish_directory(&target, prepare).is_err());
    assert!(!target.exists());
    assert_eq!(fs::read_dir(&ws).unwrap().count(), 1);
    // Two writers finish staging in a known order. The later attempted
    // publication must lose without removing or replacing the first winner.
    let second = sandbox::publish_directory(&target, |stage, _| {
        fs::write(stage.join("project.json"), "loser").unwrap();
        sandbox::publish_directory(&target, |winner, _| {
            fs::write(winner.join("project.json"), "winner").unwrap();
            Ok(())
        })?;
        Ok(())
    });
    assert!(second.is_err());
    assert_eq!(fs::read(target.join("project.json")).unwrap(), b"winner");
    assert!(pm.project_save_as(&target, "Branch").is_err());
    assert!(pm
        .project_new("Branch", &ws, "blank", blank_studio_state("Branch"), false)
        .is_err());
    assert_eq!(pm.active_root().unwrap(), root);
    let invalid = ws.join("Corrupt.solidproj");
    fs::create_dir(&invalid).unwrap();
    fs::copy(root.join("project.json"), invalid.join("project.json")).unwrap();
    fs::create_dir_all(invalid.join("agent_log/audit.jsonl")).unwrap();
    assert!(pm.project_load(&invalid, false).is_err());
    assert_eq!(pm.active_root().unwrap(), root);
    fs::remove_dir_all(ws).unwrap();
}

#[test]
fn lifecycle_and_project_manager_create_the_same_tracked_source_and_hub_records() {
    use lifecycle_op::{project_lifecycle_op, ProjectLifecycleOpRequest};
    let (_, _, ws) = project();
    let source = ws.join("source.step");
    fs::write(&source, "content").unwrap();
    let request = ProjectLifecycleOpRequest {
        action: "create",
        project_name: Some("Import"),
        source_path: Some(&source),
        project_dir: Some(&ws),
        role: None,
        content: None,
    };
    let created = project_lifecycle_op(&request).unwrap();
    let root = PathBuf::from(created.project_dir.unwrap());
    let mut manager = ProjectManager::default();
    let (manifest, stats) = manager.project_load(&root, false).unwrap();
    assert!(stats.all_verified);
    assert_eq!(
        manifest.ui_compat["source_cad_relpath"],
        "01_brief/source.step"
    );
    assert!(manifest
        .manifest_entries
        .iter()
        .any(|e| e.path == "01_brief/source.step" && e.sha256 == sha256_bytes(b"content")));
    assert_eq!(list_projects_in_workspace(&ws).len(), 2);
    let blocked = ws.join("brief_state.json");
    fs::write(&blocked, "{}").unwrap();
    assert!(project_lifecycle_op(&ProjectLifecycleOpRequest {
        project_name: Some("Bad"),
        source_path: Some(&blocked),
        ..request
    })
    .is_err());
    assert!(!ws.join("Bad.solidproj").exists());
    fs::remove_dir_all(ws).unwrap();
}
