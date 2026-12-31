mod common;
use serde_json::{json, Value};
use std::io::Write;
use std::path::Path;
use std::process::{Command, Stdio};

/// Build a closed watertight block `[0..lx, 0..ly, 0..lz]` shifted by `origin` with a true circular
/// cylindrical through-bore of diameter `bore_dia` centered at `(cx, cy)` along Z!
#[allow(clippy::too_many_arguments)]
fn make_block_with_z_bore_tris(
    lx: f64,
    ly: f64,
    lz: f64,
    cx: f64,
    cy: f64,
    bore_dia: f64,
    segs: usize,
    origin: [f64; 3],
) -> Vec<[[f64; 3]; 3]> {
    let mut tris = Vec::new();
    let r = bore_dia * 0.5;
    let sh = |p: [f64; 3]| [p[0] + origin[0], p[1] + origin[1], p[2] + origin[2]];

    // Inner cylindrical bore wall (inward-pointing normals toward bore center)
    let mut ring0 = Vec::with_capacity(segs);
    let mut ring1 = Vec::with_capacity(segs);
    for k in 0..segs {
        let ang = 2.0 * std::f64::consts::PI * (k as f64) / (segs as f64);
        let x = cx + r * ang.cos();
        let y = cy + r * ang.sin();
        ring0.push(sh([x, y, 0.0]));
        ring1.push(sh([x, y, lz]));
    }
    for k in 0..segs {
        let kn = (k + 1) % segs;
        // Winding so normal points radially inward toward (cx, cy)
        tris.push([ring0[k], ring1[kn], ring0[kn]]);
        tris.push([ring0[k], ring1[k], ring1[kn]]);
    }

    // Outer perimeter ring (`segs` points ray-cast to outer rectangle so caps & outer wall share EXACT vertices -> 0 boundary edges!)
    let mut outer0 = Vec::with_capacity(segs);
    let mut outer1 = Vec::with_capacity(segs);
    for k in 0..segs {
        let ang = 2.0 * std::f64::consts::PI * (k as f64) / (segs as f64);
        let dx = ang.cos();
        let dy = ang.sin();
        let tx = if dx > 1e-9 {
            (lx - cx) / dx
        } else if dx < -1e-9 {
            (0.0 - cx) / dx
        } else {
            f64::INFINITY
        };
        let ty = if dy > 1e-9 {
            (ly - cy) / dy
        } else if dy < -1e-9 {
            (0.0 - cy) / dy
        } else {
            f64::INFINITY
        };
        let t = tx.min(ty);
        outer0.push(sh([cx + dx * t, cy + dy * t, 0.0]));
        outer1.push(sh([cx + dx * t, cy + dy * t, lz]));
    }
    for k in 0..segs {
        let kn = (k + 1) % segs;
        // Outer side wall (outward normal)
        tris.push([outer0[k], outer0[kn], outer1[kn]]);
        tris.push([outer0[k], outer1[kn], outer1[k]]);
        // Top cap (z = lz, +Z normal)
        tris.push([ring1[k], outer1[k], outer1[kn]]);
        tris.push([ring1[k], outer1[kn], ring1[kn]]);
        // Bottom cap (z = 0, -Z normal)
        tris.push([ring0[k], outer0[kn], outer0[k]]);
        tris.push([ring0[k], ring0[kn], outer0[kn]]);
    }
    tris
}

fn append_ascii_solid(out: &mut String, name: &str, tris: &[[[f64; 3]; 3]], shift: [f64; 3]) {
    out.push_str(&format!("solid {}\n", name));
    for &[a, b, c] in tris {
        let p0 = [a[0] + shift[0], a[1] + shift[1], a[2] + shift[2]];
        let p1 = [b[0] + shift[0], b[1] + shift[1], b[2] + shift[2]];
        let p2 = [c[0] + shift[0], c[1] + shift[1], c[2] + shift[2]];
        let u = [p1[0] - p0[0], p1[1] - p0[1], p1[2] - p0[2]];
        let v = [p2[0] - p0[0], p2[1] - p0[1], p2[2] - p0[2]];
        let nx = u[1] * v[2] - u[2] * v[1];
        let ny = u[2] * v[0] - u[0] * v[2];
        let nz = u[0] * v[1] - u[1] * v[0];
        let nl = (nx * nx + ny * ny + nz * nz).sqrt().max(1e-9);
        out.push_str(&format!(
            "  facet normal {:.5} {:.5} {:.5}\n    outer loop\n",
            nx / nl,
            ny / nl,
            nz / nl
        ));
        for p in [p0, p1, p2] {
            out.push_str(&format!("      vertex {:.4} {:.4} {:.4}\n", p[0], p[1], p[2]));
        }
        out.push_str("    endloop\n  endfacet\n");
    }
    out.push_str(&format!("endsolid {}\n", name));
}

