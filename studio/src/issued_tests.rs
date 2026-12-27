//! Use a real, verified single-member FDM job as the positive control.
//! Each negative case also regenerates the manifest and the engine reply,
//! including sizes and digests. Simple file hash mismatches cannot catch it.
use super::*;
use std::fs;

pub(super) fn challenge(s: &StudioState, original: &Value) {
    let graph = s.graph.as_ref().unwrap();
    let payload = &s.last_delivery.as_ref().unwrap().out_dir;
    let run = |case: &str, mut m: Value, mutate: &dyn Fn(&Path, &mut Value)| {
        let stage = std::env::temp_dir().join(format!("issued-test-{case}-{}", std::process::id()));
        let root = stage.join("files");
        fs::create_dir(&stage).unwrap();
        for f in m["files"].as_array().unwrap() {
            let path = f["relative_path"].as_str().unwrap();
            fs::create_dir_all(root.join(path).parent().unwrap()).unwrap();
            fs::copy(payload.join(path), root.join(path)).unwrap();
        }
        mutate(&root, &mut m);
        for f in m["files"].as_array_mut().unwrap() {
            let path = root.join(f["relative_path"].as_str().unwrap());
            f["size_bytes"] = json!(fs::metadata(&path).unwrap().len());
            f["sha256"] = json!(file_digest(&path).unwrap());
        }
        m["total_files"] = json!(m["files"].as_array().unwrap().len());
        let path = root.join("manifest.json");
        fs::write(&path, serde_json::to_vec_pretty(&m).unwrap()).unwrap();
        let report = json!({"assembly_name":m["assembly_name"],"batch_qty":m["batch_qty"],
          "files":m["files"],"total_files":m["total_files"],"manifest_path":path,
          "manifest_sha256":file_digest(&path).unwrap(),"out_dir":root,
          "bom_csv_path":root.join("01_bom/procurement_bom.csv"),
          "assembly_guide_pdf_path":root.join("07_assembly/assembly_guide_a4.pdf"),
          "all_validated":true,"release_gates_passed":8,"release_gates_total":8,
          "fdm_gcode_count":1,"mold_asset_count":0,"cnc_nc_count":0,"cnc_drawing_pdf_count":0,
          "sla_supported_stl_count":0,"sls_3mf_count":0,"sla_ctb_count":0});
        let p = Pending {
            id: 0,
            stage: stage.clone(),
            revision: original["revision"].as_str().unwrap().into(),
            input: json!({"batch_qty":original["batch_qty"],"unit_overrides":original["part_processes"],
                "workspace":original["inputs"]}),
            source: graph.source_path.clone().into(),
            approved: graph
                .parts
                .iter()
                .map(|part| (s.workspace.part_map[&part.part_id].clone(), part.clone()))
                .collect(),
        };
        let result = check(p, report);
        fs::remove_dir_all(stage).unwrap();
        if case == "valid" {
            assert!(result.is_ok(), "valid issue failed: {:?}", result.err());
        } else {
            assert!(result.is_err(), "{case} bypassed desktop validation");
        }
    };
    run("valid", original.clone(), &|_, _| {});
    run("price", original.clone(), &|_, m| {
        m["units"][0]["unit_cost_cny"] = json!(8888.75)
    });
    run("backorder", original.clone(), &|_, m| {
        m["units"][0]["committed_count"] = json!(0)
    });
    run("yield", original.clone(), &|_, m| {
        m["release_gates"][3]["yield_pct"] = json!(100.);
        m["batch_assembly_yield_pct"] = json!(100.);
    });
    run("invented measurements", original.clone(), &|root, m| {
        let path = root.join("07_assembly/datum_measurements.json");
        let mut report: Value = serde_json::from_reader(fs::File::open(&path).unwrap()).unwrap();
        report["measured"] = json!(999);
        m["release_gates"][2]["features_measured"] = json!(999);
        fs::write(&path, serde_json::to_vec_pretty(&report).unwrap()).unwrap();
    });
    run("contradictory snap count", original.clone(), &|_, m| {
        m["release_gates"][3]["snap_features"] = json!(2);
    });
    run("changed drift", original.clone(), &|_, m| {
        m["release_gates"][3]["estimated_tip_drift_mm"] = json!(24.);
    });
    run("label", original.clone(), &|_, m| {
        m["units"][0]["display_name"] = json!("Wrong assembly")
    });
    for case in ["wrong_solver", "strength", "wrong_face"] {
        let change: fn(&mut Value) = match case {
            "strength" => |r| r["layer_model"]["strength_ratio"] = json!(1.),
            "wrong_face" => |r| r["fixed_end"] = json!("triangle:999"),
            _ => |r| r["geometry_sha256"] = json!("1".repeat(64)),
        };
        run(case, original.clone(), &|root, _| {
            let path = root.join("07_assembly/member_static_load.json");
            let mut study: Value = serde_json::from_reader(fs::File::open(&path).unwrap()).unwrap();
            let member = study["members"]
                .as_object_mut()
                .unwrap()
                .values_mut()
                .next()
                .unwrap();
            assert_eq!(member["result"]["layer_model"]["strength_ratio"], 0.42);
            change(&mut member["result"]);
            fs::write(path, serde_json::to_vec_pretty(&study).unwrap()).unwrap();
        });
    }
    run("grade", original.clone(), &|root, _| {
        let path = root.join("01_bom/procurement_bom.csv");
        let csv = fs::read_to_string(&path).unwrap();
        assert!(csv.contains("PLA+"));
        fs::write(path, csv.replace("PLA+", "PETG")).unwrap();
    });
    run("missing", original.clone(), &|root, m| {
        let files = m["files"].as_array_mut().unwrap();
        let i = files.iter().position(|r| r["format"] == "BEADS").unwrap();
        fs::remove_file(root.join(files.remove(i)["relative_path"].as_str().unwrap())).unwrap();
    });
    run("unrequested", original.clone(), &|root, m| {
        fs::write(root.join("extra.nc"), b"wrong operation").unwrap();
        m["files"]
            .as_array_mut()
            .unwrap()
            .push(json!({"category":"fdm","format":"GCODE_3MF",
            "validated":true,"relative_path":"extra.nc"}));
    });
    run("geometry", original.clone(), &|_, m| {
        let g = m["geometry"]
            .as_object_mut()
            .unwrap()
            .values_mut()
            .next()
            .unwrap();
        g["slice_mesh_sha256"] = json!("0".repeat(64));
    });
    run("toolpath", original.clone(), &|root, m| {
        for item in m["files"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|r| r["format"] == "SBD1" || r["format"] == "BEADS")
        {
            let path = root.join(item["relative_path"].as_str().unwrap());
            let mut bytes = fs::read(&path).unwrap();
            *bytes.last_mut().unwrap() ^= 1;
            fs::write(path, bytes).unwrap();
        }
    });
    run("stale_guide", original.clone(), &|root, _| {
        let path = root.join("07_assembly/assembly_guide_a4.pdf");
        let mut bytes = fs::read(&path).unwrap();
        let key = b"%SS-A4 part ";
        let i = bytes.windows(key.len()).position(|row| row == key).unwrap() + key.len();
        bytes[i] ^= 1;
        fs::write(&path, bytes).unwrap();
    });
    run("empty_drawing", original.clone(), &|root, _| {
        fs::write(
            root.join("07_assembly/assembly_guide_a4.pdf"),
            b"%PDF-1.4\n%%EOF\n",
        )
        .unwrap();
    });
}
