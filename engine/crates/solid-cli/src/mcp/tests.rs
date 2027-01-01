use super::*;

#[test]
fn mcp_jsonrpc_full_31_tool_roundtrip_with_project_sandbox_3d_and_print_bay() {
    let mut srv = McpServer::default();
    let ws = std::env::temp_dir().join(format!("solid_mcp_v14_ws_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&ws);
    std::fs::create_dir_all(&ws).unwrap();

    // 1. initialize
    let init = srv
        .handle_message(&json!({
            "jsonrpc": "2.0",
            "id": 1,
            "method": "initialize",
            "params": {}
        }))
        .unwrap();
    assert_eq!(init["result"]["serverInfo"]["name"], "solid-mcp");
    assert_eq!(init["result"]["serverInfo"]["version"], "3.0.0");

    // 2. notification -> None
    assert!(srv
        .handle_message(&json!({
            "jsonrpc": "2.0",
            "method": "notifications/initialized"
        }))
        .is_none());

    // 3. tools/list -> exact 77 v3.0.0 tools (65 core + 12 Phase 1-9 pure-Rust kernels)!
    let list = srv
        .handle_message(&json!({
            "jsonrpc": "2.0",
            "id": 2,
            "method": "tools/list"
        }))
        .unwrap();
    let tools = list["result"]["tools"].as_array().unwrap();
    assert_eq!(tools.len(), 77);

    // 4. Security check: fs_write with no open project -> no_active_project
    let no_proj = srv
        .handle_message(&json!({
            "jsonrpc": "2.0",
            "id": 3,
            "method": "tools/call",
            "params": {
                "name": "fs_write",
                "arguments": { "rel_path": "03_tune/a.txt", "content": "x" }
            }
        }))
        .unwrap();
    assert_eq!(no_proj["result"]["isError"], true);
    assert_eq!(
        no_proj["result"]["structuredContent"]["error_code"],
        "no_active_project"
    );

    // 5. project_new
    let pnew = srv
        .handle_message(&json!({
            "jsonrpc": "2.0",
            "id": 4,
            "method": "tools/call",
            "params": {
                "name": "project_new",
                "arguments": { "name": "McpTestProj", "root_dir": ws.display().to_string(), "template": "adora_nano" }
            }
        }))
        .unwrap();
    assert_eq!(pnew["result"]["isError"], false);
    assert_eq!(pnew["result"]["structuredContent"]["status"]["open"], true);

    // 6. zoom_navigate + moldflow_run_fast(G1) -> marks active project dirty + delivery_stale
    let zm = srv
        .handle_message(&json!({
            "jsonrpc": "2.0",
            "id": 5,
            "method": "tools/call",
            "params": {
                "name": "zoom_navigate",
                "arguments": { "level": "L2", "target_id": "left_shoulder_assembly", "fullscreen": true, "variant_id": "V2" }
            }
        }))
        .unwrap();
    assert_eq!(zm["result"]["isError"], false);
    assert_eq!(
        zm["result"]["structuredContent"]["zoom"]["bubble_up_chain"]["l0_whole_robot_tco_cny"],
        1914.0
    );

    let mf = srv
        .handle_message(&json!({
            "jsonrpc": "2.0",
            "id": 6,
            "method": "tools/call",
            "params": {
                "name": "moldflow_run_fast",
                "arguments": { "resin_id": "pc_abs_pc345k", "candidate_id": "G1", "apply_decision": true }
            }
        }))
        .unwrap();
    assert_eq!(mf["result"]["isError"], false);
    assert_eq!(
        mf["result"]["structuredContent"]["bom_unit_tco_cny"],
        1666.0
    );

    // 7. project_close without save -> dirty_guard_required!
    let close_blocked = srv
        .handle_message(&json!({
            "jsonrpc": "2.0",
            "id": 7,
            "method": "tools/call",
            "params": {
                "name": "project_close",
                "arguments": { "save_before_close": false }
            }
        }))
        .unwrap();
    assert_eq!(close_blocked["result"]["isError"], true);
    assert_eq!(
        close_blocked["result"]["structuredContent"]["error_code"],
        "dirty_guard_required"
    );

    // 8. Sandbox violation: path traversal rejected!
    let escape = srv
        .handle_message(&json!({
            "jsonrpc": "2.0",
            "id": 8,
            "method": "tools/call",
            "params": {
                "name": "fs_read",
                "arguments": { "rel_path": "../etc/passwd" }
            }
        }))
        .unwrap();
    assert_eq!(escape["result"]["isError"], true);
    assert_eq!(
        escape["result"]["structuredContent"]["error_code"],
        "sandbox_violation"
    );

    // 9. fs_write + fs_delete (.trash/) + restore + project_save + project_save_as
    let wr = srv
        .handle_message(&json!({
            "jsonrpc": "2.0",
            "id": 9,
            "method": "tools/call",
            "params": {
                "name": "fs_write",
                "arguments": { "rel_path": "03_tune/note.md", "content": "G1 285T verified", "stage": "tune" }
            }
        }))
        .unwrap();
    assert_eq!(wr["result"]["isError"], false);

    let del = srv
        .handle_message(&json!({
            "jsonrpc": "2.0",
            "id": 10,
            "method": "tools/call",
            "params": {
                "name": "fs_delete",
                "arguments": { "rel_path": "03_tune/note.md", "restore_from_trash": false }
            }
        }))
        .unwrap();
    assert_eq!(del["result"]["isError"], false);
    assert_eq!(
        del["result"]["structuredContent"]["result"]["recoverable"],
        true
    );

    let rest = srv
        .handle_message(&json!({
            "jsonrpc": "2.0",
            "id": 11,
            "method": "tools/call",
            "params": {
                "name": "fs_delete",
                "arguments": { "rel_path": "03_tune/note.md", "restore_from_trash": true }
            }
        }))
        .unwrap();
    assert_eq!(rest["result"]["isError"], false);
    assert_eq!(
        rest["result"]["structuredContent"]["result"]["op"],
        "restored_from_trash"
    );

    let sv = srv
        .handle_message(&json!({
            "jsonrpc": "2.0",
            "id": 12,
            "method": "tools/call",
            "params": {
                "name": "project_save",
                "arguments": { "snapshot_label": "v12_snap" }
            }
        }))
        .unwrap();
    assert_eq!(sv["result"]["isError"], false);
    assert_eq!(sv["result"]["structuredContent"]["status"]["dirty"], false);

    let fork_dir = ws.join("McpFork5k.solidproj");
    let svas = srv
        .handle_message(&json!({
            "jsonrpc": "2.0",
            "id": 13,
            "method": "tools/call",
            "params": {
                "name": "project_save_as",
                "arguments": { "dest_path": fork_dir.display().to_string(), "new_name": "McpFork5k" }
            }
        }))
        .unwrap();
    assert_eq!(svas["result"]["isError"], false);

    let closed = srv
        .handle_message(&json!({
            "jsonrpc": "2.0",
            "id": 14,
            "method": "tools/call",
            "params": {
                "name": "project_close",
                "arguments": { "save_before_close": false }
            }
        }))
        .unwrap();
    assert_eq!(closed["result"]["isError"], false);

    // 10. project_load verifies all SHA-256 and restores G1 TCO ¥1,666!
    let loaded = srv
        .handle_message(&json!({
            "jsonrpc": "2.0",
            "id": 15,
            "method": "tools/call",
            "params": {
                "name": "project_load",
                "arguments": { "project_path": fork_dir.display().to_string() }
            }
        }))
        .unwrap();
    assert_eq!(loaded["result"]["isError"], false);
    assert_eq!(
        loaded["result"]["structuredContent"]["integrity"]["all_verified"],
        true
    );
    assert_eq!(
        loaded["result"]["structuredContent"]["status"]["unit_tco_cny"],
        1666.0
    );

    // 11. ADR-12 viewport_control + moldflow_drag_gate + ADR-13 moldflow_solve_native_3d
    let vp = srv
        .handle_message(&json!({
            "jsonrpc": "2.0",
            "id": 16,
            "method": "tools/call",
            "params": {
                "name": "viewport_control",
                "arguments": {
                    "camera_preset": "section_front",
                    "projection": "ortho",
                    "section_axis": "x",
                    "section_ratio": 0.52,
                    "field_mode": "section_fill",
                    "playback_ratio": 0.74,
                    "candidate_id": "G1"
                }
            }
        }))
        .unwrap();
    assert_eq!(vp["result"]["isError"], false);
    assert_eq!(
        vp["result"]["structuredContent"]["viewport"]["section_axis"],
        "x"
    );

    let drag = srv
        .handle_message(&json!({
            "jsonrpc": "2.0",
            "id": 17,
            "method": "tools/call",
            "params": {
                "name": "moldflow_drag_gate",
                "arguments": { "candidate_id": "G1", "gate_index": 2, "delta_mm": [0.0, 18.0, 0.0] }
            }
        }))
        .unwrap();
    assert_eq!(drag["result"]["isError"], false);
    assert_eq!(
        drag["result"]["structuredContent"]["drag_result"]["gate_index"],
        2
    );
    assert!(
        drag["result"]["structuredContent"]["drag_result"]["mfield_size_bytes"]
            .as_u64()
            .unwrap()
            > 100
    );

    let of3d_dir = ws.join("of3d_portable");
    let s3d = srv
        .handle_message(&json!({
            "jsonrpc": "2.0",
            "id": 18,
            "method": "tools/call",
            "params": {
                "name": "moldflow_solve_native_3d",
                "arguments": { "out_dir": of3d_dir.display().to_string(), "force_rerun": false }
            }
        }))
        .unwrap();
    assert_eq!(s3d["result"]["isError"], false);
    assert_eq!(
        s3d["result"]["structuredContent"]["reconciliation_3d"]["zero_docker"],
        true
    );
    assert_eq!(
        s3d["result"]["structuredContent"]["reconciliation_3d"]["candidates"]
            .as_array()
            .unwrap()
            .len(),
        4
    );

    let preview = &s3d["result"]["structuredContent"]["reconciliation_3d"];
    assert_eq!(preview["executed_now"], false);
    assert!(preview["layer1_vs_3d_match_pct"].is_null());
    assert_eq!(preview["solver_used"], "portable_surface_estimate");
    for candidate in preview["candidates"].as_array().unwrap() {
        assert_eq!(candidate["written_frames"], 0);
        assert!(candidate["final_3d_fill_pct"].is_null());
        assert!(candidate["raw_openfoam_peak_p_mpa"].is_null());
    }
    for invalid in [
        json!({"resin_id":"unknown"}),
        json!({"part_id":"other"}),
        json!({"candidates":["G0","G0"]}),
    ] {
        let rejected = srv
            .handle_message(&json!({
                "jsonrpc":"2.0","id":180,"method":"tools/call",
                "params":{"name":"moldflow_solve_native_3d","arguments":invalid}
            }))
            .unwrap();
        assert_eq!(rejected["result"]["isError"], true);
    }

    // A legacy design decision cannot approve a different manufacturing package.
    let _ = srv.handle_message(&json!({
        "jsonrpc": "2.0", "id": 19, "method": "tools/call",
        "params": { "name": "dfm_apply_decision", "arguments": { "finding_id": "m04_draft", "option_id": "auto_draft_2deg" } }
    }));
    let devs = srv
        .handle_message(&json!({
            "jsonrpc": "2.0", "id": 20, "method": "tools/call",
            "params": { "name": "printer_list_devices", "arguments": { "include_virtual": true } }
        }))
        .unwrap();
    assert_eq!(devs["result"]["isError"], false);
    assert_eq!(devs["result"]["structuredContent"]["count"], 1);
    assert_eq!(
        devs["result"]["structuredContent"]["devices"][0]["is_virtual"],
        true
    );

    let pb_dir = ws.join("print_bay_out");
    let sl = srv
        .handle_message(&json!({
            "jsonrpc": "2.0", "id": 21, "method": "tools/call",
            "params": {
                "name": "printer_slice_plate",
                "arguments": {
                    "printer_id": "bambu_x1c_virtual",
                    "material": "PETG",
                    "part_ids": ["head_pan", "unknown_member"],
                    "layer_height_mm": 0.20,
                    "out_dir": pb_dir.display().to_string()
                }
            }
        }))
        .unwrap();
    assert_eq!(sl["result"]["isError"], true);
    assert!(!pb_dir.exists());
    let job_path = pb_dir.join("not-issued.gcode.3mf");

    // Safety gate: confirmed=false MUST fail with confirmation_required
    let blocked = srv
        .handle_message(&json!({
            "jsonrpc": "2.0", "id": 22, "method": "tools/call",
            "params": {
                "name": "printer_send_and_start",
                "arguments": { "printer_id": "bambu_x1c_virtual", "plate_job_path": job_path, "ams_tray_index": 1, "confirmed": false }
            }
        }))
        .unwrap();
    assert_eq!(blocked["result"]["isError"], true);
    assert_eq!(
        blocked["result"]["structuredContent"]["error_code"],
        "confirmation_required"
    );

    // Explicit confirmation cannot turn a missing or unsigned job into a release.
    let started = srv
        .handle_message(&json!({
            "jsonrpc": "2.0", "id": 23, "method": "tools/call",
            "params": {
                "name": "printer_send_and_start",
                "arguments": { "printer_id": "bambu_x1c_virtual", "plate_job_path": job_path, "ams_tray_index": 1, "confirmed": true }
            }
        }))
        .unwrap();
    assert_eq!(started["result"]["isError"], true);
    assert_eq!(
        started["result"]["structuredContent"]["error_code"],
        "eight_gates_not_passed"
    );
    let adv = srv
        .handle_message(&json!({
            "jsonrpc": "2.0", "id": 24, "method": "tools/call",
            "params": {
                "name": "printer_control_status",
                "arguments": { "printer_id": "bambu_x1c_virtual", "action": "advance_sim", "target_layer": 84 }
            }
        }))
        .unwrap();
    assert_eq!(adv["result"]["isError"], true);

    let _ = std::fs::remove_dir_all(&ws);
}

#[test]
fn malformed_typed_inputs_are_not_coerced_or_applied() {
    let mut server = McpServer::default();
    for (name, args) in [
        (
            "project_new",
            json!({"name":"invalid","force_discard_dirty":"false"}),
        ),
        ("project_close", json!({"save_before_close":1})),
        ("project_save", json!({"workspace":null})),
        (
            "fs_move_or_copy",
            json!({"src_rel_path":"a","dst_rel_path":"b","mode":"unknown"}),
        ),
        (
            "project_lifecycle_op",
            json!({"action":"create","project_name":2}),
        ),
        (
            "printer_dispatch_job",
            json!({"file_path":"job.gcode","mode":2}),
        ),
        (
            "export_process_deliverables",
            json!({"unit_overrides":{"arm":false}}),
        ),
        ("export_process_deliverables", json!({"workspace":null})),
    ] {
        let reply = server
            .handle_message(&json!({"jsonrpc":"2.0","id":1,"method":"tools/call",
            "params":{"name":name,"arguments":args}}))
            .unwrap();
        assert_eq!(reply["result"]["isError"], true, "{name}: {reply}");
        assert!(server.session.projects.manifest.is_none());
    }
}

#[test]
fn neutral_mcp_default_does_not_reserve_robot_names_as_member_ids() {
    let scratch = crate::study_files::StudyFiles::new().unwrap();
    let mut server = McpServer::default();
    let call = |name: &str, args: Value| {
        json!({
            "jsonrpc":"2.0","id":43,"method":"tools/call","params":{"name":name,"arguments":args}
        })
    };
    let fresh = server
        .handle_message(&call(
            "project_new",
            json!({
                "name":"Equipment","root_dir":scratch.path()
            }),
        ))
        .unwrap();
    let project = &fresh["result"]["structuredContent"]["project"];
    assert_eq!(project["template"], "blank", "{fresh}");
    assert_eq!(project["studio_state"]["gates"], json!([]));
    assert_eq!(
        project["studio_state"]["brief"]["project_name"],
        "Equipment"
    );
    assert!(project["studio_state"]["brief"]["intent_text"]
        .as_str()
        .unwrap()
        .is_empty());
    let zone = json!({"zone_kind":"preserve","anchor":"@bore","part_ids":["m02"]});
    let empty = server
        .handle_message(&call("zones_update", zone.clone()))
        .unwrap();
    assert_eq!(empty["result"]["isError"], true, "{empty}");
    assert!(server.session.zones.is_empty());
    let path = scratch.path().join("m02.stl");
    solid_occt::dfm_mesh::write_binary_stl(
        &solid_ingest::assembly::make_box_triangles([40., 20., 6.]),
        &path,
    )
    .unwrap();
    server
        .session
        .cad_load_assembly(&path, 50, None, Some("Light bracket"))
        .unwrap();
    let metrics = &server.session.assembly.as_ref().unwrap().parts[0].metrics;
    let center: [f64; 3] = std::array::from_fn(|i| {
        0.5 * (metrics.bbox_min_mm[i] as f64 + metrics.bbox_max_mm[i] as f64)
    });
    let placed = server.handle_message(&call("zones_update", zone)).unwrap();
    let record = &placed["result"]["structuredContent"];
    assert_eq!(record["locked"], true, "{placed}");
    assert_eq!(record["zones"][0]["world_pos_mm"], json!(center));
    assert!(record.get("preserved_mount_locked").is_none());
    let edited = server
        .handle_message(&call(
            "zones_update",
            json!({"zone_kind":"grow","anchor":" @bore "}),
        ))
        .unwrap();
    let record = &edited["result"]["structuredContent"];
    assert_eq!(record["locked"], false, "{edited}");
    assert_eq!(record["zones"][0]["part_ids"], json!(["m02"]));
    assert_eq!(record["zones"][0]["world_pos_mm"], json!(center));
    for id in ["m02", "m02_bottom_shell", "left_shoulder", "arm_fixture"] {
        let p = &mut server.session.assembly.as_mut().unwrap().parts[0];
        p.part_id = id.into();
        let reply = server
            .handle_message(&call(
                "moldflow_drag_gate",
                json!({
                    "part_id":id,"candidate_id":"G1","gate_index":1
                }),
            ))
            .unwrap();
        let result = &reply["result"]["structuredContent"];
        assert_eq!(result["part_id"], id, "{reply}");
        assert_eq!(result["candidate_metrics"].as_array().unwrap().len(), 4);
        assert_eq!(result["verified_volume_solve"], false);
        assert!(result.get("drag_result").is_none());
    }
    for (name, args) in [
        ("explore_pareto", json!({})),
        ("dfm_inspect", json!({})),
        ("moldflow_run_fast", json!({"part_id":"m02"})),
        (
            "moldflow_drag_gate",
            json!({"gate_index":1,"delta_mm":[0.,2.,0.]}),
        ),
        (
            "moldflow_drag_gate",
            json!({"part_id":"m02","gate_index":1}),
        ),
    ] {
        let reply = server.handle_message(&call(name, args)).unwrap();
        assert_eq!(reply["result"]["isError"], true, "{reply}");
    }
}

#[test]
fn mcp_precision_repair_checks_both_directions_before_export() {
    let ws = solid_domain::resolve_solidworks_home()
        .join("out")
        .join(format!("precision_repair_{}", std::process::id()));
    std::fs::create_dir_all(&ws).unwrap();
    let mesh = ws.join("open.stl");
    let output = ws.join("repaired.stl");
    let mut tris = solid_ingest::assembly::make_box_triangles([10., 10., 10.]);
    tris.drain(2..4);
    solid_occt::dfm_mesh::write_binary_stl(&tris, &mesh).unwrap();
    let mut server = McpServer::default();
    let mut call = |limit: f64| {
        server
            .handle_message(&json!({
                "jsonrpc":"2.0", "id":101, "method":"tools/call",
                "params":{"name":"geometry_repair_watertight","arguments":{
                    "mesh_path":mesh, "strategy":"precision", "max_deviation_mm":limit,
                    "output_stl":output
                }}
            }))
            .unwrap()
    };
    let rejected = call(0.01);
    assert_eq!(rejected["result"]["isError"], true, "{rejected}");
    assert!(rejected.to_string().contains("偏差超限"), "{rejected}");
    assert!(!output.exists());
    let accepted = call(6.);
    let result = &accepted["result"]["structuredContent"];
    assert_eq!(result["strategy"], "precision", "{accepted}");
    assert_eq!(result["deviation"]["original_to_repaired_mm"], 0.0);
    assert_eq!(result["deviation"]["repaired_to_original_mm"], 5.0);
    assert!(result["deviation"]["upper_bound_mm"].as_f64().unwrap() <= 6.0);
    assert!(output.is_file());
    let plane = [
        [[0., 0., 0.], [1., 0., 0.], [1., 1., 0.]],
        [[0., 0., 0.], [1., 1., 0.], [0., 1., 0.]],
    ];
    solid_occt::dfm_mesh::write_binary_stl(&plane, &mesh).unwrap();
    let response = server
        .handle_message(&json!({
            "jsonrpc":"2.0", "id":102, "method":"tools/call",
            "params":{"name":"geometry_repair_watertight","arguments":{
                "mesh_path":mesh, "strategy":"precision", "sheet_thickness_mm":0.02
            }}
        }))
        .unwrap();
    let result = &response["result"]["structuredContent"];
    assert_eq!(result["method"], "precision_sheet", "{response}");
    assert_eq!(result["sheet_thickness_mm"], 0.02);
    assert_eq!(result["after"]["shell_count"], 1);
    let _ = std::fs::remove_dir_all(&ws);
}

#[test]
fn mcp_phase6_pure_rust_kernel_tools_roundtrip() {
    let ws = solid_domain::resolve_solidworks_home()
        .join("out")
        .join(format!("mcp_phase6_test_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&ws);
    std::fs::create_dir_all(&ws).unwrap();
    let mut server = McpServer::default();
    let stl_path = ws.join("bracket.stl");
    let out_dir = ws.join("kernel_out");
    let repaired_stl = out_dir.join("bracket_repaired.stl");
    let edited_stl = out_dir.join("bracket_edited.stl");
    solid_occt::dfm_mesh::write_binary_stl(
        &solid_ingest::assembly::make_box_triangles([80.0, 50.0, 12.0]),
        &stl_path,
    )
    .unwrap();
    let call = |srv: &mut McpServer, id: u64, name: &str, args: Value| {
        let resp = srv
            .handle_message(&json!({
                "jsonrpc": "2.0",
                "id": id,
                "method": "tools/call",
                "params": { "name": name, "arguments": args }
            }))
            .unwrap();
        assert_eq!(resp["result"]["isError"], false, "{name} failed: {resp}");
        resp["result"]["structuredContent"].clone()
    };

    let rep = call(
        &mut server,
        101,
        "geometry_repair_watertight",
        json!({"mesh_path": stl_path, "strategy": "auto", "output_stl": repaired_stl}),
    );
    assert_eq!(rep["repaired_watertight"], true);
    assert!(repaired_stl.is_file());

    let meas = call(
        &mut server,
        102,
        "geometry_measure_and_interference",
        json!({"mode": "part_dimensions", "mesh_path": stl_path}),
    );
    assert!((meas["volume_cm3"].as_f64().unwrap() - 48.0).abs() < 0.2);

    let edit = call(
        &mut server,
        103,
        "geometry_direct_edit",
        json!({
            "mesh_path": stl_path,
            "ops": [
                {"op": "add_plate", "face": "top", "thickness_mm": 3.0, "inset_mm": 0.0},
                {"op": "drill_hole", "axis": "z", "center_mm": [0.0, 0.0, 0.0], "diameter_mm": 6.0}
            ],
            "output_stl": edited_stl
        }),
    );
    assert_eq!(edit["is_watertight"], true);
    assert!(edited_stl.is_file());

    let cnc = call(
        &mut server,
        104,
        "cnc_afr_and_gcode",
        json!({"mesh_path": edited_stl, "mode": "gcode", "material": "al6061", "post": "fanuc", "out_dir": out_dir}),
    );
    assert!(cnc["gcode_line_count"].as_u64().unwrap() > 20);
    assert!(Path::new(cnc["gcode_path"].as_str().unwrap()).is_file());

    let mold = call(
        &mut server,
        105,
        "mold_deep_dfm_audit",
        json!({"mesh_path": stl_path, "pull_axis": "z"}),
    );
    assert!(mold["wall_median_mm"].as_f64().unwrap() > 5.0);

    let sheet = call(
        &mut server,
        106,
        "sheet_metal_unfold_dxf",
        json!({"mesh_path": stl_path, "material": "al5052", "thickness_mm": 2.0, "batch_qty": 100, "out_dir": out_dir}),
    );
    assert!(Path::new(sheet["dxf_path"].as_str().unwrap()).is_file());

    let vac = call(
        &mut server,
        107,
        "vacuum_cast_crossover",
        json!({"mesh_path": stl_path, "resin": "pu_abs", "batch_qty": 40}),
    );
    assert!(vac["unit_tco_cny"].as_f64().unwrap() > 0.0);
    assert!(!vac["crossover_table"].as_array().unwrap().is_empty());

    let drw = call(
        &mut server,
        108,
        "drawing_gdt_and_interop_export",
        json!({"mesh_path": edited_stl, "mode": "drawing_gdt", "section_axis": "y", "surface_ra_um": 1.6, "out_dir": out_dir}),
    );
    assert!(Path::new(drw["pdf_path"].as_str().unwrap()).is_file());
    assert!(Path::new(drw["dxf_path"].as_str().unwrap()).is_file());

    let glb = call(
        &mut server,
        109,
        "drawing_gdt_and_interop_export",
        json!({"mesh_path": edited_stl, "mode": "cad_export", "format": "glb", "out_dir": out_dir}),
    );
    assert!(Path::new(glb["path"].as_str().unwrap()).is_file());
    assert!(glb["size_bytes"].as_u64().unwrap() > 100);

    // Phase 7: Analytic B-Rep AP242 STEP (PLANE + CYLINDRICAL_SURFACE + CIRCLE)
    let brep = call(
        &mut server,
        110,
        "brep_export_analytic_step",
        json!({"mesh_path": edited_stl, "out_dir": out_dir}),
    );
    assert!(brep["planar_face_count"].as_u64().unwrap() >= 6);
    assert!(brep["cylindrical_face_count"].as_u64().unwrap() >= 1);
    let brep_path = Path::new(brep["step_path"].as_str().unwrap());
    assert!(brep_path.is_file());
    let brep_txt = std::fs::read_to_string(brep_path).unwrap();
    assert!(brep_txt.contains("MANIFOLD_SOLID_BREP"));
    assert!(brep_txt.contains("CYLINDRICAL_SURFACE"));

    // Phase 7: URDF Kinematics joint inspection & collision sweep
    let urdf_path = ws.join("mini_arm.urdf");
    std::fs::write(
        &urdf_path,
        format!(
            r#"<robot name="mini_arm">
  <link name="base_link"><visual><geometry><mesh filename="{}" scale="0.001 0.001 0.001"/></geometry></visual></link>
  <link name="arm_link"><visual><geometry><mesh filename="{}" scale="0.001 0.001 0.001"/></geometry></visual></link>
  <joint name="shoulder_yaw" type="revolute">
    <parent link="base_link"/><child link="arm_link"/>
    <origin xyz="0.04 0 0.02" rpy="0 0 0"/>
    <axis xyz="0 0 1"/>
    <limit lower="-1.5" upper="1.5" effort="10" velocity="2"/>
  </joint>
</robot>"#,
            stl_path.display(),
            edited_stl.display()
        ),
    )
    .unwrap();
    let jinfo = call(
        &mut server,
        111,
        "kinematics_urdf_collision_sweep",
        json!({"path": urdf_path, "mode": "inspect_joints"}),
    );
    assert_eq!(jinfo["movable_count"], 1);
    assert_eq!(jinfo["joints"][0]["name"], "shoulder_yaw");

    let _ = call(
        &mut server,
        112,
        "cad_load_assembly",
        json!({"path": urdf_path, "batch_qty": 10, "out_dir": ws.join("asm_cache")}),
    );
    let sweep = call(
        &mut server,
        113,
        "kinematics_urdf_collision_sweep",
        json!({"mode": "sweep", "steps": 10}),
    );
    assert_eq!(sweep["joints_swept"], 1);
    assert!(sweep["total_poses_evaluated"].as_u64().unwrap() >= 10);

    // Phase 8: Kinematics-Coupled Multi-Body Gravity & Payload FEA Torque Solver
    let pfea = call(
        &mut server,
        114,
        "kinematics_pose_gravity_fea",
        json!({"poses": {"shoulder_yaw": 45.0}, "payload_kg": 1.0}),
    );
    assert_eq!(pfea["peak_joint_name"], "shoulder_yaw");
    assert!(pfea["governing_equivalent_load_kg"].as_f64().unwrap() > 0.0);

    // Phase 9: Cross-Process Live GUI Twin TCP Proxy (`studio_live_twin_call`)
    {
        use std::io::{BufRead, BufReader, Write};
        use std::net::TcpListener;
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        let desc_path = ws.join("mock_live_twin.json");
        std::fs::write(
            &desc_path,
            serde_json::to_vec(&json!({
                "protocol": "solid-studio-twin/1.0",
                "pid": std::process::id(),
                "host": "127.0.0.1",
                "port": port,
                "token": "phase9_secret_tok"
            }))
            .unwrap(),
        )
        .unwrap();
        let mock_gui = std::thread::spawn(move || {
            let (mut s, _) = listener.accept().unwrap();
            let mut line = String::new();
            BufReader::new(s.try_clone().unwrap()).read_line(&mut line).unwrap();
            let req: Value = serde_json::from_str(line.trim()).unwrap();
            assert_eq!(req["token"], "phase9_secret_tok");
            assert_eq!(req["tool"], "studio_inspect_model");
            writeln!(s, "{}", json!({"ok": true, "live_gui": true, "part_count": 31})).unwrap();
        });
        let twin_res = call(
            &mut server,
            115,
            "studio_live_twin_call",
            json!({
                "cmd": "tool_call",
                "tool": "studio_inspect_model",
                "arguments": {},
                "endpoint_path": desc_path
            }),
        );
        assert_eq!(twin_res["live_gui"], true);
        assert_eq!(twin_res["part_count"], 31);
        mock_gui.join().unwrap();
    }

    let _ = std::fs::remove_dir_all(&ws);
}
