//! The issuing engine and readers use the same count matrix for G7.
//! Approval also checks the part, fit, load and datum records.
use super::*;
use crate::{ManufacturingUnit, ProcessKind};

#[derive(Default)]
pub struct Outputs {
    pub fdm: usize,
    pub cnc: usize,
    pub sla: usize,
    pub sls: usize,
    pub mold: usize,
    pub masks: usize,
    pub trays: usize,
    pub fill: usize,
    pub robot: bool,
    pub robot_assets: usize,
    pub criteria: bool,
}

impl Outputs {
    pub fn complete(&self, files: &[ProcessDeliverableFile]) -> bool {
        let valid = |category: &str, kind: &str| {
            files
                .iter()
                .filter(|f| f.category == category && f.format == kind && f.validated)
                .count()
        };
        let required = [
            ("bom", "CSV", 1),
            ("assembly", "PDF", 1),
            ("cnc", "MARKDOWN", usize::from(self.cnc != 0)),
            ("assembly", "ACCEPTANCE", usize::from(self.criteria)),
            ("assembly", "URDF", usize::from(self.robot)),
            ("assembly", "KINEMATICS", usize::from(self.robot)),
            ("assembly", "URDF_ASSET", self.robot_assets),
            ("assembly", "FIT", 1),
            ("assembly", "DATUM", 1),
            ("assembly", "STRUCTURAL", 1),
            ("fdm", "GCODE", self.fdm),
            ("fdm", "GCODE_3MF", self.fdm),
            ("fdm", "SBD1", self.fdm),
            ("fdm", "BEADS", self.fdm),
            ("mold", "PDF", self.mold),
            ("mold", "HTML", self.mold),
            ("mold", "MARKDOWN", self.mold),
            ("mold", "MESHBIN", self.mold),
            ("mold", "JSON", self.mold),
            ("mold", "FILL", self.fill),
            ("mold", "THERMAL", self.mold),
            ("mold", "STEP", self.mold),
            ("mold", "STL", self.mold),
            ("cnc", "FEATURES", self.cnc),
            ("cnc", "STEP", self.cnc),
            ("cnc", "PDF", self.cnc),
            ("sla", "STL", self.sla),
            ("sla", "CTB", self.masks),
            ("sla", "SLD1", self.sla),
            ("sla", "JSON", if self.sla == 0 { 0 } else { 2 }),
            ("sls_mjf", "3MF", self.trays),
            ("sls_mjf", "MARKDOWN", usize::from(self.sls != 0)),
        ];
        self.fill <= self.mold
            && self.masks <= self.sla
            && (self.sls == 0) == (self.trays == 0)
            && self.trays <= self.sls
            && (self.robot || self.robot_assets == 0)
            && required.iter().all(|(c, k, n)| valid(c, k) == *n)
            && files.iter().all(|f| {
                f.validated
                    && (required
                        .iter()
                        .any(|(c, k, _)| f.category == *c && f.format == *k)
                        || f.category == "assembly" && f.format == "REFERENCE_STL")
            })
    }

