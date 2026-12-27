use super::*;

impl Inventory<'_> {
    /// An OCCT operation lives in a unique edit directory. Resolve the
    /// directory from the indexed spec and require all of its sibling
    /// assets to have the exact hashes recorded by that operation.
    fn cavity(
        &mut self,
        folder: &str,
        id: &str,
        thermal: &Value,
        original: bool,
    ) -> Result<bool, String> {
        let mut specs = self.remaining.iter().filter(|(k, v)| {
            v["category"] == "mold"
                && v["format"] == "JSON"
                && k.strip_prefix(folder)
                    .is_some_and(|tail| tail.starts_with("edit-") && tail.matches('/').count() == 1)
        });
        let (&name, _) = specs
            .next()
            .ok_or_else(|| format!("{id} · 注塑编辑记录缺失"))?;
        if specs.next().is_some() {
            return Err(format!("{id} · 重复的注塑编辑记录"));
        }
        let (dir, file) = name.rsplit_once('/').ok_or("注塑文件路径错误")?;
        let spec = self.document(name, "mold", "JSON")?;
        let input = if original {
            &thermal["source_step_sha256"]
        } else {
            &thermal["design_mesh_sha256"]
        };
        if input.as_str().is_none_or(|s| s.len() != 64)
            || spec["input_sha256"] != *input
            || spec["spec_json_path"] != file
            || spec["process"] != "mold"
            || spec["paths_relative_to"] != "spec_directory"
            || spec["geometry_backend"]
                != if original {
                    "occt_brep"
                } else {
                    "mesh_dfm_transform"
                }
            || spec["roundtrip_reread_ok"] != true
            || !spec["valid_solid"].is_boolean()
        {
            return Err(format!("{id} · 型腔来源或复测记录不一致"));
        }
        let verify_step = |file: &Path, entry: &Value| -> Result<bool, String> {
            if thermal["cavity_kernel"].is_null() && entry["validated"] == false {
                return Ok(false);
            }
            let measured = solid_geometry::draw::inspect(file)?;
            let reported: solid_geometry::draw::Inspection =
                serde_json::from_value(thermal["cavity_kernel"].clone())
                    .map_err(|e| e.to_string())?;
            let has_source = if original {
                let src = serde_json::from_value::<solid_geometry::draw::Inspection>(
                    thermal["source_kernel"].clone(),
                );
                src.is_ok_and(|s| s.valid() && thermal["source_step_sha256"] == s.step_sha256)
            } else {
                true
            };
            if measured != reported
                || entry["sha256"] != measured.step_sha256
                || (entry["validated"] == true
                    && (!measured.valid() || !has_source || spec["valid_solid"] != true))
            {
                return Err(format!("{id} · 型腔拓扑、核验状态或 STEP 摘要不匹配"));
            }
            Ok(entry["validated"] == true)
        };
        let mut verified = false;
        for kind in ["stl", "meshbin", "step"] {
            let key = format!("output_{kind}");
            if kind == "step" && !original {
                if !spec["output_step_path"].is_null() {
                    return Err("网格重建误标为原始 STEP".into());
                }
                let key = format!("{folder}{}_mold_dfm.step", delivery_slug(id));
                let path = self.root.join(&key);
                verified = verify_step(&path, self.take(&key, "mold", "STEP")?)?;
                continue;
            }
            let path = spec[format!("{key}_path")]
                .as_str()
                .filter(|s| !s.contains('/') && s.ends_with(&format!(".{kind}")))
                .ok_or("型腔文件名与格式不符")?;
            let absolute = self.root.join(dir).join(path);
            let entry = self.take(&format!("{dir}/{path}"), "mold", &kind.to_uppercase())?;
            if kind == "step" {
                verified = verify_step(&absolute, entry)?;
            }
            if entry["sha256"] != spec[format!("{key}_sha256")]
                || entry["validated"] == true && spec["valid_solid"] != true
            {
                return Err(format!("{id} · 型腔文件与编辑记录不同"));
            }
        }
        Ok(verified)
    }
    pub(super) fn molds(
        &mut self,
        p: &Pending,
        gate: &Value,
        ids: &BTreeSet<String>,
    ) -> Result<(), String> {
        use solid_domain::{PackingCoolingReport, UndercutEjectorReport, WarpageFeaReport};
        let settings = &p.input["workspace"]["settings"];
        let mut missing = BTreeSet::new();
        let mut no_gate = BTreeSet::new();
        let mut risks = BTreeSet::new();
        let mut first = 0;
        for id in ids {
            let slug = delivery_slug(id);
            let folder = if self
                .remaining
                .contains_key(format!("03_mold/{slug}_thermal.json").as_str())
            {
                first += 1;
                "03_mold/".to_owned()
            } else {
                format!("03_mold/{slug}/")
            };
            self.take(&format!("{folder}mold_dfm_report.md"), "mold", "MARKDOWN")?;
            self.take(&format!("{folder}mold_dfm_report.html"), "mold", "HTML")?;
            self.pdf(&format!("{folder}{slug}_mold_review.pdf"), "mold", 1)?;
            let thermal =
                self.document(&format!("{folder}{slug}_thermal.json"), "mold", "THERMAL")?;
            let original = thermal["geometry_basis"] == "source_step";
            if !original {
                missing.insert(id.clone());
            }
            let body_ok = self.cavity(&folder, id, &thermal, original)?;
            let selected = &settings["fill_jobs"][id];
            let layout = if settings["cooling"] == "StraightDrilled" {
                "straight"
            } else {
                "conformal"
            };
            let mut gate_clear = true;
            if selected.is_null() {
                no_gate.insert(id.clone());
            } else {
                let fill = self.document(&format!("{folder}{slug}_fill.json"), "mold", "FILL")?;
                let plan: solid_moldflow::surface_fill::Plan =
                    serde_json::from_value(selected.clone()).map_err(|e| e.to_string())?;
                let inputs: solid_domain::mold_inputs::MoldInputs =
                    serde_json::from_value(thermal["mold_inputs"].clone())
                        .map_err(|e| e.to_string())?;
                let choices = fill["solutions"].as_array().ok_or("缺少充模对比")?;
                let pick = plan.layout.selected;
                let part = &p.approved[id];
                if fill["part_id"] != *id
                    || fill["batch_qty"] != p.input["batch_qty"]
                    || inputs.cavities != plan.cavities
                    || inputs.feed != plan.feed()
                    || thermal["packing"]["material_id"] != plan.material_id
                    || fill["mesh_sha256"] != selected["mesh_sha256"]
                    || fill["verified_volume_solve"] != false
                    || fill["amortized_unit_cny"].as_f64() != Some(part.active_unit_cost())
                    || fill["tooling_cny"].as_f64() != Some(part.active_tooling_cost())
                    || fill["cooling_layout"] != layout
                    || fill["mold_inputs"] != thermal["mold_inputs"]
                    || thermal["mold_inputs"]["feed"]["candidate"] != pick
                {
                    return Err(format!("{id} · 浇口、充模结果或报价不一致"));
                }
                let surface =
                    solid_moldflow::surface_fill::Surface::new(spatial::triangles(part)?)?;
                surface
                    .verify_study(&fill, &plan, inputs.tool, layout == "conformal")
                    .map_err(|e| format!("{id} · {e}"))?;
                gate_clear = choices[pick]["metrics"]["warning"] == "";
            }
            let pack: PackingCoolingReport =
                serde_json::from_value(thermal["packing"].clone()).map_err(|e| e.to_string())?;
            let warp: WarpageFeaReport =
                serde_json::from_value(thermal["warpage"].clone()).map_err(|e| e.to_string())?;
            let pins: UndercutEjectorReport =
                serde_json::from_value(thermal["ejection"].clone()).map_err(|e| e.to_string())?;
            let cycle = if layout == "straight" {
                &pack.straight
            } else {
                &pack.conformal
            };
            let diameter = settings["ejector"].as_f64().ok_or("未指定顶针直径")?;
            let passed = gate_clear
                && pack.sink_mark_pass
                && warp.pass
                && warp.pcg_residual <= 1e-5
                && cycle.center_temperature_c <= cycle.ejection_temperature_c
                && pins.ejection_pass
                && !pins.ejector_pins.is_empty()
                && pins
                    .ejector_pins
                    .iter()
                    .all(|v| (v.dia_mm as f64 - diameter).abs() < 0.001);
            if !pack.complete() {
                return Err(format!("{id} · 保压与冷却估算记录不完整"));
            }
            if !warp.complete() {
                return Err(format!("{id} · 翘曲位移复核不完整"));
            }
            if !pins.complete() {
                return Err(format!("{id} · 顶出反力复核不完整"));
            }
            if pack.sink_layout != layout
                || warp.cooling_layout != layout
                || thermal["cooling_layout"] != layout
                || thermal["pin_diameter_mm"] != settings["ejector"]
                || thermal["part_id"] != *id
                || thermal["material_id"] != settings["resin"]
                || thermal["gate_selected"] != !selected.is_null()
                || thermal["passed"] != passed
                || thermal["mold_requirements_met"]
                    != (passed && body_ok && original && !selected.is_null())
                || !["warpage", "packing", "ejection"].iter().all(|k| {
                    thermal[*k]["material_id"] == settings["resin"] && thermal[*k]["part_id"] == *id
                })
                || p.input["batch_qty"] != pack.batch_qty
                || thermal["packing"][layout]["thermal"] != thermal["warpage"]["thermal"]
            {
                return Err(format!("{id} · 注塑限值或独立热力复测不符"));
            }
            if !passed {
                risks.insert(id.clone());
            }
        }
        if first != usize::from(!ids.is_empty()) {
            return Err("注塑结果缺少主零件".into());
        }
        expected_set(&gate["mold_review"], &risks, "注塑")?;
        expected_set(&gate["mold_missing_gate"], &no_gate, "浇口")?;
        expected_set(&gate["mold_missing_source_step"], &missing, "源 STEP")
    }
}
