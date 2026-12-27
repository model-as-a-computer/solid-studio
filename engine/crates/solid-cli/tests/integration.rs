mod common;
use serde_json::{json, Value};
use std::io::Write;
use std::process::{Command, Stdio};

#[test]
fn solid_gen_cli_v12_explore_zoom_moldflow_bom_dfm_project_fs_state() {
    let bin = env!("CARGO_BIN_EXE_solid-gen");

    // 1. explore --batch 200 --json (Plan B = 1680, Plan C = 2450)
    let out = Command::new(bin)
        .args(["explore", "--batch", "200", "--json"])
        .output()
        .expect("run solid-gen explore");
    assert!(out.status.success(), "stderr: {}", String::from_utf8_lossy(&out.stderr));
    let plans: Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(plans.as_array().unwrap().len(), 4);
    assert_eq!(plans[1]["unit_tco_cny"], 1680.0);
    assert_eq!(plans[2]["unit_tco_cny"], 2450.0);

    // 2. zoom --level L2 --variant V2 --fullscreen --json (ADR-09: 1914 = 1680 + 234)
    let out_z = Command::new(bin)
        .args(["zoom", "--level", "L2", "--variant", "V2", "--fullscreen", "--json"])
        .output()
        .expect("run solid-gen zoom");
    assert!(out_z.status.success());
    let z: Value = serde_json::from_slice(&out_z.stdout).unwrap();
    assert_eq!(z["fullscreen"], true);
    assert_eq!(z["bubble_up_chain"]["l0_whole_robot_tco_cny"], 1914.0);

    // 3. moldflow --candidate G1 --json (ADR-10 Layer 1)
    let out_mf = Command::new(bin)
        .args(["moldflow", "--candidate", "G1", "--json"])
        .output()
        .expect("run solid-gen moldflow");
    assert!(out_mf.status.success());
    let mf: Value = serde_json::from_slice(&out_mf.stdout).unwrap();
    assert_eq!(mf["candidate_id"], "G1");
    assert_eq!(mf["m02_piece_cost_cny"], 54.0);
    assert_eq!(mf["robot_tco_cny"], 1666.0);

    // 4. bom --batch 5000 --json & --apply-gate G1 -> 576
    let out5k = Command::new(bin)
        .args(["bom", "--batch", "5000", "--json"])
        .output()
        .expect("run solid-gen bom 5000");
    assert!(out5k.status.success());
    let bom5k: Value = serde_json::from_slice(&out5k.stdout).unwrap();
    assert_eq!(bom5k["unit_tco_cny"], 590.0);

    let out5k_g1 = Command::new(bin)
        .args(["bom", "--batch", "5000", "--apply-gate", "G1", "--json"])
        .output()
        .expect("run solid-gen bom 5000 G1");
    assert!(out5k_g1.status.success());
    let bom5k_g1: Value = serde_json::from_slice(&out5k_g1.stdout).unwrap();
    assert_eq!(bom5k_g1["unit_tco_cny"], 576.0);

    // 5. bom --batch 200 --apply-gate G1 --json (M02 ¥68->¥54, Robot ¥1,680->¥1,666)
    let out_g1 = Command::new(bin)
        .args(["bom", "--batch", "200", "--apply-gate", "G1", "--json"])
        .output()
        .expect("run solid-gen bom apply-gate G1");
    assert!(out_g1.status.success());
    let bom_g1: Value = serde_json::from_slice(&out_g1.stdout).unwrap();
    assert_eq!(bom_g1["unit_tco_cny"], 1666.0);

    // 6. dfm --apply m02_sliders=alu_steel_insert --apply m04_draft=auto_draft_2deg --json
    let out_dfm = Command::new(bin)
        .args([
            "dfm",
            "--batch",
            "200",
            "--apply",
            "m02_sliders=alu_steel_insert",
            "--apply",
            "m04_draft=auto_draft_2deg",
            "--json",
        ])
        .output()
        .expect("run solid-gen dfm");
    assert!(out_dfm.status.success());
    let dfm: Value = serde_json::from_slice(&out_dfm.stdout).unwrap();
    assert_eq!(dfm["dfm"]["all_resolved"], true);
    assert_eq!(
        dfm["gates"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|g| g["passed"] == true)
            .count(),
        6
    );
    assert_eq!(dfm["gates"][4]["passed"],false);
    assert_eq!(dfm["gates"][5]["passed"],false);
    assert_eq!(dfm["gates"][6]["passed"],true);

    // 7. ADR-11 CLI `project` & `fs` subcommands + sandbox security negative check
    let ws = std::env::temp_dir().join(format!("solid_gen_cli_proj_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&ws);
    std::fs::create_dir_all(&ws).unwrap();

    let pnew = Command::new(bin)
        .args([
            "project",
            "new",
            "--name",
            "CliAlpha",
            "--root",
            &ws.display().to_string(),
            "--json",
        ])
        .output()
        .expect("solid-gen project new");
    assert!(pnew.status.success(), "stderr: {}", String::from_utf8_lossy(&pnew.stderr));
    let pnew_v: Value = serde_json::from_slice(&pnew.stdout).unwrap();
    assert_eq!(pnew_v["project"]["template"], "blank");
    assert_eq!(pnew_v["project"]["studio_state"]["gates"], json!([]));
    assert_eq!(pnew_v["project"]["studio_state"]["brief"]["project_name"], "CliAlpha");
    let proj_path = pnew_v["status"]["project_path"].as_str().unwrap().to_string();

    let fsw = Command::new(bin)
        .args([
            "fs",
            "write",
            "--project",
            &proj_path,
            "--rel-path",
            "03_tune/cli_note.md",
            "--content",
            "CLI atomic write verified",
            "--stage",
            "tune",
            "--save",
            "--json",
        ])
        .output()
        .expect("solid-gen fs write");
    assert!(fsw.status.success());

    // Negative security check via CLI: path traversal must fail!
    let bad = Command::new(bin)
        .args([
            "fs",
            "read",
            "--project",
            &proj_path,
            "--rel-path",
            "../etc/passwd",
        ])
        .output()
        .expect("solid-gen fs read traversal");
    assert!(!bad.status.success());
    assert!(String::from_utf8_lossy(&bad.stderr).contains("sandbox_violation"));

    let _ = std::fs::remove_dir_all(&ws);
}

#[test]
fn solid_mcp_stdio_jsonrpc_v20_39_tools_subprocess_roundtrip() {
    let bin = env!("CARGO_BIN_EXE_solid-mcp");
    let ws = std::env::temp_dir().join(format!("solid_mcp_subproc_v14_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&ws);
    std::fs::create_dir_all(&ws).unwrap();

    let mut child = Command::new(bin)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("spawn solid-mcp");

    let of3d_dir = ws.join("of3d_subproc");
    let pb_dir = ws.join("print_bay_subproc");
    let gcode_path = pb_dir.join("adora_14_brackets_plate1.gcode.3mf");
    let reqs = [
        json!({"jsonrpc":"2.0","id":1,"method":"initialize","params":{}}),
        json!({"jsonrpc":"2.0","method":"notifications/initialized"}),
        json!({"jsonrpc":"2.0","id":2,"method":"tools/list"}),
        json!({"jsonrpc":"2.0","id":3,"method":"tools/call","params":{"name":"project_new","arguments":{"name":"SubprocProj","root_dir":ws.display().to_string(),"template":"adora_nano"}}}),
        json!({"jsonrpc":"2.0","id":4,"method":"tools/call","params":{"name":"zoom_navigate","arguments":{"level":"L3","target_id":"shoulder_upper_arm_cnc","fullscreen":true,"variant_id":"P2"}}}),
        json!({"jsonrpc":"2.0","id":5,"method":"tools/call","params":{"name":"moldflow_run_fast","arguments":{"resin_id":"pc_abs_pc345k","candidate_id":"G1","apply_decision":true}}}),
        json!({"jsonrpc":"2.0","id":6,"method":"tools/call","params":{"name":"dfm_apply_decision","arguments":{"finding_id":"m04_draft","option_id":"auto_draft_2deg"}}}),
        json!({"jsonrpc":"2.0","id":7,"method":"tools/call","params":{"name":"viewport_control","arguments":{"camera_preset":"section_front","projection":"ortho","section_axis":"x","section_ratio":0.52,"field_mode":"section_fill","playback_ratio":0.74,"candidate_id":"G1"}}}),
        json!({"jsonrpc":"2.0","id":8,"method":"tools/call","params":{"name":"moldflow_drag_gate","arguments":{"candidate_id":"G1","gate_index":2,"delta_mm":[0.0,18.0,0.0]}}}),
        json!({"jsonrpc":"2.0","id":9,"method":"tools/call","params":{"name":"moldflow_solve_native_3d","arguments":{"out_dir":of3d_dir.display().to_string(),"force_rerun":false}}}),
        json!({"jsonrpc":"2.0","id":10,"method":"tools/call","params":{"name":"printer_list_devices","arguments":{"include_virtual":true}}}),
        json!({"jsonrpc":"2.0","id":11,"method":"tools/call","params":{"name":"printer_slice_plate","arguments":{"printer_id":"bambu_x1c_virtual","material":"PETG","layer_height_mm":0.20,"out_dir":pb_dir.display().to_string()}}}),
        json!({"jsonrpc":"2.0","id":12,"method":"tools/call","params":{"name":"printer_send_and_start","arguments":{"printer_id":"bambu_x1c_virtual","plate_job_path":gcode_path.display().to_string(),"ams_tray_index":1,"confirmed":false}}}),
        json!({"jsonrpc":"2.0","id":13,"method":"tools/call","params":{"name":"printer_send_and_start","arguments":{"printer_id":"bambu_x1c_virtual","plate_job_path":gcode_path.display().to_string(),"ams_tray_index":1,"confirmed":true}}}),
        json!({"jsonrpc":"2.0","id":14,"method":"tools/call","params":{"name":"printer_control_status","arguments":{"printer_id":"bambu_x1c_virtual","action":"advance_sim","target_layer":84}}}),
        json!({"jsonrpc":"2.0","id":15,"method":"tools/call","params":{"name":"printer_control_status","arguments":{"printer_id":"bambu_x1c_virtual","action":"pause"}}}),
        json!({"jsonrpc":"2.0","id":16,"method":"tools/call","params":{"name":"printer_control_status","arguments":{"printer_id":"bambu_x1c_virtual","action":"resume"}}}),
        json!({"jsonrpc":"2.0","id":17,"method":"tools/call","params":{"name":"project_close","arguments":{"save_before_close":false}}}),
        json!({"jsonrpc":"2.0","id":18,"method":"tools/call","params":{"name":"fs_read","arguments":{"rel_path":"../etc/passwd"}}}),
        json!({"jsonrpc":"2.0","id":19,"method":"tools/call","params":{"name":"project_save","arguments":{"snapshot_label":"subproc_ckpt"}}}),
        json!({"jsonrpc":"2.0","id":20,"method":"tools/call","params":{"name":"project_close","arguments":{"save_before_close":false}}}),
        json!({"jsonrpc":"2.0","id":21,"method":"unknown/method"}),
    ];

    {
        let stdin = child.stdin.as_mut().unwrap();
        for r in &reqs {
            writeln!(stdin, "{}", r).unwrap();
        }
    }

    let output = child.wait_with_output().expect("wait solid-mcp");
    assert!(output.status.success());
    let stdout = String::from_utf8(output.stdout).unwrap();
    let lines: Vec<Value> = stdout
        .lines()
        .filter(|l| !l.trim().is_empty())
        .map(|l| serde_json::from_str(l).unwrap())
        .collect();

    assert_eq!(lines.len(), 21);
    assert_eq!(lines[0]["result"]["serverInfo"]["name"], "solid-mcp");
    assert_eq!(lines[0]["result"]["serverInfo"]["version"], "3.0.0");
    assert_eq!(lines[1]["result"]["tools"].as_array().unwrap().len(), 65);
    assert_eq!(lines[2]["result"]["structuredContent"]["status"]["open"], true);
    assert_eq!(
        lines[3]["result"]["structuredContent"]["zoom"]["bubble_up_chain"]["l0_whole_robot_tco_cny"],
        1728.0
    );
    assert_eq!(lines[4]["result"]["structuredContent"]["bom_unit_tco_cny"], 1666.0);
    // id=10: printer_list_devices
    assert_eq!(lines[9]["result"]["structuredContent"]["count"], 1);
    // The actual 14-piece reference includes a 280 mm frame, and missing
    // references are an error too. Neither case may publish a scaled job.
    assert_eq!(lines[10]["result"]["isError"],true);
    assert_eq!(lines[10]["result"]["structuredContent"]["error_code"],"slice_error");
    assert!(!pb_dir.exists());
    // id=12: confirmed=false safety gate -> confirmation_required!
    assert_eq!(lines[11]["result"]["isError"], true);
    assert_eq!(
        lines[11]["result"]["structuredContent"]["error_code"],
        "confirmation_required"
    );
    // An unissued path never acknowledges a print or controls. A separate
    // test drives the entire session on a released Fab plate.
    assert_eq!(lines[12]["result"]["structuredContent"]["error_code"],"eight_gates_not_passed");
    for reply in &lines[12..16] {assert_eq!(reply["result"]["isError"],true);}
    // id=17: dirty guard
    assert_eq!(lines[16]["result"]["isError"], true);
    assert_eq!(
        lines[16]["result"]["structuredContent"]["error_code"],
        "dirty_guard_required"
    );
    // id=18: sandbox violation
    assert_eq!(lines[17]["result"]["isError"], true);
    assert_eq!(
        lines[17]["result"]["structuredContent"]["error_code"],
        "sandbox_violation"
    );
    // id=19..20: save & close
    assert_eq!(lines[18]["result"]["structuredContent"]["status"]["dirty"], false);
    assert_eq!(lines[19]["result"]["structuredContent"]["closed"]["status"], "closed");
    // id=21: unknown method
    assert_eq!(lines[20]["error"]["code"], -32601);

    let _ = std::fs::remove_dir_all(&ws);
}

#[test]
fn dual_cad_zero_hardcoding_end_to_end_synthetic_non_adora_stl_and_real_adora_urdf() {
    let bin = env!("CARGO_BIN_EXE_solid-mcp");
    let ws = std::env::temp_dir().join(format!("solid_v20_dual_cad_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&ws);
    std::fs::create_dir_all(&ws).unwrap();

    // ---- Model B (Zero Hardcoding Proof): Brand-new synthetic non-Adora 3-part mechanical assembly ----
    // housing (130x85x40mm) + motor_mount (34x26x12mm) + tiny M3 washer (10mm dia x 1.5mm thick)
    let synth_stl = ws.join("test_drone_gimbal.stl");
    let mut ascii = String::new();
    let append_solid = |out: &mut String, name: &str, tris: &[[[f64; 3]; 3]], shift: [f64; 3]| {
        out.push_str(&format!("solid {}\n", name));
        for &[a, b, c] in tris {
            let p0 = [a[0] + shift[0], a[1] + shift[1], a[2] + shift[2]];
            let p1 = [b[0] + shift[0], b[1] + shift[1], b[2] + shift[2]];
            let p2 = [c[0] + shift[0], c[1] + shift[1], c[2] + shift[2]];
            out.push_str("  facet normal 0 0 1\n    outer loop\n");
            out.push_str(&format!("      vertex {:.4} {:.4} {:.4}\n", p0[0], p0[1], p0[2]));
            out.push_str(&format!("      vertex {:.4} {:.4} {:.4}\n", p1[0], p1[1], p1[2]));
            out.push_str(&format!("      vertex {:.4} {:.4} {:.4}\n", p2[0], p2[1], p2[2]));
            out.push_str("    endloop\n  endfacet\n");
        }
        out.push_str(&format!("endsolid {}\n", name));
    };
    append_solid(
        &mut ascii,
        "gimbal_housing",
        &solid_ingest::assembly::make_box_triangles([130.0, 85.0, 40.0]),
        [0.0, 0.0, 20.0],
    );
    append_solid(
        &mut ascii,
        "motor_mount",
        &solid_ingest::assembly::make_box_triangles([34.0, 26.0, 12.0]),
        [0.0, 0.0, 56.0],
    );
    append_solid(
        &mut ascii,
        "m3_washer",
        &solid_ingest::assembly::make_cylinder_triangles(5.0, 1.5, 16),
        [14.0, 0.0, 64.0],
    );
    std::fs::write(&synth_stl, ascii).unwrap();

    let synth_out = ws.join("synth_out");
    let synth_beads = ws.join("synth_beads");
    let synth_units = ws.join("synth_units");

    let mut child = Command::new(bin)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("spawn solid-mcp for dual-CAD test");

    let reqs = [
        json!({"jsonrpc":"2.0","id":1,"method":"initialize","params":{}}),
        json!({"jsonrpc":"2.0","id":2,"method":"tools/call","params":{"name":"project_new","arguments":{"name":"DroneGimbalV2","root_dir":ws.display().to_string(),"template":"universal"}}}),
        json!({"jsonrpc":"2.0","id":3,"method":"tools/call","params":{"name":"cad_load_assembly","arguments":{"path":synth_stl.display().to_string(),"batch_qty":150,"out_dir":synth_out.display().to_string()}}}),
        json!({"jsonrpc":"2.0","id":4,"method":"tools/call","params":{"name":"assembly_peel_explode","arguments":{"view_mode":"peel","peel_factor":0.8,"toggle_part_ids":["gimbal_housing"]}}}),
        json!({"jsonrpc":"2.0","id":5,"method":"tools/call","params":{"name":"node_explore_options","arguments":{"part_id":"m3_washer","batch_qty":150}}}),
        json!({"jsonrpc":"2.0","id":6,"method":"tools/call","params":{"name":"assembly_group_atomic","arguments":{"unit_id":"unit_gimbal_shell","unit_name":"云台外壳整体开模单元","part_ids":["gimbal_housing"],"locked_indivisible":true,"process":"mold"}}}),
        json!({"jsonrpc":"2.0","id":7,"method":"tools/call","params":{"name":"node_commit_decision","arguments":{"unit_id":"unit_gimbal_shell","process":"mold","state":"committed"}}}),
        json!({"jsonrpc":"2.0","id":8,"method":"tools/call","params":{"name":"node_commit_decision","arguments":{"part_id":"motor_mount","process":"fdm","state":"committed"}}}),
        json!({"jsonrpc":"2.0","id":9,"method":"tools/call","params":{"name":"node_commit_decision","arguments":{"part_id":"m3_washer","process":"standard_hardware","state":"committed"}}}),
        json!({"jsonrpc":"2.0","id":10,"method":"tools/call","params":{"name":"assembly_set_color_code","arguments":{"mode":"progress"}}}),
        json!({"jsonrpc":"2.0","id":11,"method":"tools/call","params":{"name":"fab_slice_beads","arguments":{"part_id":"motor_mount","layer_height_mm":0.20,"infill_pct":20.0,"infill_pattern":"gyroid","out_dir":synth_beads.display().to_string()}}}),
        json!({"jsonrpc":"2.0","id":12,"method":"tools/call","params":{"name":"deliver_by_atomic_units","arguments":{"out_dir":synth_units.display().to_string()}}}),
        json!({"jsonrpc":"2.0","id":13,"method":"tools/call","params":{"name":"project_save","arguments":{"snapshot_label":"drone_v2_verified"}}}),
    ];

    {
        let stdin = child.stdin.as_mut().unwrap();
        for r in &reqs {
            writeln!(stdin, "{}", r).unwrap();
        }
    }

    let output = child.wait_with_output().expect("wait solid-mcp dual-CAD");
    assert!(output.status.success());
    let lines: Vec<Value> = String::from_utf8(output.stdout)
        .unwrap()
        .lines()
        .filter(|l| !l.trim().is_empty())
        .map(|l| serde_json::from_str(l).unwrap())
        .collect();
    assert_eq!(lines.len(), reqs.len());

    // Verify zero-hardcoding load of synthetic non-Adora 3-part assembly
    let loaded = &lines[2]["result"]["structuredContent"]["assembly"];
    assert_eq!(loaded["assembly_name"], "test_drone_gimbal");
    assert_eq!(loaded["parts"].as_array().unwrap().len(), 3);
    assert!(!loaded.to_string().to_lowercase().contains("adora"));

    // Verify peel offsets non-zero for peeled outer housing
    let off = &lines[3]["result"]["structuredContent"]["offsets_mm"]["gimbal_housing"];
    let mag = off[0].as_f64().unwrap().hypot(off[1].as_f64().unwrap()).hypot(off[2].as_f64().unwrap());
    assert!(mag > 5.0, "peeled housing must displace cleanly, got {:?}", off);

    // Verify tiny M3 washer auto-detected as StandardHardware
    let washer_part = &lines[4]["result"]["structuredContent"]["part"];
    assert_eq!(washer_part["metrics"]["is_tiny_hardware"], true);
    assert_eq!(washer_part["recommended_process"], "standard_hardware");

    // Verify atomic unit lock + 100% committed rollup
    assert_eq!(lines[5]["result"]["structuredContent"]["unit"]["locked_indivisible"], true);
    assert_eq!(lines[8]["result"]["structuredContent"]["rollup"]["committed_parts"], 3);
    assert_eq!(lines[8]["result"]["structuredContent"]["rollup"]["progress_pct"], 100);
    assert_eq!(lines[9]["result"]["structuredContent"]["mode"], "progress");

    // Verify REAL Makepad Fab SBD1 Gyroid beads & .gcode.3mf
    let fab = &lines[10]["result"]["structuredContent"];
    assert_eq!(fab["slicer_engine"], "makepad-fab-slicer+toolpath+gcode");
    assert!(fab["role_counts"]["outer_wall"].as_u64().unwrap() > 0);
    assert!(fab["role_counts"]["infill"].as_u64().unwrap() > 0);
    assert!(fab["role_counts"]["travel"].as_u64().unwrap() > 0);
    let beads_bytes = std::fs::read(fab["beads_path"].as_str().unwrap()).unwrap();
    assert_eq!(&beads_bytes[0..4], b"SBD1");
    let bead_count = u32::from_le_bytes(beads_bytes[12..16].try_into().unwrap()) as usize;
    assert_eq!(beads_bytes.len(), 48 + bead_count * 40);

    // Verify unit-packaged delivery (3 units: Mold, FDM, StandardHardware) + SHA-256 manifest
    let deliv = &lines[11]["result"]["structuredContent"];
    assert_eq!(deliv["total_units"], 3);
    assert_eq!(deliv["status"], "draft", "{deliv}");
    let files: Vec<_> = deliv["units"].as_array().unwrap().iter()
        .flat_map(|u| u["files"].as_array().unwrap()).collect();
    for kind in ["step_ap242", "sbd1_beads", "gcode", "gcode_3mf", "hardware_bom_csv"] {
        assert!(files.iter().any(|f| f["kind"] == kind), "{kind}");
    }
    for f in files {
        let file = synth_units.join(f["rel_path"].as_str().unwrap());
        assert_eq!(solid_ingest::sha256_file(&file).unwrap().1, f["sha256"]);
    }
    assert_eq!(solid_ingest::sha256_file(&synth_units.join("units_manifest.json")).unwrap().1,
        deliv["manifest_sha256"]);
    assert!(std::path::Path::new(deliv["manifest_path"].as_str().unwrap()).is_file());

    // Verify project_save persisted 01_brief/assembly_graph.json inside .solidproj/
    let proj_path = lines[1]["result"]["structuredContent"]["status"]["project_path"]
        .as_str()
        .unwrap();
    let proj_json: Value =
        serde_json::from_slice(&std::fs::read(std::path::Path::new(proj_path).join("project.json")).unwrap()).unwrap();
    assert_eq!(proj_json["schema_v2"], true);
    assert_eq!(proj_json["assembly_graph_relpath"], "01_brief/assembly_graph.json");
    assert!(std::path::Path::new(proj_path).join("01_brief/assembly_graph.json").is_file());

    // ---- Model A: Real Adora Nano URDF end-to-end when present on M3 ----
    let adora_urdf = solid_domain::resolve_solidworks_home()
        .join("refs/adora-nano/adora_nano/adora_nano.urdf");
    if adora_urdf.is_file() {
        let mut sess = solid_cli::EngineSession::default();
        let a_out = ws.join("adora_out");
        let a_loaded = sess
            .cad_load_assembly(&adora_urdf, 200, Some(&a_out), None)
            .unwrap();
        assert!(a_loaded.assembly.parts.len() >= 20);
        let (_, _, _, offs, _) = sess
            .assembly_peel_explode(Some(solid_domain::PeelViewMode::Peel), Some(0.65), None)
            .unwrap();
        assert_eq!(offs.len(), a_loaded.assembly.parts.len());

        if let Some(open) = a_loaded.assembly.parts.iter().find(|p| !p.metrics.is_watertight) {
            let bad = ws.join("invalid_beads");
            assert!(sess.fab_slice_beads(Some(&open.part_id), None,
                0.2, 0.4, 20., "gyroid", 2, true, Some(&bad)).is_err());
            assert!(!bad.exists());
        }
        // A verified compact part still supports an individual Fab preview.
        let bracket = a_loaded
            .assembly
            .parts
            .iter()
            .find(|p| p.metrics.is_watertight && (p.part_id.contains("finger") || p.part_id.contains("wrist_cam")))
            .unwrap()
            .part_id
            .clone();
        let brep = sess
            .fab_slice_beads(
                Some(&bracket),
                None,
                0.20,
                0.40,
                20.0,
                "gyroid",
                2,
                true,
                Some(&ws.join("adora_beads")),
            )
            .unwrap();
        assert!(brep.role_counts.outer_wall > 0);
        assert!(brep.role_counts.infill > 0);
        assert!(brep.role_counts.travel > 0);

        let urep = sess
            .deliver_by_atomic_units(Some(&ws.join("adora_units")), None)
            .unwrap();
        assert!(urep.total_units >= 2);
        let invalid: Vec<_> = a_loaded.assembly.parts.iter()
            .filter(|p| p.assigned_process != solid_domain::ProcessKind::StandardHardware &&
                (!p.metrics.is_watertight || p.metrics.volume_cm3 <= 0.))
            .map(|p| p.part_id.clone()).collect();
        if !invalid.is_empty() {
            assert_eq!(urep.status, "inspection_only");
            assert_eq!(urep.invalid_solid_ids, invalid);
            assert_eq!(urep.total_files, urep.total_units + a_loaded.assembly.parts.len());
            for unit in &urep.units {
                assert_eq!(unit.files.len(), unit.part_ids.len() + 1);
                for f in &unit.files {
                    assert!(matches!(f.kind.as_str(), "inspection" | "placed_mesh_mm"));
                    let file = std::path::Path::new(&urep.out_dir).join(&f.rel_path);
                    assert_eq!(solid_ingest::sha256_file(&file).unwrap().1, f.sha256);
                }
            }
        }
        assert!(std::path::Path::new(&urep.manifest_path).is_file());
    }

    let _ = std::fs::remove_dir_all(&ws);
}

#[test]
fn v21_six_new_universal_tools_40_to_45_stdio_jsonrpc_roundtrip() {
    let bin = env!("CARGO_BIN_EXE_solid-mcp");
    let ws = std::env::temp_dir().join(format!("solid_v21_mcp_tools_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&ws);
    std::fs::create_dir_all(&ws).unwrap();

    // Create a portable non-Adora 3-part assembly STL for guaranteed cross-machine black-box testing
    let synth_stl = ws.join("drone_gimbal_3part.stl");
    let mut ascii = String::new();
    for (name, tris, shift) in [
        ("gimbal_housing", solid_ingest::assembly::make_box_triangles([120.0, 80.0, 36.0]), [0.0, 0.0, 18.0]),
        ("motor_mount", solid_ingest::assembly::make_box_triangles([42.0, 28.0, 14.0]), [0.0, 0.0, 50.0]),
        ("m3_washer", solid_ingest::assembly::make_cylinder_triangles(5.0, 1.5, 16), [16.0, 0.0, 59.0]),
    ] {
        ascii.push_str(&format!("solid {}\n", name));
        for &[a, b, c] in &tris {
            ascii.push_str("  facet normal 0 0 1\n    outer loop\n");
            for p in [a, b, c] {
                ascii.push_str(&format!(
                    "      vertex {:.4} {:.4} {:.4}\n",
                    p[0] + shift[0],
                    p[1] + shift[1],
                    p[2] + shift[2]
                ));
            }
            ascii.push_str("    endloop\n  endfacet\n");
        }
        ascii.push_str(&format!("endsolid {}\n", name));
    }
    std::fs::write(&synth_stl, ascii).unwrap();

    let out_asm = ws.join("asm");
    let mut child = Command::new(bin)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("spawn solid-mcp v0.7.0");

    let reqs = [
        json!({"jsonrpc":"2.0","id":1,"method":"initialize","params":{}}),
        json!({"jsonrpc":"2.0","id":2,"method":"tools/list"}),
        json!({"jsonrpc":"2.0","id":3,"method":"tools/call","params":{"name":"project_new","arguments":{"name":"V21UniversalTest","root_dir":ws.display().to_string(),"template":"universal"}}}),
        json!({"jsonrpc":"2.0","id":4,"method":"tools/call","params":{"name":"cad_load_assembly","arguments":{"path":synth_stl.display().to_string(),"batch_qty":200,"out_dir":out_asm.display().to_string()}}}),
        json!({"jsonrpc":"2.0","id":5,"method":"tools/call","params":{"name":"mold_analyze_demold","arguments":{"part_id":"gimbal_housing","pull_axis":"z","batch_qty":1000,"mold_steel":"al7075","cavities":1}}}),
        json!({"jsonrpc":"2.0","id":6,"method":"tools/call","params":{"name":"mold_simulate_dfm_morph","arguments":{"part_id":"gimbal_housing","batch_qty":1000,"apply_fillet_mm":2.5,"apply_draft_deg":1.5,"remove_undercuts":true,"uniform_wall_mm":2.2,"commit_step":false}}}),
        json!({"jsonrpc":"2.0","id":7,"method":"tools/call","params":{"name":"cnc_analyze_toolpath","arguments":{"part_id":"motor_mount","batch_qty":200,"material":"al6061","cutter_diameter_mm":6.0,"enlarge_fillet_mm":3.0}}}),
        json!({"jsonrpc":"2.0","id":8,"method":"tools/call","params":{"name":"sla_analyze_orientation","arguments":{"part_id":"motor_mount","batch_qty":200,"layer_thickness_mm":0.05,"wall_thickness_mm":2.0,"resin_type":"tough_engineering"}}}),
        json!({"jsonrpc":"2.0","id":9,"method":"tools/call","params":{"name":"assembly_optimize_process_mix","arguments":{"batch_qty":1000,"strategy":"balanced_optimal","target_unit_budget_cny":1800.0,"min_safety_factor":1.8}}}),
        json!({"jsonrpc":"2.0","id":10,"method":"tools/call","params":{"name":"assembly_evaluate_dfm_delta","arguments":{"batch_qty":1000}}}),
        json!({"jsonrpc":"2.0","id":11,"method":"tools/call","params":{"name":"project_save","arguments":{"snapshot_label":"v21_ckpt"}}}),
        json!({"jsonrpc":"2.0","id":12,"method":"tools/call","params":{"name":"mold_simulate_dfm_morph","arguments":{
            "part_id":"motor_mount","batch_qty":1000,"apply_fillet_mm":2.5,"apply_draft_deg":1.5,
            "remove_undercuts":true,"uniform_wall_mm":2.2,"out_dir":ws.join("morph"),
            "commit_step":solid_occt::occt_available()}}}),
    ];

    {
        let stdin = child.stdin.as_mut().unwrap();
        for r in &reqs {
            writeln!(stdin, "{}", r).unwrap();
        }
    }

    let output = child.wait_with_output().expect("wait solid-mcp v0.7.0");
    assert!(output.status.success());
    let lines: Vec<Value> = String::from_utf8(output.stdout)
        .unwrap()
        .lines()
        .filter(|l| !l.trim().is_empty())
        .map(|l| serde_json::from_str(l).unwrap())
        .collect();
    assert_eq!(lines.len(), reqs.len());

    // Verify v3.0.0 + 65 tools
    assert_eq!(lines[0]["result"]["serverInfo"]["version"], "3.0.0");
    assert_eq!(lines[1]["result"]["tools"].as_array().unwrap().len(), 65);

    // Tool 40: mold_analyze_demold
    let dm = &lines[4]["result"]["structuredContent"];
    assert_eq!(lines[4]["result"]["isError"], false);
    assert_eq!(dm["options"].as_array().unwrap().len(), 3);
    assert_eq!(dm["ejector_pins_xy_mm"].as_array().unwrap().len(), 8);

    // Tool 41: mold_simulate_dfm_morph
    let mp = &lines[5]["result"]["structuredContent"];
    assert_eq!(lines[5]["result"]["isError"], false);
    assert_eq!(mp["morph_preview"].as_array().unwrap().len(), 4);
    // A 1.5 degree draft over 36 mm exceeds the 0.8 mm offset budget.
    assert_eq!(mp["geometry_verified"], false);
    assert!(mp["blocked_reason"].as_str().is_some_and(|s|!s.is_empty()));
    assert_eq!(mp["before_unit_cny"],mp["after_unit_cny"]);
    assert_eq!(mp["strength_pass"], false);
    assert_eq!(mp["strength_evaluated"], false);
    assert!(mp["safety_factor_after"].is_null());

    // Tool 42: cnc_analyze_toolpath
    let cnc = &lines[6]["result"]["structuredContent"];
    assert_eq!(lines[6]["result"]["isError"], false);
    assert_eq!(cnc["options"].as_array().unwrap().len(), 3);
    assert!(cnc["toolpath_pts_mm"].as_array().unwrap().len() >= 32);

    // Tool 43: sla_analyze_orientation (exact layer count closure)
    let sla = &lines[7]["result"]["structuredContent"];
    assert_eq!(lines[7]["result"]["isError"], false);
    for opt in sla["options"].as_array().unwrap() {
        let h = opt["tilted_height_mm"].as_f64().unwrap();
        let layers = opt["total_layers"].as_u64().unwrap();
        assert_eq!(layers, (h / 0.05 - 1e-7).ceil().max(1.0) as u64);
        if opt["recommended"] == true {
            assert_eq!(opt["drain_holes_mm"],sla["drain_holes_mm"]);
            assert_eq!(opt["trapped_sections"],0);
        }
    }

    // Tool 44: assembly_optimize_process_mix (Pareto 100% closure)
    let opt = &lines[8]["result"]["structuredContent"];
    assert_eq!(lines[8]["result"]["isError"], false);
    let share_sum: f64 = opt["pareto_units"]
        .as_array()
        .unwrap()
        .iter()
        .map(|u| u["cost_share_pct"].as_f64().unwrap())
        .sum();
    assert!((share_sum - 100.0).abs() <= 0.05);
    assert_eq!(opt["tco_curves"]["points"].as_array().unwrap().len(), 8);
    assert_eq!(opt["safety_guardrail_pass"], true);

    // Tool 45: assembly_evaluate_dfm_delta
    let dfm = &lines[9]["result"]["structuredContent"];
    assert_eq!(lines[9]["result"]["isError"], false);
    assert_eq!(dfm["strength_guardrail_pass"], true);

    let r=&lines[11]["result"];
    assert_eq!(r["isError"],false,"{:?}",r["content"]);
    let edited=&r["structuredContent"];
    assert_eq!(edited["geometry_verified"],true,"{:?}",edited["blocked_reason"]);
    assert_eq!(edited["through_open"],true);
    assert!((edited["measured_floor_mm"].as_f64().unwrap()-2.2).abs()<0.001);
    assert_eq!(edited["strength_evaluated"],false);
    if solid_occt::occt_available(){
        assert_eq!(edited["occt_verified"],true);
        let check=solid_occt::inspect_step_brep(std::path::Path::new(edited["committed_step_path"].as_str().unwrap())).unwrap();
        assert_eq!(check.solid_count,1);
        assert!((check.volume_cm3-edited["after_volume_cm3"].as_f64().unwrap()).abs()<0.0001);
    }

    // Verify project.json non-destructive integrity
    let proj_path = lines[2]["result"]["structuredContent"]["status"]["project_path"]
        .as_str()
        .unwrap();
    let pj: Value = serde_json::from_slice(
        &std::fs::read(std::path::Path::new(proj_path).join("project.json")).unwrap(),
    )
    .unwrap();
    assert_eq!(pj["name"], "V21UniversalTest");
    assert!(pj["manifest_entries"].as_array().unwrap().len() >= 5);

    let _ = std::fs::remove_dir_all(&ws);
}

#[test]
fn v22_four_physics_tools_46_to_49_stdio_jsonrpc_roundtrip() {
    let bin = env!("CARGO_BIN_EXE_solid-mcp");
    let ws = std::env::temp_dir().join(format!("solid_v22_mcp_tools_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&ws);
    std::fs::create_dir_all(&ws).unwrap();

    // Synthesize a non-Adora C-bracket STL with a real overhanging snap-flange (true Z-pull undercut)
    let bracket_stl = ws.join("camera_cage_bracket.stl");
    let mut tris = Vec::new();
    solid_moldflow::bvh_undercut::append_box_tris(&mut tris, [0.0, 0.0, 0.0], [120.0, 70.0, 5.0]);
    solid_moldflow::bvh_undercut::append_box_tris(&mut tris, [0.0, 0.0, 5.0], [10.0, 70.0, 34.0]);
    solid_moldflow::bvh_undercut::append_box_tris(&mut tris, [10.0, 0.0, 28.0], [52.0, 70.0, 34.0]);
    let mut ascii = String::from("solid camera_cage_bracket\n");
    for [a, b, c] in &tris {
        ascii.push_str("  facet normal 0 0 1\n    outer loop\n");
        for p in [a, b, c] {
            ascii.push_str(&format!("      vertex {:.4} {:.4} {:.4}\n", p[0], p[1], p[2]));
        }
        ascii.push_str("    endloop\n  endfacet\n");
    }
    ascii.push_str("endsolid camera_cage_bracket\n");
    std::fs::write(&bracket_stl, ascii).unwrap();

    let out_mf = ws.join("mf_out");
    let mut child = Command::new(bin)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("spawn solid-mcp v0.8.0");

    let reqs = [
        json!({"jsonrpc":"2.0","id":1,"method":"initialize","params":{}}),
        json!({"jsonrpc":"2.0","id":2,"method":"tools/list"}),
        json!({"jsonrpc":"2.0","id":3,"method":"tools/call","params":{"name":"mold_material_library","arguments":{"action":"list"}}}),
        json!({"jsonrpc":"2.0","id":4,"method":"tools/call","params":{"name":"mold_material_library","arguments":{"action":"get","material_id":"PA66+GF30"}}}),
        json!({"jsonrpc":"2.0","id":5,"method":"tools/call","params":{"name":"mold_material_library","arguments":{"action":"recommend","min_yield_mpa":60.0,"max_cost_cny_kg":60.0,"process":"mold"}}}),
        json!({"jsonrpc":"2.0","id":6,"method":"tools/call","params":{"name":"mold_simulate_packing_cooling","arguments":{"mesh_path":bracket_stl.display().to_string(),"part_id":"camera_cage_bracket","material_id":"pc_abs","batch_qty":1000,"write_openfoam_case":true,"out_dir":out_mf.display().to_string()}}}),
        json!({"jsonrpc":"2.0","id":7,"method":"tools/call","params":{"name":"mold_simulate_warpage_fea","arguments":{"mesh_path":bracket_stl.display().to_string(),"part_id":"camera_cage_bracket","material_id":"pa66_gf30","cooling_layout":"conformal","tolerance_mm":0.50,"export_calculix_inp":true,"out_dir":out_mf.display().to_string()}}}),
        json!({"jsonrpc":"2.0","id":8,"method":"tools/call","params":{"name":"mold_verify_undercut_ejector","arguments":{"mesh_path":bracket_stl.display().to_string(),"part_id":"camera_cage_bracket","pull_axis":"z","material_id":"pc_abs","pin_diameter_mm":4.0}}}),
    ];

    {
        let stdin = child.stdin.as_mut().unwrap();
        for r in &reqs {
            writeln!(stdin, "{}", r).unwrap();
        }
    }

    let output = child.wait_with_output().expect("wait solid-mcp v0.8.0");
    assert!(output.status.success());
    let stdout_str = String::from_utf8(output.stdout).unwrap();
    let lines: Vec<Value> = stdout_str
        .lines()
        .filter(|l| !l.trim().is_empty())
        .map(|l| serde_json::from_str(l).unwrap())
        .collect();
    assert_eq!(lines.len(), reqs.len());

    // Version & exact 65 tools
    assert_eq!(lines[0]["result"]["serverInfo"]["version"], "3.0.0");
    assert_eq!(lines[1]["result"]["tools"].as_array().unwrap().len(), 65);

    // Tool 46: 50 materials + get + recommend
    assert_eq!(lines[2]["result"]["structuredContent"]["total_catalog_count"], 50);
    assert_eq!(lines[2]["result"]["structuredContent"]["returned_count"], 50);
    assert_eq!(lines[3]["result"]["structuredContent"]["material"]["material_id"], "pa66_gf30");
    assert!(lines[4]["result"]["structuredContent"]["returned_count"].as_u64().unwrap() >= 5);

    // Tool 47: Packing & Conformal vs Straight Cooling + OpenFOAM CHT export
    let pc = &lines[5]["result"]["structuredContent"];
    assert_eq!(lines[5]["result"]["isError"], false);
    assert!(pc["conformal"]["cooling_time_s"].as_f64().unwrap() < pc["straight"]["cooling_time_s"].as_f64().unwrap());
    assert!(pc["cycle_time_saved_s"].as_f64().unwrap() > 0.5);
    assert!(std::path::Path::new(pc["openfoam_cht_case_dir"].as_str().unwrap()).join("system/controlDict").is_file());

    // Tool 48: 3D Hex8 Warpage FEA + PCG convergence + CalculiX C3D8I .inp
    let wp = &lines[6]["result"]["structuredContent"];
    assert_eq!(lines[6]["result"]["isError"], false);
    assert!(wp["hex_element_count"].as_u64().unwrap() >= 16);
    assert!(wp["pcg_residual"].as_f64().unwrap() < 1e-5);
    assert!(!wp["warpage_5x_samples"].as_array().unwrap().is_empty());
    assert!(std::path::Path::new(wp["calculix_inp_path"].as_str().unwrap()).is_file());

    // Tool 49: Real BVH dual-raycast undercut detection & ejector pin audit
    let uc = &lines[7]["result"]["structuredContent"];
    assert_eq!(lines[7]["result"]["isError"], false);
    assert!(uc["undercut_tri_count"].as_u64().unwrap() >= 2);
    assert!(uc["pocket_count"].as_u64().unwrap() >= 1);
    assert!(!uc["ejector_pins"].as_array().unwrap().is_empty());

    // Zero hardcoded product-name leaks in Tools 46..49 outputs!
    for line in &lines[2..] {
        let lower = line.to_string().to_ascii_lowercase();
        assert!(!lower.contains("adora"), "Unexpected hardcoded product leak in v2.2 output");
        assert!(!lower.contains("so102"), "Unexpected hardcoded product leak in v2.2 output");
    }

    let _ = std::fs::remove_dir_all(&ws);
}

#[test]
fn v23_four_occt_step_brep_and_structural_fea_tools_50_to_53_stdio_roundtrip() {
    let bin = env!("CARGO_BIN_EXE_solid-mcp");
    let ws = std::env::temp_dir().join(format!("solid_v23_mcp_tools_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&ws);
    std::fs::create_dir_all(&ws).unwrap();

    // Synthesize a slender 140 x 14 x 10 mm arm link STL for portable cross-node Tool 51/52/53 QA
    let arm_stl = ws.join("cantilever_arm_link.stl");
    let mut tris = Vec::new();
    solid_moldflow::bvh_undercut::append_box_tris(&mut tris, [0.0, 0.0, 0.0], [140.0, 14.0, 10.0]);
    let mut ascii = String::from("solid cantilever_arm_link\n");
    for [a, b, c] in &tris {
        ascii.push_str("  facet normal 0 0 1\n    outer loop\n");
        for p in [a, b, c] {
            ascii.push_str(&format!("      vertex {:.4} {:.4} {:.4}\n", p[0], p[1], p[2]));
        }
        ascii.push_str("    endloop\n  endfacet\n");
    }
    ascii.push_str("endsolid cantilever_arm_link\n");
    std::fs::write(&arm_stl, ascii).unwrap();

    let mut child = Command::new(bin)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("spawn solid-mcp v0.9.0");

    let upright = json!({
        "scenario":"cantilever_load","force_axis":"-z",
        "fixed":{"kind":"end","side":"min_x"},"loaded":{"kind":"end","side":"max_x"},
        "fdm_orientation_deg":90,"max_deflection_mm":0.05
    });
    let solve = |id, name:&str, inputs:Value| {
        let mut args=inputs;
        args["mesh_path"]=json!(arm_stl);
        json!({"jsonrpc":"2.0","id":id,"method":"tools/call","params":{"name":name,"arguments":args}})
    };
    let reqs = [
        json!({"jsonrpc":"2.0","id":1,"method":"initialize","params":{}}),
        json!({"jsonrpc":"2.0","id":2,"method":"tools/list"}),
        json!({"jsonrpc":"2.0","id":3,"method":"tools/call","params":{"name":"cad_apply_dfm_brep","arguments":{"input_path":arm_stl.display().to_string(),"process":"mold","draft_deg":1.5,"fillet_mm":2.0,"shrinkage_pct":0.55,"out_dir":ws.join("dfm_stl").display().to_string()}}}),
        json!({"jsonrpc":"2.0","id":4,"method":"tools/call","params":{"name":"fea_analyze_load","arguments":{"mesh_path":arm_stl.display().to_string(),"part_id":"cantilever_arm_link","material_id":"pla_plus","load_n":19.62,"load_axis":"-z","fixed_end":"min_x","export_calculix_inp":true,"out_dir":ws.join("fea").display().to_string()}}}),
        json!({"jsonrpc":"2.0","id":5,"method":"tools/call","params":{"name":"fea_compare_materials","arguments":{"mesh_path":arm_stl.display().to_string(),"part_id":"cantilever_arm_link","load_n":19.62,"load_axis":"-z","fixed_end":"auto_root","batch_qty":200,"min_fos_req":2.0}}}),
        solve(6,"fea_analyze_load",json!({"material_id":"pla_plus","load_n":1.5,
            "target_fos":3.71,"load_case":upright})),
        solve(7,"fea_compare_materials",json!({"materials":["pla_plus"],"load_n":1.5,
            "min_fos_req":3.71,"load_case":upright})),
        solve(8,"fea_compare_materials",json!({"materials":["pla_plus","unknown_grade"]})),
        solve(9,"fea_compare_materials",json!({"materials":["6061","al_6061_t6"]})),
        solve(10,"fea_analyze_load",json!({"load_case":upright,"fixed_end":"max_x"})),
        solve(11,"fea_analyze_load",json!({"target_fos":11})),
        solve(12,"fea_analyze_load",json!({"load_n":"unreadable"})),
    ];

    {
        let stdin = child.stdin.as_mut().unwrap();
        for r in &reqs {
            writeln!(stdin, "{}", r).unwrap();
        }
    }

    let output = child.wait_with_output().expect("wait solid-mcp v0.9.0");
    assert!(output.status.success());
    let lines: Vec<Value> = String::from_utf8(output.stdout)
        .unwrap()
        .lines()
        .filter(|l| !l.trim().is_empty())
        .map(|l| serde_json::from_str(l).unwrap())
        .collect();
    assert_eq!(lines.len(), reqs.len());

    assert_eq!(lines[0]["result"]["serverInfo"]["version"], "3.0.0");
    assert_eq!(lines[1]["result"]["tools"].as_array().unwrap().len(), 65);

    // Tool 51 on STL -> pure-Rust mesh_dfm_transform
    let dfm = &lines[2]["result"]["structuredContent"];
    assert_eq!(lines[2]["result"]["isError"], false);
    assert_eq!(dfm["geometry_backend"], "mesh_dfm_transform");
    assert_eq!(dfm["valid_solid"], true);
    assert!(std::path::Path::new(dfm["output_meshbin_path"].as_str().unwrap()).is_file());

    // Tool 52: fea_analyze_load
    let fea = &lines[3]["result"]["structuredContent"];
    assert_eq!(lines[3]["result"]["isError"], false);
    assert!(fea["max_von_mises_mpa"].as_f64().unwrap() > 1.0);
    assert!(fea["min_fos"].as_f64().unwrap() > 0.1);
    assert!(std::path::Path::new(fea["calculix_inp_path"].as_str().unwrap()).is_file());

    // Tool 53: fea_compare_materials (5 default materials ranked cleanly)
    let cmp = &lines[4]["result"]["structuredContent"];
    assert_eq!(lines[4]["result"]["isError"], false);
    let rows = cmp["rows"].as_array().unwrap();
    assert_eq!(rows.len(), 5);
    assert!(rows[0]["meets_fos_req"].as_bool().unwrap());

    let loaded=&lines[5]["result"]["structuredContent"];
    let ranked=&lines[6]["result"]["structuredContent"];
    assert_eq!(loaded["target_fos"],3.71);
    assert_eq!(loaded["layer_model"]["orientation_deg"],90);
    assert_eq!(loaded["layer_model"]["build_axis"],0);
    assert_eq!(loaded["fixed_end"],"min_x");
    assert_eq!(loaded["load_face"],"max_x");
    assert_eq!(loaded["verdict"],"WARNING");
    assert_eq!(ranked["min_fos_req"],3.71);
    assert_eq!(ranked["deflection_limit_mm"],0.05);
    let candidate=&ranked["rows"][0];
    assert_eq!(candidate["meets_fos_req"],true);
    assert_eq!(candidate["meets_limits"],false);
    for key in ["min_fos","max_disp_mm","layer_model","verdict"] {
        assert_eq!(candidate[key],loaded[key],"single/comparison mismatch for {key}");
    }
    assert_eq!(ranked["recommended_material_id"],"");
    for invalid in &lines[7..] {
        assert_eq!(invalid["result"]["isError"],true,"ignored bad argument {}",invalid["id"]);
    }

    // Zero hardcoded product leaks
    for line in &lines[2..] {
        let lower = line.to_string().to_ascii_lowercase();
        assert!(!lower.contains("adora"), "Unexpected hardcoded product leak in v2.3 output");
        assert!(!lower.contains("so102"), "Unexpected hardcoded product leak in v2.3 output");
    }

    let _ = std::fs::remove_dir_all(&ws);
}

#[test]
fn v24_four_production_tools_54_to_57_stdio_jsonrpc_roundtrip() {
    let bin = env!("CARGO_BIN_EXE_solid-mcp");
    let ws = std::env::temp_dir().join(format!("solid_v24_mcp_tools_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&ws);
    std::fs::create_dir_all(&ws).unwrap();

    // Synthesize a non-Adora 2-part assembly STL for portable cross-machine QA
    let asm_stl = ws.join("camera_pod_2part.stl");
    let mut ascii = String::new();
    for (name, dims, shift) in [
        ("base_pod", [110.0, 72.0, 30.0], [0.0, 0.0, 15.0]),
        ("tilt_arm", [120.0, 16.0, 10.0], [0.0, 0.0, 42.0]),
    ] {
        let tris = solid_ingest::assembly::make_box_triangles(dims);
        ascii.push_str(&format!("solid {}\n", name));
        for [a, b, c] in tris {
            ascii.push_str("  facet normal 0 0 1\n    outer loop\n");
            for p in [a, b, c] {
                ascii.push_str(&format!(
                    "      vertex {:.4} {:.4} {:.4}\n",
                    p[0] + shift[0],
                    p[1] + shift[1],
                    p[2] + shift[2]
                ));
            }
            ascii.push_str("    endloop\n  endfacet\n");
        }
        ascii.push_str(&format!("endsolid {}\n", name));
    }
    std::fs::write(&asm_stl, ascii).unwrap();

    let deliv_out = ws.join("deliverables");
    let jobs_db = ws.join("jobs.json");
    let gcode = ws.join("sample.gcode");
    std::fs::write(&gcode, "M83\n;LAYER:0\nG1 X10 Y10 Z0.2 E1.2\nG1 X70 Y40 Z0.2 E4.5\n;LAYER:1\nG1 X70 Y40 Z12.4 E28.0\n").unwrap();
    let proj_root = ws.join("projects");
    std::fs::create_dir_all(&proj_root).unwrap();
    let created_proj = proj_root.join("CameraPodV1.solidproj");

    let mut child = Command::new(bin)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("spawn solid-mcp v1.0.0");

    let reqs = [
        json!({"jsonrpc":"2.0","id":1,"method":"initialize","params":{}}),
        json!({"jsonrpc":"2.0","id":2,"method":"tools/list"}),
        json!({"jsonrpc":"2.0","id":3,"method":"tools/call","params":{"name":"export_process_deliverables","arguments":{"assembly_path":asm_stl.display().to_string(),"batch_qty":200,"out_dir":deliv_out.display().to_string(),"material_id":"pc_abs"}}}),
        json!({"jsonrpc":"2.0","id":4,"method":"tools/call","params":{"name":"printer_dispatch_job","arguments":{"file_path":asm_stl.display().to_string(),"printer_profile":"bambu_x1c","mode":"virtual_queue","jobs_db_path":jobs_db.display().to_string()}}}),
        json!({"jsonrpc":"2.0","id":5,"method":"tools/call","params":{"name":"octos_optimize_design","arguments":{"assembly_path":asm_stl.display().to_string(),"batch_qty":200,"target_unit_cost_cny":10000.0,"min_load_kg":1.0,"min_fos":2.0,"locked_part_ids":["base_pod"]}}}),
        json!({"jsonrpc":"2.0","id":6,"method":"tools/call","params":{"name":"project_lifecycle_op","arguments":{"action":"create","project_name":"CameraPodV1","source_path":asm_stl.display().to_string(),"project_dir":proj_root.display().to_string()}}}),
        json!({"jsonrpc":"2.0","id":7,"method":"tools/call","params":{"name":"project_lifecycle_op","arguments":{"action":"append_chat","project_dir":created_proj.display().to_string(),"role":"user","content":"200台压到1万内且末端1kg不断裂"}}}),
        json!({"jsonrpc":"2.0","id":8,"method":"tools/call","params":{"name":"project_lifecycle_op","arguments":{"action":"read_chat","project_dir":created_proj.display().to_string()}}}),
        json!({"jsonrpc":"2.0","id":9,"method":"tools/call","params":{"name":"printer_dispatch_job","arguments":{"file_path":gcode,"printer_profile":"bambu_x1c","mode":"virtual_queue","jobs_db_path":jobs_db}}}),
    ];

    {
        let stdin = child.stdin.as_mut().unwrap();
        for r in &reqs {
            writeln!(stdin, "{}", r).unwrap();
        }
    }

    let output = child.wait_with_output().expect("wait solid-mcp v1.0.0");
    assert!(output.status.success());
    let lines: Vec<Value> = String::from_utf8(output.stdout)
        .unwrap()
        .lines()
        .filter(|l| !l.trim().is_empty())
        .map(|l| serde_json::from_str(l).unwrap())
        .collect();
    assert_eq!(lines.len(), reqs.len());

    assert_eq!(lines[0]["result"]["serverInfo"]["version"], "3.0.0");
    assert_eq!(lines[1]["result"]["tools"].as_array().unwrap().len(), 65);

    // Tool 54: export_process_deliverables
    let ex = &lines[2]["result"]["structuredContent"];
    assert_eq!(lines[2]["result"]["isError"], false);
    common::check_manifest(ex, 2);
    assert!(ex["total_files"].as_u64().unwrap() >= 4);
    assert!(std::path::Path::new(ex["bom_csv_path"].as_str().unwrap()).is_file());

    // Both raw STL and otherwise valid G-code require an issued manifest.
    for i in [3,8] {
        assert_eq!(lines[i]["result"]["isError"], true);
        assert!(lines[i]["result"]["content"][0]["text"].as_str().unwrap().contains("Missing package manifest"));
    }
    assert!(!jobs_db.exists());

    // Tool 56: octos_optimize_design
    let opt = &lines[4]["result"]["structuredContent"];
    assert_eq!(lines[4]["result"]["isError"], false);
    assert_eq!(opt["plans"].as_array().unwrap().len(), 3);

    // Tool 57: project_lifecycle_op (create + append_chat + read_chat)
    assert_eq!(lines[5]["result"]["isError"], false);
    assert_eq!(lines[6]["result"]["isError"], false);
    assert_eq!(lines[6]["result"]["structuredContent"]["project_json_touched"], false);
    assert_eq!(lines[7]["result"]["structuredContent"]["chat_turn_count"], 1);

    // Zero hardcoded product leaks
    for line in &lines[2..] {
        let lower = line.to_string().to_ascii_lowercase();
        assert!(!lower.contains("adora"), "Unexpected hardcoded product leak in v2.4 output");
        assert!(!lower.contains("so102"), "Unexpected hardcoded product leak in v2.4 output");
    }

    let _ = std::fs::remove_dir_all(&ws);
}

#[test]
fn v26_sla_slice_tiles_sld1_stdio_jsonrpc_roundtrip() {
    let ws = std::env::temp_dir().join(format!("solid_v26_mcp_rt_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&ws);
    std::fs::create_dir_all(&ws).unwrap();

    // Synthetic non-Adora solid block (36x32x30 mm) for zero-hardcoding Tool 58 + Tool 54 SLD1 check
    let mut tris = Vec::new();
    solid_moldflow::bvh_undercut::append_box_tris(&mut tris, [0.0, 0.0, 0.0], [36.0, 32.0, 30.0]);
    let part_stl = ws.join("optics_housing.stl");
    solid_occt::dfm_mesh::write_binary_stl(&tris, &part_stl).expect("write test stl");

    let msla_sld = ws.join("optics_msla.sld");
    let laser_sld = ws.join("optics_laser.sld");
    let deliv_out = ws.join("deliverables_v26");

    let mut child = Command::new(env!("CARGO_BIN_EXE_solid-mcp"))
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("spawn solid-mcp v1.1.0");

    let reqs = [
        json!({"jsonrpc":"2.0","id":1,"method":"initialize","params":{}}),
        json!({"jsonrpc":"2.0","id":2,"method":"tools/list"}),
        json!({"jsonrpc":"2.0","id":3,"method":"tools/call","params":{"name":"sla_slice_tiles","arguments":{"mesh_path":part_stl.display().to_string(),"tilt_deg":35.0,"layer_height_mm":0.05,"hollow_enabled":true,"wall_thickness_mm":2.0,"lattice_infill":true,"drain_holes_enabled":true,"printer_arch":"bottom_up_msla","out_sld_path":msla_sld.display().to_string()}}}),
        json!({"jsonrpc":"2.0","id":4,"method":"tools/call","params":{"name":"sla_slice_tiles","arguments":{"mesh_path":part_stl.display().to_string(),"tilt_deg":25.0,"layer_height_mm":0.10,"hollow_enabled":true,"wall_thickness_mm":2.0,"lattice_infill":true,"drain_holes_enabled":true,"printer_arch":"top_down_laser","out_sld_path":laser_sld.display().to_string()}}}),
        json!({"jsonrpc":"2.0","id":5,"method":"tools/call","params":{"name":"export_process_deliverables","arguments":{"assembly_path":part_stl.display().to_string(),"batch_qty":200,"out_dir":deliv_out.display().to_string(),"material_id":"pc_abs","unit_overrides":{"optics_housing":"sla"}}}}),
    ];
    {
        let stdin = child.stdin.as_mut().unwrap();
        for r in &reqs {
            writeln!(stdin, "{}", r).unwrap();
        }
    }
    let output = child.wait_with_output().expect("wait solid-mcp v1.1.0");
    assert!(output.status.success());
    let lines: Vec<Value> = String::from_utf8(output.stdout)
        .unwrap()
        .lines()
        .filter(|l| !l.trim().is_empty())
        .map(|l| serde_json::from_str(l).unwrap())
        .collect();
    assert_eq!(lines.len(), reqs.len());

    assert_eq!(lines[0]["result"]["serverInfo"]["version"], "3.0.0");
    let tools = lines[1]["result"]["tools"].as_array().unwrap();
    assert_eq!(tools.len(), 65);
    assert!(tools.iter().any(|t| t["name"] == "sla_slice_tiles"));

    // Bottom-Up MSLA SLD1 verification
    assert_eq!(lines[2]["result"]["isError"], false);
    let msla = &lines[2]["result"]["structuredContent"];
    assert_eq!(msla["printer_arch"], "bottom_up_msla");
    assert!(msla["wall_tile_count"].as_u64().unwrap() > 0);
    assert!(msla["lattice_tile_count"].as_u64().unwrap() > 0);
    assert!(msla["resin_savings_pct"].as_f64().unwrap() >= 25.0);
    assert!(msla["suction_cups_before_drain"].as_u64().unwrap() > 0);
    assert_eq!(msla["suction_cups_after_drain"].as_u64().unwrap(), 0);
    assert!(msla["total_rle_rects"].as_u64().unwrap() > 0);
    assert!(msla["total_hatch_vectors"].as_u64().unwrap() > 0);
    let msla_hdr = solid_moldflow::sla_slicer::validate_sld1(&msla_sld).expect("valid MSLA SLD1");
    assert_eq!(msla_hdr.magic, *b"SLD1");

    // Top-Down Laser SLA SLD1 verification
    assert_eq!(lines[3]["result"]["isError"], false);
    let laser = &lines[3]["result"]["structuredContent"];
    assert_eq!(laser["printer_arch"], "top_down_laser");
    assert!(laser["total_hatch_vectors"].as_u64().unwrap() > 0);
    let laser_hdr = solid_moldflow::sla_slicer::validate_sld1(&laser_sld).expect("valid Laser SLD1");
    assert!(laser_hdr.flags & solid_moldflow::sla_slicer::SLD1_FLAG_TOP_DOWN_LASER != 0);

    // Tool 54 v2.6 enhancement: 05_sla/*.sld + 05_sla/sla_dfm_audit.json present & validated
    assert_eq!(lines[4]["result"]["isError"], false);
    let ex = &lines[4]["result"]["structuredContent"];
    let m = common::check_manifest(ex, 1);
    assert_eq!(m["part_processes"]["optics_housing"], "sla");
    assert!(!m["release_gates"][4]["sla_review"].as_array().unwrap().is_empty());
    let files = ex["files"].as_array().unwrap();
    assert!(files.iter().any(|f| f["relative_path"].as_str().unwrap().starts_with("05_sla/") && f["relative_path"].as_str().unwrap().ends_with(".sld") && f["validated"] == true));
    assert!(files.iter().any(|f| f["relative_path"] == "05_sla/sla_dfm_audit.json" && f["validated"] == true));
    assert!(deliv_out.join("05_sla/sla_dfm_audit.json").is_file());

    // Zero hardcoded product leaks
    for line in &lines[2..] {
        let lower = line.to_string().to_ascii_lowercase();
        assert!(!lower.contains("adora"), "Unexpected hardcoded leak in v2.6 output");
        assert!(!lower.contains("so102"), "Unexpected hardcoded leak in v2.6 output");
    }

    let _ = std::fs::remove_dir_all(&ws);
}

#[test]
fn solid_gen_neutral_models_and_named_example_are_independent() {
    use std::fs;
    let bin = env!("CARGO_BIN_EXE_solid-gen");
    let ws = std::env::temp_dir().join(format!("solid-cli-study-{}", std::process::id()));
    fs::create_dir(&ws).unwrap();
    let invoke = |args: &[&str]| {
        let output = Command::new(bin).args(args).output().unwrap();
        assert!(
            output.status.success(),
            "{args:?} {}",
            String::from_utf8_lossy(&output.stderr)
        );
        serde_json::from_slice::<Value>(&output.stdout).unwrap()
    };
    let generic = invoke(&["state", "--batch", "2", "--json"]);
    assert_eq!(generic["candidates"], json!([]));
    assert_eq!(generic["gates"], json!([]));
    assert_eq!(generic["batch_volume"], 2);
    let sample = invoke(&["state", "--template", "adora_nano", "--json"]);
    assert_eq!(sample["gates"].as_array().unwrap().len(), 8);
    assert!(sample["brief"]["project_name"]
        .as_str()
        .unwrap()
        .contains("Adora"));
    let project = invoke(&[
        "project",
        "new",
        "--name",
        "Tooling",
        "--root",
        ws.to_str().unwrap(),
        "--batch",
        "7",
        "--json",
    ]);
    let file = project["status"]["project_path"].as_str().unwrap();
    let reopened = invoke(&["state", "--project", file, "--json"]);
    assert_eq!(reopened["batch_volume"], 7);
    assert_eq!(reopened["brief"]["project_name"], "Tooling");
    assert!(reopened["zones"].as_array().unwrap().is_empty());
    let source = ws.join("m02.stl");
    let path = source.to_str().unwrap();
    let box_mesh = solid_ingest::assembly::make_box_triangles([30., 18., 4.]);
    solid_occt::dfm_mesh::write_binary_stl(&box_mesh, &source).unwrap();
    let before = fs::read(&source).unwrap();
    let normal = invoke(&["assembly", "compare", "--path", path, "--json"]);
    let scaled = invoke(&[
        "assembly",
        "compare",
        "--path",
        path,
        "--stl-unit",
        "cm",
        "--json",
    ]);
    let trials = |study: &Value| {
        let rows = study["processes"].as_array().unwrap();
        assert_eq!(rows.len(), 5);
        assert!(rows
            .iter()
            .all(|p| p["unit_cost_cny"].as_f64().unwrap() > 0.
                && !p["next_check"].as_str().unwrap().is_empty()));
        rows.iter()
            .filter(|p| !p["geometry_block"].is_null())
            .map(|p| p["process"].as_str().unwrap().to_owned())
            .collect::<Vec<_>>()
    };
    assert!(trials(&normal).is_empty());
    assert_eq!(trials(&scaled), ["fdm", "sla"]);
    assert_eq!(normal["part_id"], "m02");
    assert_eq!(normal["budget_basis"], "member");
    let destination = ws.join("review");
    let out = destination.to_str().unwrap();
    let closed = Command::new(bin)
        .args(["print", "slice", "--out", out, "--json"])
        .output()
        .unwrap();
    assert!(!closed.status.success() && !destination.exists());
    let plate = invoke(&[
        "print", "slice", "--path", path, "--part", "m02", "--out", out, "--json",
    ]);
    assert_eq!(plate["part_count"], 1);
    assert_eq!(plate["review_only"], true);
    assert_eq!(plate["parts"][0]["size_mm"], json!([30., 18., 4.]));
    assert_eq!(fs::read(&source).unwrap(), before);
    solid_occt::dfm_mesh::write_binary_stl(&box_mesh[..11], &source).unwrap();
    let shell = invoke(&["assembly", "compare", "--path", path, "--json"]);
    assert_eq!(shell["budget_basis"], "solid_stock");
    assert_eq!(trials(&shell).len(), 5);
    assert_eq!(shell["estimated_volume_cm3"].as_f64(), Some(2.16));
    fs::remove_dir_all(ws).unwrap();
}
