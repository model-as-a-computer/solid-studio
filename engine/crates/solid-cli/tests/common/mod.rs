use serde_json::Value;
use std::path::Path;

/// A successful RPC generating a draft must never imply approval for production.
pub fn check_manifest(report: &Value, pending: u64) -> Value {
    let root = Path::new(report["out_dir"].as_str().unwrap());
    let path = Path::new(report["manifest_path"].as_str().unwrap());
    assert_eq!(root.join("manifest.json"), path);
    let m: Value = serde_json::from_slice(&std::fs::read(path).unwrap()).unwrap();
    for key in [
        "files",
        "all_validated",
        "total_files",
        "batch_qty",
        "release_gates_total",
        "release_gates_passed",
    ] {
        assert_eq!(m[key], report[key], "report and manifest disagree about {key}");
    }
    let files = m["files"].as_array().unwrap();
    assert!(!files.is_empty());
    assert_eq!(m["total_files"], files.len());
    for item in files {
        assert!(root.join(item["relative_path"].as_str().unwrap()).is_file());
    }
    let gates = m["release_gates"].as_array().unwrap();
    assert_eq!(gates.len(), 8);
    assert_eq!(m["release_gates_total"], 8);
    for (i, g) in gates.iter().enumerate() {
        assert_eq!(g["id"], format!("G{}", i + 1));
        assert!(g["passed"].is_boolean());
    }
    assert_eq!(m["pending_parts"], pending);
    assert_eq!(gates[1]["pending_parts"], pending);
    assert_eq!(gates[1]["passed"], pending == 0);
    assert_eq!(gates[7]["passed"], true);
    assert_eq!(
        m["release_gates_passed"],
        gates.iter().filter(|g| g["passed"] == true).count()
    );
    if pending > 0 {
        assert_eq!(m["status"], "draft");
        assert_eq!(m["all_validated"], false);
        assert_eq!(gates[4]["structural_passed"], false);
    } else {
        assert_eq!(m["status"], "validated", "{:?}", gates);
        assert_eq!(m["all_validated"], true);
        assert_eq!(m["release_gates_passed"], 8);
        assert!(files.iter().all(|f| f["validated"] == true));
    }
    m
}
