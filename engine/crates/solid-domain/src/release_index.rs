//! Shared evidence for the exporter, Studio and print queue. The index
//! checks identity and completeness. Process-specific readback is separate.
use crate::storage::{checked_child, sha256_file, visit_files};
use crate::ProcessDeliverableFile;
use serde_json::Value;
use sha2::{Digest, Sha256};
use std::collections::HashSet;
use std::fs::File;
use std::path::Path;

mod evidence;
mod outputs;
pub use outputs::{verify_geometry, Outputs};

pub const GATES: [&str; 8] = [
    "bom_closed_sum",
    "parts_committed",
    "datum_locks_verified",
    "fit_motion_and_yield",
    "process_outputs_complete",
    "assembly_guide_pdf_valid",
    "all_deliverables_validated",
    "manifest_100pct_indexed",
];

pub struct ReleaseIndex {
    pub files: Vec<ProcessDeliverableFile>,
    pub passed: usize,
    pub validated: bool,
}

/// Hash and decode the same bytes. A path replacement between two separate
/// opens must never allow a digest to identify a different manifest.
pub fn read_manifest(path: &Path) -> Result<(Value, String), String> {
    const LIMIT: u64 = 64 * 1024 * 1024;
    let parent = path.parent().ok_or("Missing package")?;
    if checked_child(parent, Path::new("manifest.json"))? != path {
        return Err("Expected manifest.json".into());
    }
    let bytes = crate::storage::read_capped(File::open(path).map_err(|e| e.to_string())?, LIMIT)?;
    let value = serde_json::from_slice(&bytes).map_err(|e| e.to_string())?;
    Ok((value, format!("{:x}", Sha256::digest(&bytes))))
}

pub fn passed_count(gates: &[Value]) -> Result<usize, String> {
    if gates.len() != GATES.len()
        || gates.iter().enumerate().any(|(i, g)| {
            g["id"] != format!("G{}", i + 1) || g["name"] != GATES[i] || !g["passed"].is_boolean()
        })
    {
        return Err("Expected eight ordered release gates with named boolean results".into());
    }
    Ok(gates.iter().filter(|g| g["passed"] == true).count())
}

fn digest(v: &Value) -> bool {
    v.as_str()
        .is_some_and(|s| s.len() == 64 && s.bytes().all(|b| b.is_ascii_hexdigit()))
}

/// Recompute the status from the member confirmations and gate receipts.
/// An export without a revision is a draft even for an imported graph
/// whose part records originally said Committed.
pub fn audit_manifest(m: &Value) -> Result<ReleaseIndex, String> {
    let gates = m["release_gates"].as_array().ok_or("Missing gates")?;
    let passed = passed_count(gates)?;
    let files: Vec<ProcessDeliverableFile> = serde_json::from_value(m["files"].clone())
        .map_err(|e| format!("Invalid file index: {e}"))?;
    let parts = m["part_processes"]
        .as_object()
        .filter(|parts| !parts.is_empty())
        .ok_or("Missing process assignments")?;
    let inputs = &m["inputs"];
    if let Some(value) = inputs["settings"].get("parts_only_subsystem") {
        let scope: crate::SubsystemIssue =
            serde_json::from_value(value.clone()).map_err(|e| e.to_string())?;
        if scope.revision()? != m["revision"]
            || scope.member_paths.len() != parts.len()
            || !parts.keys().all(|id| scope.member_paths.contains_key(id))
        {
            return Err("Subsystem revision or member inventory mismatch".into());
        }
    }
    let mut confirmed = HashSet::new();
    if !inputs.is_null() || !m["revision"].is_null() {
        if !digest(&m["revision"])
            || inputs["revision"] != m["revision"]
            || inputs["source_sha256"] != m["source_sha256"]
            || !digest(&m["source_sha256"])
        {
            return Err("Revision and source receipts do not match".into());
        }
        for part in inputs["committed"]
            .as_array()
            .ok_or("Missing confirmation list")?
        {
            let id = part.as_str().ok_or("Missing part ID")?;
            if !parts.contains_key(id) || !confirmed.insert(id) {
                return Err("Unknown or duplicate part in confirmation list".into());
            }
        }
    }
    let pending = parts.len() - confirmed.len();
    let inspected = m["inspection_only"]
        .as_bool()
        .ok_or("Missing inspection scope")?;
    if m["schema_version"] != "3.0"
        || files.is_empty()
        || m["total_files"] != files.len()
        || m["release_gates_total"] != GATES.len()
        || m["release_gates_passed"] != passed
        || m["pending_parts"] != pending
        || gates[1]["pending_parts"] != pending
        || gates[1]["passed"] != (pending == 0)
        || gates[7]["passed"] != true
        || (gates[6]["passed"] == true && (inspected || files.iter().any(|file| !file.validated)))
    {
        return Err("File counts, approvals or gate receipts are inconsistent".into());
    }
    let validated = passed == GATES.len();
    if m["all_validated"] != validated
        || m["status"] != if validated { "validated" } else { "draft" }
    {
        return Err("Release status disagrees with gate results".into());
    }
    if validated {
        Outputs::signed(m, &files)?;
    }
    Ok(ReleaseIndex {
        files,
        passed,
        validated,
    })
}