fn run_mcp_batch(reqs: &[Value]) -> Vec<Value> {
    let bin = env!("CARGO_BIN_EXE_solid-mcp");
    let mut child = Command::new(bin)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("spawn solid-mcp v3.0.0");

    {
        let stdin = child.stdin.as_mut().unwrap();
        for r in reqs {
            writeln!(stdin, "{}", r).unwrap();
        }
    }

    let output = child.wait_with_output().expect("wait solid-mcp v3.0.0");
    assert!(
        output.status.success(),
        "solid-mcp stderr: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    String::from_utf8(output.stdout)
        .unwrap()
        .lines()
        .filter(|l| !l.trim().is_empty())
        .map(|l| serde_json::from_str(l).unwrap())
        .collect()
}

fn assert_zero_legacy_leaks(lines: &[Value], domain_label: &str) {
    for (idx, line) in lines.iter().enumerate() {
        let lower = line.to_string().to_ascii_lowercase();
        for forbidden in ["adora", "so102", "so-102", "robot_arm"] {
            assert!(
                !lower.contains(forbidden),
                "Legacy domain leak '{}' found in {} response #{}: {}",
                forbidden,
                domain_label,
                idx,
                &lower[..lower.len().min(300)]
            );
        }
    }
}

fn assert_valid_vector_pdf(path: &Path) {
    assert!(path.is_file(), "PDF missing: {}", path.display());
    let bytes = std::fs::read(path).expect("read pdf");
    assert!(
        bytes.starts_with(b"%PDF-1."),
        "Invalid PDF header in {}",
        path.display()
    );
    assert!(
        bytes.len() > 4096,
        "PDF {} too small ({} bytes <= 4096)",
        path.display(),
        bytes.len()
    );
    let txt = String::from_utf8_lossy(&bytes);
    assert!(txt.contains("%%EOF"), "PDF {} missing %%EOF", path.display());
}

/// Fixture B: Non-Robot Consumer Electronics (4-part Snap-Fit IoT Enclosure, ZERO `.urdf`).
#[test]
fn v30_blind_fixture_b_iot_electronics_enclosure_zero_urdf() {
    let ws = std::env::temp_dir().join(format!("solid_v30_fixture_b_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&ws);
    std::fs::create_dir_all(&ws).unwrap();

    // Synthesize 4-part snap-fit IoT consumer electronics enclosure (ZERO .urdf!)
    let iot_stl = ws.join("iot_sensor_hub_4part.stl");
    let mut ascii = String::new();
    // 1. Top snap-fit shell
    append_ascii_solid(
        &mut ascii,
        "enclosure_top_shell",
        &solid_ingest::assembly::make_box_triangles([96.0, 64.0, 14.0]),
        [48.0, 32.0, 21.0],
    );
    // 2. Bottom shell with real Ø3.2 mm M3 mounting bore (triggers automatic brass heat-set insert Ø4.6 mm!)
    let bottom_with_m3 =
        make_block_with_z_bore_tris(96.0, 64.0, 14.0, 16.0, 16.0, 3.2, 24, [0.0, 0.0, 0.0]);
    append_ascii_solid(&mut ascii, "enclosure_bottom_shell", &bottom_with_m3, [0.0, 0.0, 0.0]);
    // 3. Internal PCB standoff boss with Ø3.2 mm hole
    let standoff_with_m3 =
        make_block_with_z_bore_tris(18.0, 18.0, 8.0, 9.0, 9.0, 3.2, 20, [7.0, 7.0, 14.05]);
    append_ascii_solid(&mut ascii, "pcb_standoff_boss", &standoff_with_m3, [0.0, 0.0, 0.0]);
    // 4. Compact USB-C bezel trim frame
    append_ascii_solid(
        &mut ascii,
        "usbc_bezel_trim",
        &solid_ingest::assembly::make_box_triangles([24.0, 12.0, 6.0]),
        [48.0, 64.1, 12.0],
    );
    std::fs::write(&iot_stl, ascii).unwrap();

    let proj_root = ws.join("projects");
    let asm_out = ws.join("asm_b");
    let iso_pdf = ws.join("enclosure_bottom_iso.pdf");
    let deliv_out = ws.join("deliverables_b");
    std::fs::create_dir_all(&proj_root).unwrap();

    let reqs = [
        json!({"jsonrpc":"2.0","id":1,"method":"initialize","params":{}}),
        json!({"jsonrpc":"2.0","id":2,"method":"tools/list"}),
        json!({"jsonrpc":"2.0","id":3,"method":"tools/call","params":{"name":"project_new","arguments":{"name":"IotHubV3","root_dir":proj_root.display().to_string(),"template":"empty"}}}),
        json!({"jsonrpc":"2.0","id":4,"method":"tools/call","params":{"name":"cad_load_assembly","arguments":{"path":iot_stl.display().to_string(),"batch_qty":100,"out_dir":asm_out.display().to_string()}}}),
        // Tool 59: 6-dim MDO process mix (100 -> 5000 scale, drop_enclosure)
        json!({"jsonrpc":"2.0","id":5,"method":"tools/call","params":{"name":"mdo_recommend_process_mix","arguments":{"initial_batch":100,"scale_batch":5000,"scenario_template":"drop_enclosure","surface_grade":"cosmetic_a_class","min_fos":2.0}}}),
        // Tool 60: Anisotropic wall sizing FEA on top shell
        json!({"jsonrpc":"2.0","id":6,"method":"tools/call","params":{"name":"fea_size_wall_anisotropic","arguments":{"part_id":"enclosure_top_shell","scenario_template":"drop_enclosure","load_n":15.0,"target_fos":2.0,"max_deflection_mm":1.2,"batch_qty":500}}}),
        // Tool 61: Pure-geometry datum lock + M3 heat-set insert + 3D spatial pin persistence (ZERO .urdf!)
        json!({"jsonrpc":"2.0","id":7,"method":"tools/call","params":{"name":"datum_lock_and_offset","arguments":{"spatial_pins":[{"pin_id":"pin_m3_boss","part_id":"enclosure_bottom_shell","xyz":[16.0,16.0,14.0],"comment":"M3 PCB screw boss needs brass heat-set insert"},{"pin_id":"pin_ghost_deleted","part_id":"nonexistent_deleted_part","xyz":[0.0,0.0,0.0],"comment":"must be pruned"}]}}}),
        // Tool 62: Layer 1 deformed static fit + auto non-datum relief
        json!({"jsonrpc":"2.0","id":8,"method":"tools/call","params":{"name":"assembly_verify_deformed_fit","arguments":{"auto_compensate":true}}}),
        // Tool 63: Layer 2 1,000-trial deterministic Monte Carlo batch yield
        json!({"jsonrpc":"2.0","id":9,"method":"tools/call","params":{"name":"assembly_monte_carlo_yield","arguments":{"trials":1000,"seed":20260300}}}),
        // Tool 64: Layer 3 compliant snap-fit force (12-25N) + assembled/exploded/24-frame path audit
        json!({"jsonrpc":"2.0","id":10,"method":"tools/call","params":{"name":"assembly_simulate_contact_fit","arguments":{"load_kg":0.5,"intermediate_frames":24}}}),
        // Tool 65: Real vector ISO 128 2D PDF drawing
        json!({"jsonrpc":"2.0","id":11,"method":"tools/call","params":{"name":"drawing_export_iso_2d_pdf","arguments":{"part_id":"enclosure_bottom_shell","out_pdf_path":iso_pdf.display().to_string(),"process_hint":"mold","batch_qty":500}}}),
        // Tool 54 upgraded: 5-process factory-ready deliverables + A4 Assembly Guide PDF
        json!({"jsonrpc":"2.0","id":12,"method":"tools/call","params":{"name":"export_process_deliverables","arguments":{"batch_qty":500,"out_dir":deliv_out.display().to_string(),"unit_overrides":{"enclosure_top_shell":"mold","enclosure_bottom_shell":"mold","pcb_standoff_boss":"sls_mjf","usbc_bezel_trim":"sla"}}}}),
    ];

    let lines = run_mcp_batch(&reqs);
    assert_eq!(lines.len(), reqs.len());

    // Version 3.0.0 & exact 65 tools
    assert_eq!(lines[0]["result"]["serverInfo"]["version"], "3.0.0");
    let tools = lines[1]["result"]["tools"].as_array().unwrap();
    assert_eq!(tools.len(), 76);
    for tname in [
        "mdo_recommend_process_mix",
        "fea_size_wall_anisotropic",
        "datum_lock_and_offset",
        "assembly_verify_deformed_fit",
        "assembly_monte_carlo_yield",
        "assembly_simulate_contact_fit",
        "drawing_export_iso_2d_pdf",
    ] {
        assert!(tools.iter().any(|t| t["name"] == tname), "Missing tool {}", tname);
    }

    // Zero legacy robotics leaks across ALL Fixture B tool responses!
    assert_zero_legacy_leaks(&lines[2..], "Fixture B IoT Enclosure");

    // Verify Tool 59 (6-bucket closed sum == 4)
    let mdo = &lines[4]["result"]["structuredContent"];
    assert_eq!(lines[4]["result"]["isError"], false);
    assert_eq!(mdo["total_parts"], 4);
    let bucket_sum: u64 = mdo["buckets"]
        .as_array()
        .unwrap()
        .iter()
        .map(|b| b["part_count"].as_u64().unwrap())
        .sum();
    assert_eq!(bucket_sum, 4, "6-bucket allocation must sum to total_parts");
    assert!(mdo["buckets"].as_array().unwrap().iter().any(|b| b["process"] == "sls_mjf" && b["color_hex"] == "#26d0ce"));

    // Verify Tool 61 (zero URDF, M3 heat-set insert auto-detected, deleted-part pin pruned)
    let dl = &lines[6]["result"]["structuredContent"];
    assert_eq!(lines[6]["result"]["isError"], false);
    assert_eq!(dl["urdf_hints_used"], false);
    assert!(dl["heat_set_insert_count"].as_u64().unwrap() >= 1, "Expected M3 heat-set insert auto-conversion");
    assert!(dl["locked_datums"].as_array().unwrap().iter().any(|d| d["pre_bore_diameter_mm"] == 4.6));
    assert_eq!(dl["spatial_pins"].as_array().unwrap().len(), 1, "Deleted part pin must be pruned");
    assert_eq!(dl["deleted_part_residue_count"], 0);
    assert!(Path::new(dl["feature_history_path"].as_str().unwrap()).is_file());

    // The internal boss intersects the solid top shell. An advisory
    // clearance proposal does not change the measured interference.
    let df = &lines[7]["result"]["structuredContent"];
    assert_eq!(lines[7]["result"]["isError"], false);
    assert_eq!(df["auto_compensated"], false);
    assert_eq!(df["clash_count_post"], 3);
    assert!(df["pairs"].as_array().unwrap().iter().any(|pair|{
        pair["nominal_clearance_mm"].as_f64().unwrap() < -7.0
            && [pair["part_a"].as_str(),pair["part_b"].as_str()].contains(&Some("pcb_standoff_boss"))
    }));

    // The stochastic study uses the same geometry and seed for both columns.
    let mc = &lines[8]["result"]["structuredContent"];
    assert_eq!(lines[8]["result"]["isError"], false);
    assert_eq!(mc["trials"], 1000);
    assert_eq!(mc["post_fix_yield_pct"], mc["pre_fix_yield_pct"]);
    assert_eq!(mc["cpk_post"], mc["cpk_pre"]);
    assert_eq!(mc["yield_gate_pass"], false);
    assert_eq!(mc["histogram_bins"].as_array().unwrap().len(), 20);

    // A rectangular body supplies no snap feature or insertion force.
    // Penetration in the initial pose must fail the whole motion.
    let cf = &lines[9]["result"]["structuredContent"];
    assert_eq!(lines[9]["result"]["isError"], false);
    assert_eq!(cf["snap_fits"].as_array().unwrap().len(), 0);
    assert_eq!(cf["mean_insertion_force_n"], 0.0);
    assert_eq!(cf["frame_count"], 26);
    assert!(cf["frames"][0]["penetration_count"].as_u64().unwrap() > 0);
    assert_eq!(cf["every_frame_zero_penetration"], false);

    // Verify Tool 65 (real vector ISO 2D PDF > 4 KB)
    let pdf_rep = &lines[10]["result"]["structuredContent"];
    assert_eq!(lines[10]["result"]["isError"], false);
    assert_valid_vector_pdf(&iso_pdf);
    assert!(pdf_rep["vector_segment_count"].as_u64().unwrap() > 20);
    assert!(pdf_rep["hatch_line_count"].as_u64().unwrap() > 0);

    // Verify Tool 54 (5-process BOM-driven pack: Mold + SLS .3mf + SLA .sld/.ctb + A4 Assembly PDF, ZERO fake .nc!)
    let ex = &lines[11]["result"]["structuredContent"];
    assert_eq!(lines[11]["result"]["isError"], false);
    let m = common::check_manifest(ex, 4);
    assert_eq!(m["release_gates"][3]["passed"],false);
    assert_eq!(m["part_processes"]["usbc_bezel_trim"],"sla");
    assert_eq!(m["part_processes"]["pcb_standoff_boss"],"sls_mjf");
    assert!(ex["sls_3mf_count"].as_u64().unwrap() >= 1);
    assert!(ex["sla_ctb_count"].as_u64().unwrap() >= 1);
    assert_valid_vector_pdf(Path::new(ex["assembly_guide_pdf_path"].as_str().unwrap()));
    // Strictly ZERO fake .nc files anywhere!
    let nc_count = ex["files"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|f| f["relative_path"].as_str().unwrap().ends_with(".nc"))
        .count();
    assert_eq!(nc_count, 0, "Fake .nc files must NEVER be generated");

    let _ = std::fs::remove_dir_all(&ws);
}

/// Fixture C: Non-Robot Mechanical Bearing Bracket + SLS Load Arm + FDM Cover (ZERO `.urdf`).
#[test]
fn v30_blind_fixture_c_mechanical_bearing_bracket_zero_urdf() {
    let ws = std::env::temp_dir().join(format!("solid_v30_fixture_c_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&ws);
    std::fs::create_dir_all(&ws).unwrap();

    // Synthesize 3-part non-robot mechanical bearing assembly (ZERO .urdf!)
    let mech_stl = ws.join("gearbox_bearing_bracket_3part.stl");
    let mut ascii = String::new();
    // 1. CNC Bearing Block with real machined Ø22.0 mm bearing bore!
    let bearing_block =
        make_block_with_z_bore_tris(60.0, 52.0, 24.0, 30.0, 26.0, 22.0, 36, [0.0, 0.0, 0.0]);
    append_ascii_solid(&mut ascii, "bearing_block_cnc", &bearing_block, [0.0, 0.0, 0.0]);
    // 2. Cantilevered SLS load arm (140 x 18 x 12 mm)
    append_ascii_solid(
        &mut ascii,
        "cantilever_load_arm_sls",
        &solid_ingest::assembly::make_box_triangles([140.0, 18.0, 12.0]),
        [130.1, 26.0, 12.0],
    );
    // 3. Protective FDM dust cover
    append_ascii_solid(
        &mut ascii,
        "dust_cover_fdm",
        &solid_ingest::assembly::make_box_triangles([62.0, 54.0, 10.0]),
        [30.0, 26.0, 29.1],
    );
    std::fs::write(&mech_stl, ascii).unwrap();

    let asm_out = ws.join("asm_c");
    let cnc_pdf = ws.join("bearing_block_cnc_iso.pdf");
    let deliv_out = ws.join("deliverables_c");

    let reqs = [
        json!({"jsonrpc":"2.0","id":1,"method":"initialize","params":{}}),
        json!({"jsonrpc":"2.0","id":2,"method":"tools/call","params":{"name":"cad_load_assembly","arguments":{"path":mech_stl.display().to_string(),"batch_qty":100,"out_dir":asm_out.display().to_string()}}}),
        // Tool 59: MDO recommendation at cantilever_load
        json!({"jsonrpc":"2.0","id":3,"method":"tools/call","params":{"name":"mdo_recommend_process_mix","arguments":{"initial_batch":100,"scale_batch":2000,"scenario_template":"cantilever_load","load_kg":1.5,"min_fos":2.0}}}),
        // Tool 60: Anisotropic & creep wall sizing FEA on cantilever_load_arm_sls
        json!({"jsonrpc":"2.0","id":4,"method":"tools/call","params":{"name":"fea_size_wall_anisotropic","arguments":{"part_id":"cantilever_load_arm_sls","scenario_template":"cantilever_load","load_n":24.5,"target_fos":2.0,"max_deflection_mm":1.5,"batch_qty":100}}}),
        // Tool 61: Pure-geometry Ø22.00 H7 bore detection (ZERO .urdf!)
        json!({"jsonrpc":"2.0","id":5,"method":"tools/call","params":{"name":"datum_lock_and_offset","arguments":{}}}),
        // Tool 62..64: 3-layer fit & yield verification
        json!({"jsonrpc":"2.0","id":6,"method":"tools/call","params":{"name":"assembly_verify_deformed_fit","arguments":{"auto_compensate":true}}}),
        json!({"jsonrpc":"2.0","id":7,"method":"tools/call","params":{"name":"assembly_monte_carlo_yield","arguments":{"trials":1000,"seed":42}}}),
        json!({"jsonrpc":"2.0","id":8,"method":"tools/call","params":{"name":"assembly_simulate_contact_fit","arguments":{"load_kg":1.5,"intermediate_frames":24}}}),
        // Tool 65: ISO 2D PDF on CNC bearing block -> must contain Ø22.00 H7 callout + Section A-A hatching!
        json!({"jsonrpc":"2.0","id":9,"method":"tools/call","params":{"name":"drawing_export_iso_2d_pdf","arguments":{"part_id":"bearing_block_cnc","out_pdf_path":cnc_pdf.display().to_string(),"process_hint":"cnc","batch_qty":100}}}),
        // Tool 54: Factory-ready 5-process pack (CNC STEP+ISO PDF, SLS .3mf, FDM .gcode, A4 Assembly Guide PDF, ZERO .nc!)
        json!({"jsonrpc":"2.0","id":10,"method":"tools/call","params":{"name":"export_process_deliverables","arguments":{"batch_qty":100,"out_dir":deliv_out.display().to_string(),"unit_overrides":{"bearing_block_cnc":"cnc","cantilever_load_arm_sls":"sls_mjf","dust_cover_fdm":"fdm"}}}}),
    ];

    let lines = run_mcp_batch(&reqs);
    assert_eq!(lines.len(), reqs.len());
    assert_zero_legacy_leaks(&lines[1..], "Fixture C Bearing Bracket");

    // Verify Tool 60 (Anisotropic FDM 0° vs 90° 0.42x, SLA 0.45x creep, Mold rib <= 0.60, single-source dial gauge)
    let fea = &lines[3]["result"]["structuredContent"];
    assert_eq!(lines[3]["result"]["isError"], false);
    let opts = fea["options"].as_array().unwrap();
    assert_eq!(opts.len(), 6);
    let flat=fea["fdm_original_fos"][0].as_f64().unwrap();
    let upright=fea["fdm_original_fos"][1].as_f64().unwrap();
    assert!(flat>upright && upright>0.);
    assert!((fea["fdm_flat_vs_vertical_fos_ratio"].as_f64().unwrap()-flat/upright).abs()<1e-8);
    for o in opts.iter().filter(|o|o["process"]=="fdm" && o["verification"].is_object()){
        let field=&o["verification"]["response"];
        let layer=&field["layer_model"];
        assert_eq!(layer["orientation_deg"].as_u64().unwrap() as f64,o["print_orientation_deg"].as_f64().unwrap());
        assert_eq!(layer["strength_ratio"],0.42);
        assert_eq!(layer["modulus_ratio"],0.58);
        let yield_limit=field["yield_mpa"].as_f64().unwrap();
        let equivalent=field["max_von_mises_mpa"].as_f64().unwrap().max(layer["max_traction_mpa"].as_f64().unwrap()/0.42);
        assert!((o["safety_factor"].as_f64().unwrap()-yield_limit/equivalent).abs()<1e-6);
    }
    assert!(opts.iter().any(|o| o["process"] == "fdm" && (o["constitutive_factor"].as_f64().unwrap() - 0.42).abs() < 1e-6));
    assert!(opts.iter().any(|o| o["process"] == "sla" && (o["constitutive_factor"].as_f64().unwrap() - 0.45).abs() < 1e-6));
    for o in opts {
        if o["process"] == "mold" {
            if let Some(rib) = o["recommended_ribs"].as_object() {
                assert!(rib["anti_sink_ratio"].as_f64().unwrap() <= 0.601);
            }
        }
        if o["recommended"] == true {
            assert_eq!(o["max_deflection_mm"], fea["dial_gauge_deflection_mm"]);
        }
    }

    // Verify Tool 61 detected Ø22.00 H7 (+0.021/-0.000) directly from triangle mesh!
    let dl = &lines[4]["result"]["structuredContent"];
    assert_eq!(lines[4]["result"]["isError"], false);
    assert_eq!(dl["urdf_hints_used"], false);
    let datums = dl["locked_datums"].as_array().unwrap();
    assert!(
        datums.iter().any(|d| {
            d["iso_fit_class"].as_str().map(|s| s.contains("H7")).unwrap_or(false)
                && d["draft_forbidden"] == true
                && d["nominal_diameter_mm"]
                    .as_f64()
                    .map(|dia| (dia - 22.0).abs() < 1.0)
                    .unwrap_or(false)
        }),
        "Expected pure-geometry Ø22.00 H7 bore detection, got: {:?}",
        datums
    );

    // Verify Tool 65 ISO 2D PDF contains H7 callout + Section A-A hatching!
    let pdf_rep = &lines[8]["result"]["structuredContent"];
    assert_eq!(lines[8]["result"]["isError"], false);
    assert_valid_vector_pdf(&cnc_pdf);
    let pdf_text = String::from_utf8_lossy(&std::fs::read(&cnc_pdf).unwrap()).into_owned();
    assert!(pdf_text.contains("H7"), "ISO 2D PDF must contain H7 bore tolerance callout");
    assert!(pdf_text.contains("SECTION A-A"), "ISO 2D PDF must contain SECTION A-A");
    assert!(pdf_rep["hatch_line_count"].as_u64().unwrap() >= 4);

    // Verify Tool 54 (CNC .step + .pdf with ZERO .nc, SLS .3mf, FDM .gcode, A4 Assembly Guide PDF)
    let ex = &lines[9]["result"]["structuredContent"];
    assert_eq!(lines[9]["result"]["isError"], false);
    let m = common::check_manifest(ex, 3);
    assert_eq!(m["part_processes"]["bearing_block_cnc"],"cnc");
    assert_eq!(m["part_processes"]["dust_cover_fdm"],"fdm");
    assert!(ex["cnc_drawing_pdf_count"].as_u64().unwrap() >= 1);
    assert!(ex["sls_3mf_count"].as_u64().unwrap() >= 1);
    assert_valid_vector_pdf(Path::new(ex["assembly_guide_pdf_path"].as_str().unwrap()));
    let files = ex["files"].as_array().unwrap();
    assert!(files.iter().any(|f| f["relative_path"].as_str().unwrap().starts_with("04_cnc/") && f["relative_path"].as_str().unwrap().ends_with(".step")));
    assert!(files.iter().any(|f| f["relative_path"].as_str().unwrap().starts_with("04_cnc/") && f["relative_path"].as_str().unwrap().ends_with(".pdf")));
    assert!(files.iter().any(|f| f["relative_path"].as_str().unwrap().starts_with("06_sls_mjf/") && f["relative_path"].as_str().unwrap().ends_with(".3mf")));
    assert!(
        !files.iter().any(|f| f["relative_path"].as_str().unwrap().ends_with(".nc")),
        "CNC deliverables must NEVER contain fake .nc files"
    );

    let _ = std::fs::remove_dir_all(&ws);
}

/// Fixture A: Real Robot (`adora_nano.urdf`) end-to-end v3.0 verification when present on M3.
#[test]
fn v30_blind_fixture_a_real_robot_urdf_when_present() {
    let adora_urdf = solid_domain::resolve_solidworks_home()
        .join("refs/adora-nano/adora_nano/adora_nano.urdf");
    if !adora_urdf.is_file() {
        assert!(std::env::var_os("SOLID_STRICT").is_none(), "Missing Adora fixture");
        return;
    }

    let ws = std::env::temp_dir().join(format!("solid_v30_fixture_a_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&ws);
    std::fs::create_dir_all(&ws).unwrap();
    let asm_out = ws.join("asm_a");

    let reqs = [
        json!({"jsonrpc":"2.0","id":1,"method":"initialize","params":{}}),
        json!({"jsonrpc":"2.0","id":2,"method":"tools/call","params":{"name":"cad_load_assembly","arguments":{"path":adora_urdf.display().to_string(),"batch_qty":100,"out_dir":asm_out.display().to_string()}}}),
        json!({"jsonrpc":"2.0","id":3,"method":"tools/call","params":{"name":"mdo_recommend_process_mix","arguments":{"initial_batch":100,"scale_batch":5000,"scenario_template":"cantilever_load","load_kg":1.0,"min_fos":2.0}}}),
        json!({"jsonrpc":"2.0","id":4,"method":"tools/call","params":{"name":"datum_lock_and_offset","arguments":{}}}),
        json!({"jsonrpc":"2.0","id":5,"method":"tools/call","params":{"name":"assembly_verify_deformed_fit","arguments":{"auto_compensate":true}}}),
        json!({"jsonrpc":"2.0","id":6,"method":"tools/call","params":{"name":"assembly_monte_carlo_yield","arguments":{"trials":1000,"seed":20260300}}}),
        json!({"jsonrpc":"2.0","id":7,"method":"tools/call","params":{"name":"assembly_simulate_contact_fit","arguments":{"load_kg":1.0,"intermediate_frames":24}}}),
    ];

    let lines = run_mcp_batch(&reqs);
    assert_eq!(lines.len(), reqs.len());
    let total_parts = lines[1]["result"]["structuredContent"]["assembly"]["parts"]
        .as_array()
        .unwrap()
        .len();
    assert!(total_parts >= 20);

    let parts=lines[1]["result"]["structuredContent"]["assembly"]["parts"].as_array().unwrap();
    let open=parts.iter().filter(|p|p["metrics"]["is_watertight"]==false && p["metrics"]["is_tiny_hardware"]!=true).collect::<Vec<_>>();
    let mdo = &lines[2]["result"];
    if open.is_empty() {
        assert_eq!(mdo["isError"],false);
        assert_eq!(mdo["structuredContent"]["total_parts"],total_parts);
    } else {
        // This visual URDF includes open surface meshes. They have no solid
        // volume. A valid 28-row graph cannot authorize a load-rated plan.
        assert_eq!(mdo["isError"],true);
        let why=mdo["content"][0]["text"].as_str().unwrap();
        assert!(why.contains("未完成静载校核"));
        assert!(open.iter().any(|p|why.contains(p["part_id"].as_str().unwrap())));
        assert!(mdo["structuredContent"].is_null());
    }
    for r in &lines[3..]{assert_eq!(r["result"]["isError"],false);}

    let dl = &lines[3]["result"]["structuredContent"];
    assert_eq!(lines[3]["result"]["isError"], false);
    assert_eq!(dl["urdf_hints_used"], false);
    assert!(!dl["locked_datums"].as_array().unwrap().is_empty());

    let fit=&lines[4]["result"]["structuredContent"];
    assert_eq!(fit["auto_compensated"],false);
    assert!(fit["pair_count"].as_u64().unwrap()>0);
    let pairs=fit["pairs"].as_array().unwrap();
    for (key,counter) in [("deformed_clearance_mm","clash_count_pre"),("compensated_clearance_mm","clash_count_post")] {
        assert_eq!(fit[counter],pairs.iter().filter(|p|p["unresolved"]==false && p[key].as_f64().unwrap()<0.).count());
    }
    let mc=&lines[5]["result"]["structuredContent"];
    assert_eq!(mc["trials"],1000);
    assert_eq!(mc["post_fix_yield_pct"],mc["pre_fix_yield_pct"]);
    let contact=&lines[6]["result"]["structuredContent"];
    let frames=contact["frames"].as_array().unwrap();
    assert_eq!(frames.len(),26);
    assert_eq!(contact["every_frame_zero_penetration"],frames.iter()
        .all(|f|f["penetration_count"]==0 && f["unresolved_pairs"]==0));
    assert_eq!(contact["translations_mm"].as_object().unwrap().len(),total_parts);
    let missing=contact["missing_member_studies"].as_array().unwrap();
    let measured=contact["coupled_tip_drift_mm"].as_f64();
    assert_eq!(measured.is_some(),missing.is_empty());
    assert_eq!(contact["tip_drift_pass"],measured.is_some_and(|v|v<=contact["tip_drift_limit_mm"].as_f64().unwrap()));

    let _ = std::fs::remove_dir_all(&ws);
}

/// Approval of an exact single-member FDM job requires passing every gate.
/// Replaying the approval with a different source identity must fail.
#[test]
fn v30_approved_fdm_revision_and_stale_control() {
    let ws = std::env::temp_dir().join(format!("solid_v30_approved_{}",std::process::id()));
    std::fs::create_dir_all(&ws).unwrap();
    let model=ws.join("spacer.stl");
    let mut ascii=String::new();
    append_ascii_solid(&mut ascii,"spacer",&solid_ingest::assembly::make_box_triangles([58.,32.,12.]),[29.,16.,6.]);
    std::fs::write(&model,ascii).unwrap();
    let digest=solid_ingest::assembly::source_sha256(&model).unwrap();
    let ticket=json!({
        "revision":digest,"source_sha256":digest,
        "units":[{"id":"u0","label":"spacer","locked":true,"members":["spacer"]}],
        "load_kg":1.0,"committed":["spacer"],"powder":"PA12-GF",
        "fdm":{"layer_height_mm":0.2,"nozzle_mm":0.4,"infill_pct":30.0,"wall_loops":4,
            "support_enabled":true,"filament":"PETG-CF","infill_pattern":"gyroid"},
        "settings":{"batch_qty":120,"printer":"BambuX1C","resin":"pc_abs","goal":{"target_safety":2.5,"load_kg":1.0},
            "mechanical_by_part":{"spacer":{
                "boundary":{"scenario":"cantilever_load","force_axis":"-z","fixed":{"kind":"auto"},
                    "loaded":{"kind":"auto"},"fdm_orientation_deg":0,"max_deflection_mm":1.0},
                "materials":{"filament":"PETG-CF","powder":"PA12-GF","resin":"pc_abs"}
            }}
        }
    });
    let mut stale=ticket.clone();
    stale["source_sha256"]=json!("0".repeat(64));
    let call=|id,folder:&str,approval:Value|json!({"jsonrpc":"2.0","method":"tools/call","id":id,"params":{
        "name":"export_process_deliverables","arguments":{"out_dir":ws.join(folder),"batch_qty":120,"material_id":"pc_abs",
        "workspace":approval,"unit_overrides":{"spacer":"fdm"}}
    }});
    let mut wrong_quantity=call(4,"wrong-batch",ticket.clone());
    wrong_quantity["params"]["arguments"]["batch_qty"]=json!(240);
    let responses=run_mcp_batch(&[
        json!({"id":1,"jsonrpc":"2.0","method":"tools/call","params":{
            "name":"cad_load_assembly","arguments":{"path":model,"batch_qty":120,"out_dir":ws.join("cache")}}}),
        call(2,"published",ticket.clone()),
        call(3,"stale",stale),wrong_quantity,
        call(5,"published",ticket),
    ]);
    assert_eq!(responses.len(),5);
    for r in &responses[..2] {
        assert_eq!(r["result"]["isError"],false,"{}",r["result"]["content"][0]["text"]);
    }
    let ex=&responses[1]["result"]["structuredContent"];
    let m=common::check_manifest(ex,0);
    assert_eq!(m["part_processes"]["spacer"],"fdm");
    assert_eq!(m["source_sha256"],digest);
    assert_eq!(m["batch_qty"],120);
    assert_eq!(ex["fdm_gcode_count"],1);
    assert_eq!(responses[2]["result"]["isError"],true);
    assert_eq!(responses[3]["result"]["isError"],true);
    assert_eq!(responses[4]["result"]["isError"],true);
    assert!(!ws.join("stale").exists());
    assert!(!ws.join("wrong-batch").exists());
    assert!(!std::fs::read_dir(&ws).unwrap().flatten().any(|e|e.file_name().to_string_lossy().starts_with(".engine-stage")));
    assert_eq!(solid_ingest::sha256_file(&ws.join("published/manifest.json")).unwrap().1,
        ex["manifest_sha256"].as_str().unwrap());
    assert_eq!(m["all_validated"],true,"{}",m["release_gates"]);
    let file = m["files"].as_array().unwrap().iter().find(|f|f["format"]=="GCODE").unwrap();
    let db = ws.join("test-queue.json");
    let print = |id, profile:&str| json!({"id":id,"jsonrpc":"2.0","method":"tools/call","params":{
        "name":"printer_dispatch_job","arguments":{
            "file_path":ws.join("published").join(file["relative_path"].as_str().unwrap()),
            "manifest_path":ex["manifest_path"],"manifest_sha256":ex["manifest_sha256"],
            "revision":digest,"mode":"virtual_queue","jobs_db_path":db,"printer_profile":profile
        }
    }});
    let queued=run_mcp_batch(&[print(6,"klipper_voron"),print(7,"formlabs_form4"),print(8,"bambu_x1c")]);
    assert_eq!(queued.len(),3);
    for row in &queued[..2] {
        assert_eq!(row["result"]["isError"],true);
        assert!(row["result"]["content"][0]["text"].as_str().unwrap().contains("plate profile"));
    }
    assert_eq!(queued[2]["result"]["isError"],false,"{}",queued[2]);
    let history:Vec<Value>=serde_json::from_slice(&std::fs::read(db).unwrap()).unwrap();
    assert_eq!(history.len(),1);
    assert_eq!(history[0]["file_sha256"],file["sha256"]);
    assert_eq!(history[0]["printer_profile"],"bambu_x1c");
    assert_eq!(history[0]["job_id"],queued[2]["result"]["structuredContent"]["job_id"]);

    let plate=ws.join("published").join(file["relative_path"].as_str().unwrap()).with_extension("gcode.3mf");
    let start=|id,tray,confirmed|json!({"id":id,"jsonrpc":"2.0","method":"tools/call","params":{
        "name":"printer_send_and_start","arguments":{
            "printer_id":"bambu_x1c_virtual","plate_job_path":plate,"ams_tray_index":tray,
            "manifest_sha256":ex["manifest_sha256"],"revision":digest,"confirmed":confirmed
        }
    }});
    let control=|id,action:&str|json!({"id":id,"jsonrpc":"2.0","method":"tools/call","params":{
        "name":"printer_control_status","arguments":{"printer_id":"bambu_x1c_virtual","action":action}
    }});
    let mut wrong=start(9,3,true);
    wrong["params"]["arguments"]["revision"]=json!("0".repeat(64));
    let mut seek=control(16,"advance_sim");
    seek["params"]["arguments"]["target_layer"]=json!(2);
    let result=run_mcp_batch(&[
        wrong,start(10,3,false),start(11,1,true),start(12,3,true),start(13,3,true),
        control(14,"pause"), control(15,"resume"),seek,control(17,"stop"),
        start(18,3,true),control(19,"advance_sim"),control(20,"status")
    ]);
    assert_eq!(result.len(),12);
    for (i,response) in result.iter().enumerate(){
        assert_eq!(response["result"]["isError"],matches!(i,0|1|2|4),"i={i}: {response}");
    }
    for (i,state) in [(3,"Printing"),(5,"Paused"),(6,"Printing"),(7,"Printing"),(8,"Cancelled"),
        (9,"Printing"),(10,"Completed"),(11,"Completed")]{
        let s=&result[i]["result"]["structuredContent"]["job_status"];
        assert_eq!(s["state"],state,"{s}");
        assert_eq!(s["total_layers"],history[0]["layer_count"]);
        assert_eq!(s["ams_material"],"PETG-CF");
        assert_eq!(s["ams_tray_index"],3);
    }
    let status=|i:usize|&result[i]["result"]["structuredContent"]["job_status"];
    assert!(status(7)["current_layer"].as_u64().unwrap()>=2);
    assert_eq!(status(10)["current_layer"],history[0]["layer_count"]);
    assert_eq!(status(11)["progress_pct"].as_f64(),Some(100.));
    // Even a matching digest for a rewritten manifest cannot substitute
    // for the indexed measurements, a confirmed design or a coherent plate.
    let manifest = ws.join("published/manifest.json");
    let original = std::fs::read(&manifest).unwrap();
    let job = plate.with_extension("");
    let verify = || {
        let (_,sha) = solid_ingest::sha256_file(&manifest).unwrap();
        solid_deliver::release::verify_job(&manifest,&sha,&digest,&job,"bambu_x1c")
    };
    assert_eq!(verify().unwrap(),file["sha256"]);
    for (target, altered, reason) in [
        ("/release_gates/3/passing_trials", json!(1), "G4"),
        ("/release_gates/5/sequence_sha256", json!("0".repeat(64)), "Assembly guide"),
        ("/release_gates/2/features_measured", json!(1000), "G3"),
        ("/inputs/fdm/layer_height_mm", json!(0.32), "spacer"),
    ] {
        let mut doc = m.clone();
        *doc.pointer_mut(target).unwrap() = altered;
        std::fs::write(&manifest,serde_json::to_vec_pretty(&doc).unwrap()).unwrap();
        let err=verify().unwrap_err();
        assert!(err.contains(reason),"{target}: {err}");
    }
    std::fs::write(&manifest,original).unwrap();
    std::fs::write(&plate,b"modified").unwrap();
    assert_eq!(run_mcp_batch(&[start(21,3,true)])[0]["result"]["isError"],true);
    std::fs::remove_dir_all(ws).unwrap();
}

#[test]
fn v30_between_frame_obstruction_and_open_bore() {
    use solid_ingest::assembly::make_box_triangles;
    let dir = std::env::temp_dir().join(format!("solid_stroke_{}_{}",std::process::id(),
        std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos()));
    std::fs::create_dir(&dir).unwrap();
    let mut thin=String::new();
    let plate=make_box_triangles([0.2,8.,12.]);
    append_ascii_solid(&mut thin,"moving",&plate,[0.;3]);
    append_ascii_solid(&mut thin,"fixed",&plate,[50.,0.,0.]);
    std::fs::write(dir.join("thin.stl"),thin).unwrap();
    let mut axle=String::new();
    let ring=make_block_with_z_bore_tris(60.,52.,12.,30.,26.,22.,64,[0.;3]);
    append_ascii_solid(&mut axle,"ring",&ring,[0.;3]);
    append_ascii_solid(&mut axle,"pin",&make_box_triangles([2.,2.,14.]),[30.,26.,6.]);
    std::fs::write(dir.join("axis.stl"),axle).unwrap();
    let mut spaced=String::new();
    let block=make_box_triangles([58.,32.,12.]);
    append_ascii_solid(&mut spaced,"west",&block,[0.;3]);
    append_ascii_solid(&mut spaced,"east",&block,[158.,0.,0.]);
    std::fs::write(dir.join("spaced.stl"),spaced).unwrap();
    let call=|id:u32,name:&str,arguments:Value|json!({
        "jsonrpc":"2.0","id":id,"method":"tools/call","params":{"name":name,"arguments":arguments}});
    let load=|id,name:&str|call(id,"cad_load_assembly",
        json!({"path":dir.join(name),"batch_qty":243,"out_dir":dir.join(format!("asm-{id}"))}));
    let path=|id,strokes:Value|call(id,"assembly_simulate_contact_fit",
        json!({"load_kg":1.,"intermediate_frames":24,"translations_mm":strokes}));
    let lines=run_mcp_batch(&[
        json!({"jsonrpc":"2.0","id":1,"method":"initialize","params":{}}),
        load(2,"thin.stl"),
        path(3,json!({"moving":[100,0,0],"fixed":[0,0,0]})),
        path(4,json!({"moving":[0,100,0],"fixed":[0,0,0]})),
        path(5,json!({"moving":[0,100,0]})),
        load(6,"axis.stl"),
        call(7,"assembly_verify_deformed_fit",json!({"auto_compensate":false})),
        path(8,json!({"ring":[0,0,0],"pin":[0,0,50]})),
        path(9,json!({"ring":[0,0,0],"pin":[15,0,0]})),
        load(10,"spaced.stl"),
        call(11,"assembly_simulate_contact_fit",json!({"load_kg":1.})),
        call(12,"assembly_simulate_contact_fit",json!({"load_kg":20.})),
    ]);
    assert_eq!(lines.len(),12);
    for (i,response) in lines.iter().enumerate().skip(1) {
        assert_eq!(response["result"]["isError"],i==4,"{i} {:?}",response["result"]["content"]);
    }
    let get=|index:usize|&lines[index]["result"]["structuredContent"];
    let blocked=get(2);
    assert_eq!(blocked["motion_model"],"specified_linear_translation");
    assert_eq!(blocked["every_frame_zero_penetration"],true);
    assert_eq!(blocked["continuous_path_clear"],false);
    assert!((blocked["first_contact_ratio"].as_f64().unwrap()-0.498).abs()<1e-6);
    assert_eq!(blocked["first_contact_pair"],json!(["moving","fixed"]));
    assert_eq!(get(3)["continuous_path_clear"],true);
    let pair=&get(6)["pairs"][0];
    assert_eq!(pair["approximate"],false);
    assert_eq!(pair["unresolved"],false);
    assert!((pair["nominal_clearance_mm"].as_f64().unwrap()-9.574).abs()<0.003);
    assert_eq!(get(7)["continuous_path_clear"],true);
    assert_eq!(get(8)["continuous_path_clear"],false);
    assert!(get(8)["first_contact_ratio"].as_f64().unwrap()<0.67);
    let (light,heavy)=(get(10),get(11));
    for report in [light,heavy]{
        assert_eq!(report["drift_model"],"serial_member_fea_and_rss");
        assert_eq!(report["member_displacements_mm"].as_object().unwrap().len(),2);
        assert_eq!(report["missing_member_studies"],json!([]));
        assert_eq!(report["continuous_path_clear"],true);
    }
    assert!(heavy["coupled_tip_drift_mm"].as_f64().unwrap() > light["coupled_tip_drift_mm"].as_f64().unwrap());
    assert_eq!(light["tip_drift_pass"],true);
    assert_eq!(heavy["tip_drift_pass"],false);
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn v30_cost_guardrails_and_dfm_use_the_same_member_load_studies(){
    use solid_ingest::assembly::make_box_triangles;
    let dir=std::env::temp_dir().join(format!("solid-ledger-{}-{}",std::process::id(),
        std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos()));
    std::fs::create_dir(&dir).unwrap();
    for (name,dims) in [("arm",[80.,14.,4.]),("block",[58.,32.,12.])]{
        let mut text=String::new();
        append_ascii_solid(&mut text,name,&make_box_triangles(dims),[0.;3]);
        std::fs::write(dir.join(format!("{name}.stl")),text).unwrap();
    }
    let call=|id:u32,name:&str,arguments:Value|json!({"jsonrpc":"2.0","id":id,
        "method":"tools/call","params":{"name":name,"arguments":arguments}});
    let load=|id,name:&str|call(id,"cad_load_assembly",
        json!({"path":dir.join(format!("{name}.stl")),"batch_qty":200,"out_dir":dir.join(format!("load{id}"))}));
    let mix=|id,batch,kg,cap|call(id,"assembly_optimize_process_mix",
        json!({"batch_qty":batch,"load_kg":kg,"min_safety_factor":2.5,"target_unit_budget_cny":cap}));
    let ledger=|id,kg|call(id,"assembly_evaluate_dfm_delta",json!({"load_kg":kg,"min_safety_factor":2.5}));
    let occt=solid_occt::occt_available();
    let mut steps=vec![
        json!({"jsonrpc":"2.0","id":1,"method":"initialize","params":{}}),
        load(2,"arm"),mix(3,315,1.,0.01),ledger(4,1.),mix(5,315,1.,10000.),ledger(6,1.),
        mix(7,400,20.,10000.),ledger(8,20.),
        call(9,"assembly_evaluate_dfm_delta",json!({"applied_part_ids":["arm"]})),
        call(10,"assembly_optimize_process_mix",json!({"batch_qty":4294967297_u64})),
        load(11,"block"),
        call(12,"assembly_group_atomic",json!({"unit_id":"moldtest","unit_name":"blank","part_ids":["block"],
            "process":"mold","locked_indivisible":true})),
        ledger(13,1.)];
    if occt{
        steps.extend([
            call(14,"mold_simulate_dfm_morph",json!({"part_id":"block","batch_qty":200,
                "apply_fillet_mm":2.5,"apply_draft_deg":1.5,"remove_undercuts":true,
                "uniform_wall_mm":2.2,"commit_step":true,"out_dir":dir.join("edited")})),
            ledger(15,1.),ledger(16,20.),load(17,"arm"),ledger(18,1.)]);
    }
    let results=run_mcp_batch(&steps);
    assert_eq!(results.len(),steps.len());
    for (i,response) in results.iter().enumerate().skip(1){
        assert_eq!(response["result"]["isError"],i==8 || i==9,"request {}: {:?}",i+1,response["result"]["content"]);
    }
    let get=|id:usize|&results[id-1]["result"]["structuredContent"];
    assert_eq!(get(3)["applied"],false);
    assert_eq!(get(3)["budget_pass"],false);
    assert_eq!(get(4)["batch_qty"],200);
    assert_eq!(get(5)["applied"],true);
    assert_eq!(get(5)["achieved_min_safety_factor"],get(6)["min_safety_factor"]);
    assert_eq!(get(5)["total_unit_tco_cny"],get(6)["current_unit_tco_cny"]);
    assert_eq!(get(6)["dfm_items"],json!([]));
    assert_eq!(get(7)["applied"],false);
    assert_eq!(get(7)["safety_guardrail_pass"],false);
    assert_eq!(get(8)["batch_qty"],315);
    assert_eq!(get(8)["strength_guardrail_pass"],false);
    assert_eq!(get(13)["pending_unit_savings_cny"],0.);
    if occt{
        let item=&get(15)["dfm_items"][0];
        assert_eq!(get(15)["applied_count"],1);
        assert_eq!(item["finished_mesh_sha256"],get(14)["finished_mesh_sha256"]);
        assert_eq!(item["original_mesh_sha256"],get(14)["source_mesh_sha256"]);
        assert_eq!(item["baseline_safety_factor"],get(13)["min_safety_factor"]);
        assert!(item["safety_factor"].as_f64().unwrap()<item["baseline_safety_factor"].as_f64().unwrap());
        // This shell consumes less PC/ABS but has additional tooling area.
        // The two independently repriced meshes must agree with the ledger.
        let morph=get(14);
        let ledger=get(15);
        assert_eq!(morph["before_unit_cny"],get(13)["current_unit_tco_cny"]);
        assert_eq!(morph["after_unit_cny"],ledger["current_unit_tco_cny"]);
        assert_eq!(morph["before_mold_cny"],ledger["baseline_tooling_cny"]);
        assert_eq!(morph["after_mold_cny"],ledger["current_tooling_cny"]);
        assert_eq!(morph["unit_savings_cny"].as_f64().unwrap(),-item["unit_delta_cny"].as_f64().unwrap());
        assert_eq!(morph["mold_savings_cny"].as_f64().unwrap(),-item["tooling_delta_cny"].as_f64().unwrap());
        assert!(item["tooling_delta_cny"].as_f64().unwrap()>0.);
        assert!(item["unit_delta_cny"].as_f64().unwrap()<0.);
        assert_eq!(get(16)["strength_guardrail_pass"],false);
        assert_eq!(get(18)["applied_count"],0);
    }
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn v30_finished_surfaces_change_fit_and_motion_and_use_the_same_trial_input(){
    use solid_ingest::assembly::make_box_triangles;
    let dir=std::env::temp_dir().join(format!("solid_corrected_fit_{}",std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let mut part=String::new();
    let ring=make_block_with_z_bore_tris(60.,52.,12.,30.,26.,22.,64,[0.;3]);
    append_ascii_solid(&mut part,"ring",&ring,[0.;3]);
    append_ascii_solid(&mut part,"pin",&make_box_triangles([15.48,15.48,14.]),[30.,26.,6.]);
    std::fs::write(dir.join("pair.stl"),part).unwrap();
    let call=|id:u32,name:&str,arguments:Value|json!({
        "jsonrpc":"2.0","id":id,"method":"tools/call","params":{"name":name,"arguments":arguments}});
    let group=|id,part:&str,process:&str|call(id,"assembly_group_atomic",
        json!({"unit_id":format!("g_{part}"),"unit_name":part,"part_ids":[part],"locked_indivisible":true,"process":process}));
    let fit=|id,layout:&str|call(id,"assembly_verify_deformed_fit",
        json!({"trials":1000,"auto_compensate":false,"cooling_layout":layout}));
    let path=|id|call(id,"assembly_simulate_contact_fit",json!({"load_kg":0.1,"intermediate_frames":24,
        "translations_mm":{"ring":[0,0,0],"pin":[0,0,22]}}));
    let load=|id|call(id,"cad_load_assembly",json!({"path":dir.join("pair.stl"),"batch_qty":200,"out_dir":dir.join(format!("asm-{id}"))}));
    let lines=run_mcp_batch(&[
        json!({"jsonrpc":"2.0","id":1,"method":"initialize","params":{}}),
        load(2),group(3,"pin","cnc"),group(4,"ring","fdm"),fit(5,"straight"),path(6),
        load(7),group(8,"pin","cnc"),group(9,"ring","cnc"),fit(10,"straight"),path(11),
        load(12),group(13,"pin","cnc"),group(14,"ring","mold"),fit(15,"straight"),fit(16,"conformal"),
        call(17,"assembly_monte_carlo_yield",json!({"trials":10001})),
        call(18,"assembly_verify_deformed_fit",json!({"trials":1})),
    ]);
    assert_eq!(lines.len(),18);
    for (i,v) in lines.iter().enumerate().skip(1){
        assert_eq!(v["result"]["isError"],i>=16,"{i} {:?}",v["result"]["content"]);
    }
    let get=|i:usize|&lines[i-1]["result"]["structuredContent"];
    for (sample,travel,ok) in [(5,6,false),(10,11,true)]{
        let fit:solid_domain::AssemblyDeformedFitReport=serde_json::from_value(get(sample).clone()).unwrap();
        let mc:solid_domain::AssemblyMonteCarloYieldReport=serde_json::from_value(get(sample)["sampling"].clone()).unwrap();
        assert!(mc.matches_fit(&fit));
        assert_eq!(mc.trials,1000);
        let p=&fit.pairs[0];
        assert!((p.nominal_clearance_mm-0.054).abs()<0.002);
        assert!((p.deformed_clearance_mm-if ok{0.054}else{-0.046}).abs()<0.003,"sample={sample}, pair={p:?}");
        let mut report:solid_domain::AssemblyContactFitReport=serde_json::from_value(get(travel).clone()).unwrap();
        assert!(report.motion_pass());
        assert_eq!(report.both_paths_pass(),ok);
        let finished=report.manufactured.as_mut().unwrap();
        assert_eq!(finished.motion_pass(),ok);
        assert!((finished.frames[0].min_clearance_mm-p.deformed_clearance_mm).abs()<0.001);
        assert_eq!(finished.first_contact_ratio,if ok{None}else{Some(0.)});
        finished.translations_mm.get_mut("pin").unwrap()[2]+=1.;
        assert!(!report.frames_match());
        report.manufactured=None;
        assert!(!report.both_paths_pass());
    }
    assert_eq!(get(15)["fields"]["ring"]["thermal"]["cooling"],"straight");
    assert_eq!(get(16)["fields"]["ring"]["thermal"]["cooling"],"conformal");
    assert_ne!(get(15)["fields"]["ring"]["thermal"]["vectors"],get(16)["fields"]["ring"]["thermal"]["vectors"]);
    std::fs::remove_dir_all(dir).unwrap();
}


#[test]
fn v30_assembly_slice_is_full_size_and_never_a_release(){
    let root=std::env::temp_dir().join(format!("solid_review_{}",std::process::id()));
    std::fs::create_dir_all(&root).unwrap();
    let source=root.join("rails.stl");
    let mut body=String::new();
    for (name,width,center) in [("crossbar",164.,90.),("spacer",12.,210.)]{
        append_ascii_solid(&mut body,name,&solid_ingest::assembly::make_box_triangles([width,15.,2.]),[center,8.,1.]);
    }
    std::fs::write(&source,body).unwrap();
    let out=root.join("out");
    let tool=|id,name:&str,args:Value|json!({"id":id,"jsonrpc":"2.0","method":"tools/call","params":{
        "name":name,"arguments":args}});
    let slice=|i,ids|tool(i,"printer_slice_plate",json!({"part_ids":ids,"out_dir":out}));
    let replies=run_mcp_batch(&[
        tool(1,"cad_load_assembly",json!({"path":source,"batch_qty":20,"out_dir":root.join("model")})),
        slice(2,json!(["part_from_another_assembly"])),slice(3,json!(["crossbar",false])),
        slice(4,json!([])),slice(5,json!(["spacer","crossbar"])),
    ]);
    assert_eq!(replies.len(),5);
    assert_eq!(replies[0]["result"]["isError"],false);
    for row in &replies[1..4] {assert_eq!(row["result"]["isError"],true);}
    assert_eq!(replies[4]["result"]["isError"],false,"{}",replies[4]);
    let m=&replies[4]["result"]["structuredContent"]["plate_manifest"];
    assert_eq!(m["review_only"],true);
    assert_eq!(m["total_layers"],10);
    assert_eq!(m["part_count"],2);
    assert_eq!(m["parts"][1]["size_mm"][0].as_f64(),Some(164.));
    assert!(m["robot_tco_cny"].is_null());
    assert_eq!(std::fs::read_dir(&out).unwrap().count(),1);
    let start=tool(6,"printer_send_and_start",json!({"printer_id":"bambu_x1c_virtual",
        "plate_job_path":m["gcode_3mf_path"],"confirmed":true,
        "manifest_sha256":m["gcode_sha256"],"revision":m["beads_sha256"]}));
    assert_eq!(run_mcp_batch(&[start])[0]["result"]["isError"],true);
    std::fs::remove_dir_all(root).unwrap();
}


#[test]
fn v30_unit_delivery_checks_every_member_and_rejects_stale_sources() {
    use solid_deliver::process_deliverables::{export_process_deliverables, ExportProcessDeliverablesRequest};
    use solid_domain::ProcessKind;
    use solid_ingest::sha256_file;
    let base = std::env::temp_dir().join(format!("solid_v30_members_{}", std::process::id()));
    std::fs::create_dir_all(&base).unwrap();
    let input = base.join("parts.stl");
    let mut ascii = String::new();
    for i in 0..6 {
        append_ascii_solid(&mut ascii, &format!("slot_{i}"),
            &solid_ingest::assembly::make_box_triangles([15. + i as f64, 12., 2.4]),
            [24. * i as f64, 6., 1.2]);
    }
    std::fs::write(&input, &ascii).unwrap();
    let mut session = solid_cli::EngineSession::default();
    let graph = session.cad_load_assembly(&input, 300, Some(&base.join("cache")), None)
        .unwrap().assembly;
    let parts: Vec<_> = graph.parts.iter().map(|p| p.part_id.clone()).collect();
    assert_eq!(parts.len(), 6);
    let group = "test_five";
    for invalid in [vec![parts[0].clone(), "unknown".into()], vec![parts[0].clone(); 2]] {
        assert!(session.assembly_group_atomic(Some(group), "Five", &invalid,
            true, Some(ProcessKind::Fdm)).is_err());
    }
    session.assembly_group_atomic(Some(group), "Five", &parts[..5],
        true, Some(ProcessKind::Fdm)).unwrap();
    assert!(session.assembly_group_atomic(Some(group), "Five", &parts[..2],
        true, Some(ProcessKind::Cnc)).is_err());
    let refuse = base.join("refuse");
    assert!(session.fab_slice_beads(Some(group), None, 0.2, 0.4,
        20., "gyroid", 2, true, Some(&refuse)).is_err());
    for invalid in [vec![], vec!["other".into()], vec![String::from(group); 2]] {
        assert!(session.deliver_by_atomic_units(Some(&refuse), Some(&invalid)).is_err());
        assert!(!refuse.exists());
    }
    let out = base.join("draft");
    let rep = session.deliver_by_atomic_units(Some(&out), Some(&[group.into()])).unwrap();
    assert_eq!(rep.units.len(), 1);
    assert_eq!(rep.status, "draft");
    let unit = &rep.units[0];
    assert_eq!(unit.part_ids, parts[..5]);
    for kind in ["placed_mesh_mm", "gcode", "gcode_3mf", "sbd1_beads"] {
        assert_eq!(unit.files.iter().filter(|f| f.kind == kind).count(), 5);
    }
    for entry in &unit.files {
        let path = out.join(&entry.rel_path);
        assert_eq!(sha256_file(&path).unwrap(), (entry.size_bytes, entry.sha256.clone()));
        if entry.kind == "fdm_manifest" {
            let doc: Value = serde_json::from_slice(&std::fs::read(path).unwrap()).unwrap();
            let reports = doc["sliced_parts"].as_array().unwrap();
            assert_eq!(reports.len(), 5);
            for s in reports {
                for key in ["beads_path", "gcode_path", "gcode_3mf_path"] {
                    let path = s[key].as_str().unwrap();
                    assert!(unit.files.iter().any(|f| f.rel_path == path));
                }
            }
        }
    }
    assert!(session.deliver_by_atomic_units(Some(&out), None).is_err());
    assert_eq!(sha256_file(Path::new(&rep.manifest_path)).unwrap().1, rep.manifest_sha256);
    let reject = |session: &mut solid_cli::EngineSession| {
        assert!(session.deliver_by_atomic_units(Some(&refuse), None).is_err());
        assert!(session.fab_slice_beads(Some(&parts[0]), None, 0.2, 0.4,
            20., "gyroid", 2, true, Some(&refuse)).is_err());
        assert!(export_process_deliverables(&ExportProcessDeliverablesRequest {
            assembly_path: None, active_assembly: session.assembly.as_ref(),
            batch_qty: 300, out_dir: Some(&refuse), unit_overrides: None, material_id: None,
        }).is_err());
        assert!(!refuse.exists());
        assert!(std::fs::read_dir(&base).unwrap().all(|e|
            !e.unwrap().file_name().to_string_lossy().starts_with(".engine-stage-")));
    };
    std::fs::write(&input, format!("{ascii}\n")).unwrap();
    reject(&mut session);
    std::fs::write(&input, ascii).unwrap();
    // The second part has the same triangle count but different coordinates.
    let mesh = &graph.parts[0].meshbin_path;
    std::fs::copy(&graph.parts[1].meshbin_path, mesh).unwrap();
    reject(&mut session);
    std::fs::remove_file(mesh).unwrap();
    reject(&mut session);
    std::fs::remove_dir_all(&base).unwrap();
}