    pub(super) fn signed(m: &Value, files: &[ProcessDeliverableFile]) -> Result<(), String> {
        let settings = &m["inputs"]["settings"];
        let parts = m["part_processes"]
            .as_object()
            .ok_or("Missing process assignments")?;
        let gates = &m["release_gates"];
        let mut counts = Self {
            robot: gates[5]["sequence"]["from_urdf"]
                .as_bool()
                .ok_or("Missing assembly guide source")?,
            criteria: !gates[4]["acceptance"].is_null(),
            robot_assets: files.iter().filter(|f| f.format == "URDF_ASSET").count(),
            trays: files
                .iter()
                .filter(|f| f.format == "3MF" && f.category == "sls_mjf")
                .count(),
            fill: settings["fill_jobs"]
                .as_object()
                .map_or(0, |jobs| jobs.len()),
            ..Self::default()
        };
        let mut slugs = HashSet::new();
        for (id, rec) in parts {
            let process: ProcessKind =
                serde_json::from_value(rec.clone()).map_err(|_| "Invalid manufacturing process")?;
            if id.trim().is_empty() || !slugs.insert(crate::delivery_slug(id)) {
                return Err("Empty or ambiguous delivery member".into());
            }
            match process {
                ProcessKind::Fdm => counts.fdm += 1,
                ProcessKind::Cnc => counts.cnc += 1,
                ProcessKind::Mold => counts.mold += 1,
                ProcessKind::SlsMjf => counts.sls += 1,
                ProcessKind::Sla => counts.sla += 1,
                ProcessKind::StandardHardware => (),
            }
        }
        if counts.sla > 0 {
            counts.masks = match settings["sla_arch"].as_str().unwrap_or("BottomUpMsla") {
                "BottomUpMsla" => counts.sla,
                "TopDownLaser" => 0,
                _ => return Err("Unknown exposure mode".into()),
            };
        }
        if !counts.complete(files) {
            return Err("File categories do not cover the approved manufacturing processes".into());
        }
        let mut grouped = HashSet::new();
        let mut units = HashSet::new();
        for unit in m["units"].as_array().ok_or("Missing manufacturing units")? {
            let u: ManufacturingUnit =
                serde_json::from_value(unit.clone()).map_err(|e| e.to_string())?;
            if u.unit_id.trim().is_empty()
                || !units.insert(u.unit_id)
                || u.part_ids.is_empty()
                || u.total_count != u.part_ids.len()
                || u.committed_count != u.total_count
                || u.part_ids.into_iter().any(|id| {
                    parts.get(&id).and_then(Value::as_str) != Some(u.process.as_str())
                        || !grouped.insert(id)
                })
            {
                return Err("Unconfirmed, duplicate or inconsistent manufacturing unit".into());
            }
        }
        if grouped.len() != parts.len()
            || m["batch_qty"].as_u64().is_none_or(|q| q == 0)
            || gates[0]["missing_purchase_specs"]
                .as_array()
                .is_none_or(|a| !a.is_empty())
            || gates[2]["wall_changes_pending"] != false
            || gates[4]["structural_passed"] != true
            || !digest(&gates[5]["sequence_sha256"])
            || verify_geometry(m, &gates[4])? != 0
        {
            return Err("Package lacks positive assembly, load, datum or geometry evidence".into());
        }
        for key in [
            "structural_risks",
            "robot_collision_review",
            "robot_inertia_review",
            "preview_conflicts",
            "powder_review",
            "sla_review",
            "cnc_review",
            "mold_review",
            "mold_missing_gate",
            "mold_missing_source_step",
        ] {
            if gates[4][key].as_array().is_none_or(|v| !v.is_empty()) {
                return Err(format!("Process review is incomplete for {key}"));
            }
        }
        if counts.criteria && gates[4]["acceptance"]["passed"] != true {
            return Err("Unverified acceptance criteria".into());
        }
        Ok(())
    }
}

pub fn verify_geometry(m: &Value, gate: &Value) -> Result<usize, String> {
    let geometry = m["geometry"].as_object().ok_or("无几何检查记录")?;
    let processes = m["part_processes"].as_object().ok_or("无部件清单")?;
    if geometry.len() != processes.len() {
        return Err("几何检查缺少部件".into());
    }
    let mut failed = HashSet::new();
    for (id, k) in processes {
        let g = geometry.get(id).ok_or("几何检查缺少零件")?;
        if !g["is_watertight"].is_boolean()
            || g["triangles"].as_u64().unwrap_or(0) == 0
            || g["requires_solid"] != (k != ProcessKind::StandardHardware.as_str())
        {
            return Err("几何检查与工艺清单不一致".into());
        }
        if g["requires_solid"] == true
            && (g["is_watertight"] != true
                || g["unpaired_or_inconsistent_edges"] != 0
                || g["volume_cm3"].as_f64().unwrap_or_default() <= 0.)
        {
            failed.insert(id.as_str());
        }
    }
    let ids = gate["invalid_solids"].as_array().ok_or("缺少实体检查")?;
    if failed.len() != ids.len()
        || ids.iter().filter_map(Value::as_str).collect::<HashSet<_>>() != failed
        || m["inspection_only"] != (!failed.is_empty())
    {
        return Err("几何结果与交付门禁不一致".into());
    }
    Ok(failed.len())
}
