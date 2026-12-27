//! Reconcile the signed engineering artifacts with the gate decisions.
//! Readers verify the bytes they actually decode even after checking the directory.
use super::*;
use crate::fit_evidence::FitEvidence;
use serde_json::json;

impl ReleaseIndex {
    pub fn read_indexed(
        &self,
        root: &Path,
        path: &str,
        category: &str,
        kind: &str,
        limit: u64,
    ) -> Result<Vec<u8>, String> {
        let entry = self
            .files
            .iter()
            .find(|e| e.relative_path == path && e.category == category && e.format == kind)
            .ok_or_else(|| format!("No indexed {kind} at {path}"))?;
        if entry.size_bytes == 0 || entry.size_bytes > limit {
            return Err(format!("Invalid {kind} size"));
        }
        let file = File::open(checked_child(root, Path::new(path))?).map_err(|e| e.to_string())?;
        let bytes = crate::storage::read_capped(file, entry.size_bytes)?;
        if bytes.len() as u64 != entry.size_bytes
            || format!("{:x}", Sha256::digest(&bytes)) != entry.sha256
        {
            return Err(format!("{kind} changed during verification"));
        }
        Ok(bytes)
    }

    /// Verify the three engineering records on every desktop readback or
    /// queue admission. The caller still checks its own request and geometry.
    pub fn check_evidence(&self, root: &Path, m: &Value) -> Result<FitEvidence, String> {
        let parts = m["part_processes"].as_object().ok_or("Missing processes")?;
        let gates = &m["release_gates"];
        let read = |file: &str, kind: &str| {
            self.read_indexed(
                root,
                &format!("07_assembly/{file}.json"),
                "assembly",
                kind,
                128 * 1024 * 1024,
            )
        };
        let study: Value = serde_json::from_slice(&read("member_static_load", "STRUCTURAL")?)
            .map_err(|e| e.to_string())?;
        let members = study["members"]
            .as_object()
            .ok_or("Missing structural members")?;
        let load = &gates[4];
        let manufactured = parts
            .iter()
            .filter(|(_, k)| *k != "standard_hardware")
            .map(|(k, _)| k)
            .collect::<HashSet<_>>();
        if !study["passed"].is_boolean()
            || !study["complete"].is_boolean()
            || (study["not_applicable"] == true) != manufactured.is_empty()
            || (!manufactured.is_empty()
                && (study["revision"] != m["revision"]
                    || study["source_sha256"] != m["source_sha256"]))
            || load["structural_passed"] != (study["passed"] == true && study["complete"] == true)
            || load["structural_risks"] != study["risks"]
            || load["structural_errors"] != study["errors"]
            || (load["passed"] == true
                && (load["structural_passed"] != true
                    || study["errors"].as_object().is_none_or(|v| !v.is_empty())
                    || members.keys().collect::<HashSet<_>>() != manufactured))
        {
            return Err("Static load, member list or revision disagrees with G5".into());
        }
        let datum: Value = serde_json::from_slice(&read("datum_measurements", "DATUM")?)
            .map_err(|e| e.to_string())?;
        let pending = m["inputs"]["settings"]["wall_recipes"]
            .as_object()
            .is_some_and(|v| !v.is_empty());
        if datum["revision"] != m["revision"]
            || !datum["passed"].is_boolean()
            || gates[2]["features_measured"] != datum["measured"]
            || gates[2]["details"] != datum["errors"]
            || gates[2]["wall_changes_pending"] != pending
            || datum["passed"] != datum["errors"].as_array().is_some_and(|v| v.is_empty())
            || (gates[2]["passed"] == true && (pending || datum["passed"] != true))
        {
            return Err("Datum, pending edits or revision disagrees with G3".into());
        }
        let proof: FitEvidence =
            serde_json::from_slice(&read("fit_and_motion", "FIT")?).map_err(|e| e.to_string())?;
        if proof.not_applicable != (parts.len() == 1)
            || !proof.sampling.matches_fit(&proof.fit)
            || !proof.disassembly.snap_matches()
            || proof
                .disassembly
                .snap_windows
                .iter()
                .any(|s| !parts.contains_key(&s.part_id) || !parts.contains_key(&s.receiver_id))
            || m["batch_assembly_yield_pct"] != json!(proof.measured_yield())
            || json!(proof.revision) != m["revision"]
            || m["source_sha256"] != proof.source_sha256
            || json!(proof.members) != m["part_processes"]
            || proof.verified() != proof.passed
            || gates[3] != json!(proof.release_gate())
        {
            return Err("Fit, trajectory, assembly, yield or revision disagrees with G4".into());
        }
        Ok(proof)
    }
}