/// The index is exhaustive. Only the top-level manifest itself is excluded.
/// The issuer calls this before writing it, readers call it after publication.
pub fn inventory_matches(root: &Path, files: &[ProcessDeliverableFile]) -> Result<bool, String> {
    let mut disk = HashSet::new();
    visit_files(root, |p| {
        disk.insert(p);
        Ok(())
    })?;
    disk.remove(&root.join("manifest.json"));
    if files.is_empty() || disk.len() != files.len() {
        return Ok(false);
    }
    let mut names = HashSet::new();
    for f in files {
        let relative = &f.relative_path;
        if f.size_bytes == 0
            || relative.split('/').any(|s| matches!(s, "" | "." | ".."))
            || relative.contains('\\')
            || !names.insert(relative.to_lowercase())
        {
            return Ok(false);
        }
        let path = checked_child(root, Path::new(relative))?;
        if !disk.remove(&path) || path.metadata().map_err(|e| e.to_string())?.len() != f.size_bytes
        {
            return Ok(false);
        }
        let (size, hash) = sha256_file(&path).map_err(|e| e.to_string())?;
        if size != f.size_bytes || hash != f.sha256 {
            return Ok(false);
        }
    }
    Ok(disk.is_empty())
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn index() -> Value {
        let mut gates: Vec<_> = GATES
            .iter()
            .enumerate()
            .map(|(i, name)| json!({"id": format!("G{}",i+1), "name":name, "passed":true}))
            .collect();
        gates[0]["missing_purchase_specs"] = json!([]);
        gates[1]["pending_parts"] = json!(0);
        gates[2]["wall_changes_pending"] = json!(false);
        gates[4]["structural_passed"] = json!(true);
        for key in [
            "structural_risks",
            "robot_collision_review",
            "robot_inertia_review",
            "preview_conflicts",
            "powder_review",
            "sla_review",
            "cnc_review",
            "invalid_solids",
            "mold_review",
            "mold_missing_gate",
            "mold_missing_source_step",
        ] {
            gates[4][key] = json!([]);
        }
        gates[5]["sequence"] = json!({"from_urdf":false});
        gates[5]["sequence_sha256"] = json!("f".repeat(64));
        let mut files = vec![];
        for (category, formats) in [
            ("bom", &["CSV"][..]),
            ("assembly", &["DATUM", "STRUCTURAL", "FIT", "PDF"]),
            ("fdm", &["GCODE", "GCODE_3MF", "SBD1", "BEADS"]),
        ] {
            for format in formats {
                files.push(json!({"category":category,"format":format,"validated":true,"validation_note":"ok",
                    "relative_path":format!("file-{format}"),"size_bytes":1,"sha256":"c".repeat(64)}));
            }
        }
        json!({
            "schema_version":"3.0","pending_parts":0,"status":"validated","all_validated":true,
            "source_sha256":"b".repeat(64),"revision":"a".repeat(64),"batch_qty":2,
            "part_processes":{"x":"fdm"},"inspection_only":false,
            "geometry":{"x":{"triangles":12,"is_watertight":true,"requires_solid":true,
                             "unpaired_or_inconsistent_edges":0,"volume_cm3":1.}},
            "units":[{"unit_id":"1","display_name":"u","locked_indivisible":false,"process":"fdm",
                      "part_ids":["x"],"total_count":1,"committed_count":1,"unit_cost_cny":2.,
                      "tooling_cost_cny":0.,"deliverable_label":"FDM","deliverable_ready":true}],
            "inputs":{"committed":["x"],"source_sha256":"b".repeat(64),"revision":"a".repeat(64)},
            "release_gates_total":8,"release_gates_passed":8,"release_gates":gates,
            "total_files":files.len(),"files":files})
    }

    #[test]
    fn subsystem_paths_and_members_are_bound_to_issue() {
        let mut m = index();
        let mut scope = crate::SubsystemIssue {
            parent_revision: "a".repeat(64),
            version: "V1".into(),
            member_paths: [("x".into(), "Arm/Wrist".into())].into(),
        };
        for valid in [true, false] {
            m["revision"] = json!(scope.revision().unwrap());
            m["inputs"]["revision"] = m["revision"].clone();
            m["inputs"]["settings"]["parts_only_subsystem"] = json!(scope);
            assert_eq!(audit_manifest(&m).is_ok(), valid);
            m["inputs"]["settings"]["parts_only_subsystem"]["version"] = json!("V2");
            assert!(audit_manifest(&m).is_err());
            scope.member_paths.insert("extra".into(), "Arm".into());
        }
    }

    #[test]
    fn eight_labels_cannot_replace_process_or_assembly_evidence() {
        let original = index();
        for count in [1, 5, 8] {
            let mut m = original.clone();
            m["files"].as_array_mut().unwrap().truncate(count);
            m["total_files"] = json!(count);
            assert!(audit_manifest(&m).is_err());
        }
        for (key, value) in [
            ("/geometry/x/is_watertight", json!(false)),
            ("/units/0/committed_count", json!(0)),
            ("/units/0/part_ids", json!(["z"])),
            ("/units/0/process", json!("mold")),
            ("/release_gates/0/missing_purchase_specs", json!(["x"])),
            ("/release_gates/4/preview_conflicts", json!(["x"])),
            ("/release_gates/4/structural_passed", json!(false)),
            ("/files/6/format", json!("GCODE")),
        ] {
            let mut m = original.clone();
            *m.pointer_mut(key).unwrap() = value;
            assert!(audit_manifest(&m).is_err(), "{key}");
        }
    }

    #[test]
    fn index_rejects_missing_or_inconsistent_approval_evidence() {
        let v = index();
        assert!(audit_manifest(&v).unwrap().validated);
        for (key, value) in [
            ("/inputs/committed", json!([])),
            ("/inputs/committed", json!(["x", "x"])),
            ("/inputs/committed", json!(["z"])),
            ("/inspection_only", json!(true)),
            ("/inputs/revision", json!("d".repeat(64))),
            ("/release_gates", json!([])),
            ("/release_gates/2/name", json!("all_deliverables_validated")),
            ("/release_gates/6/passed", json!(1)),
            ("/release_gates/1/id", json!("G1")),
            ("/release_gates_total", json!(7)),
            ("/files/0/validated", json!(false)),
        ] {
            let mut changed = v.clone();
            *changed.pointer_mut(key).unwrap() = value;
            assert!(audit_manifest(&changed).is_err(), "{key}");
        }
    }

    #[test]
    fn index_checks_disk_names_lengths_and_bytes() {
        let folder = std::env::temp_dir().join(format!(
            "solid-index-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        std::fs::create_dir(&folder).unwrap();
        let mut files = audit_manifest(&index()).unwrap().files;
        files.truncate(1);
        files[0].relative_path = "bom.csv".into();
        let path = folder.join("bom.csv");
        std::fs::write(&path, b"x").unwrap();
        files[0].sha256 = sha256_file(&path).unwrap().1;
        assert!(inventory_matches(&folder, &files).unwrap());
        std::fs::write(folder.join("manifest.json"), b"{}").unwrap();
        assert!(inventory_matches(&folder, &files).unwrap());
        std::fs::write(&path, b"y").unwrap();
        assert!(!inventory_matches(&folder, &files).unwrap());
        std::fs::write(&path, b"x").unwrap();
        files[0].relative_path = "./bom.csv".into();
        assert!(!inventory_matches(&folder, &files).unwrap());
        files[0].relative_path = "bom.csv".into();
        #[cfg(unix)]
        {
            std::os::unix::fs::symlink("missing", folder.join("dangling")).unwrap();
            assert!(inventory_matches(&folder, &files).is_err());
        }
        std::fs::remove_dir_all(folder).unwrap();
    }
}
