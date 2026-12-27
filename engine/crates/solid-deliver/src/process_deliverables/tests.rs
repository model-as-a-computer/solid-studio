use super::*;

#[test]
fn export_all_five_processes_indexes_outputs_but_unsigned_parts_cannot_release() {
    let tmp = std::env::temp_dir().join(format!("solid_v30_deliv_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&tmp);
    std::fs::create_dir_all(&tmp).unwrap();

    let synth_stl = tmp.join("test_gimbal.stl");
    let mut ascii = String::new();
    for (name, dims, shift) in [
        ("housing", [110.0, 70.0, 32.0], [0.0, 0.0, 16.0]),
        ("mount", [36.0, 24.0, 12.0], [0.0, 0.0, 44.0]),
        ("arm", [85.0, 18.0, 14.0], [50.0, 0.0, 16.0]),
        ("cover", [48.0, 36.0, 10.0], [-50.0, 0.0, 16.0]),
        ("bracket", [28.0, 22.0, 12.0], [0.0, 45.0, 16.0]),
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
    std::fs::write(&synth_stl, ascii).unwrap();

    let mut overrides = HashMap::new();
    overrides.insert("housing".to_string(), "mold".to_string());
    overrides.insert("mount".to_string(), "cnc".to_string());
    overrides.insert("arm".to_string(), "sls_mjf".to_string());
    overrides.insert("cover".to_string(), "sla".to_string());
    overrides.insert("bracket".to_string(), "fdm".to_string());

    let out_dir = tmp.join("pack");
    let rep = export_process_deliverables(&ExportProcessDeliverablesRequest {
        assembly_path: Some(&synth_stl),
        active_assembly: None,
        batch_qty: 200,
        out_dir: Some(&out_dir),
        unit_overrides: Some(&overrides),
        material_id: Some("pc_abs"),
    })
    .expect("export_process_deliverables must succeed");

    assert!(!rep.all_validated);
    let manifest: serde_json::Value =
        serde_json::from_slice(&std::fs::read(&rep.manifest_path).unwrap()).unwrap();
    assert_eq!(manifest["status"], "draft");
    assert_eq!(manifest["pending_parts"], 5);
    assert_eq!(manifest["release_gates"][1]["passed"], false);
    assert_eq!(manifest["release_gates"][7]["passed"], true);
    assert!(release::inventory_matches(&out_dir, &rep.files).unwrap());
    let extra = out_dir.join("old-job.gcode");
    std::fs::write(&extra, b"stale").unwrap();
    assert!(!release::inventory_matches(&out_dir, &rep.files).unwrap());
    std::fs::remove_file(extra).unwrap();
    let path = out_dir.join(&rep.files[0].relative_path);
    let mut original = std::fs::read(&path).unwrap();
    original[0] ^= 1;
    std::fs::write(&path, original).unwrap();
    assert!(!release::inventory_matches(&out_dir, &rep.files).unwrap());
    assert_eq!(
        rep.cnc_nc_count, 0,
        "ADR-24: zero fake .nc files in CNC deliverables"
    );
    assert!(rep.cnc_drawing_pdf_count >= 1);
    assert!(rep.fdm_gcode_count >= 1);
    assert!(rep.mold_asset_count >= 2);
    assert!(rep.sls_3mf_count >= 1);
    assert!(rep.sla_supported_stl_count >= 1);
    assert!(rep.sla_ctb_count >= 1);
    assert!(rep.release_gates_passed < 8);
    assert_eq!(rep.release_gates_total, 8);
    assert!(Path::new(&rep.bom_csv_path).is_file());
    assert!(Path::new(&rep.mold_report_html_path).is_file());
    assert!(Path::new(&rep.cnc_setup_sheet_path).is_file());
    assert!(Path::new(&rep.sla_exposure_spec_path).is_file());
    assert!(Path::new(rep.assembly_guide_pdf_path.as_ref().unwrap()).is_file());
    assert!(Path::new(&rep.manifest_path).is_file());

    let _ = std::fs::remove_dir_all(&tmp);
}
