use super::*;

fn member<'a>(rows: &'a Value, id: &str) -> Result<&'a Value, String> {
    rows.as_array()
        .and_then(|v| v.iter().find(|r| r["part_id"] == id))
        .ok_or_else(|| format!("报告缺少零件 {id}"))
}

impl Inventory<'_> {
    pub(super) fn resin(
        &mut self,
        p: &Pending,
        gate: &Value,
        ids: &BTreeSet<String>,
    ) -> Result<(), String> {
        use solid_moldflow::sla_slicer::{read_sld1, SLD1_FLAG_TOP_DOWN_LASER};
        let reviews = &gate["sla_review"];
        expected_set(reviews, ids, "光固化")?;
        if ids.is_empty() {
            return Ok(());
        }
        let settings = &p.input["workspace"]["settings"];
        let laser = settings["sla_arch"] == "TopDownLaser";
        let arch = if laser {
            "top_down_laser"
        } else {
            "bottom_up_msla"
        };
        let tilt = match settings["sla_variant"].as_str() {
            Some("Flat0Solid") => 0.,
            Some("Tilt35Hollow") => 35.,
            Some("Tilt45Cosmetic") => 45.,
            _ => return Err("光固化方向无效".into()),
        };
        let hollow = tilt != 0. && settings["sla_hollow"] == true;
        let audit = self.document("05_sla/sla_dfm_audit.json", "sla", "JSON")?;
        let spec = self.document("05_sla/sla_exposure_spec.json", "sla", "JSON")?;
        if spec["status"] != "review_required"
            || spec["device_interoperability_verified"] != false
            || audit["part_count"] != ids.len()
            || [&spec, &audit].iter().any(|d| {
                d["batch_qty"] != p.input["batch_qty"]
                    || d["parts"].as_array().is_none_or(|v| v.len() != ids.len())
            })
        {
            return Err("光固化出件范围、设备复核状态或批量有误".into());
        }
        for id in ids {
            let report = member(&audit["parts"], id)?;
            let setup = member(&spec["parts"], id)?;
            let review = member(reviews, id)?;
            let preview = &settings["sla_previews"][id];
            let base = format!("05_sla/{}", delivery_slug(id));
            let stl = format!("{base}_supported.stl");
            let supported = self.take(&stl, "sla", "STL")?;
            let path = format!("{base}.sld");
            let data = self.take(&path, "sla", "SLD1")?;
            let stack = read_sld1(&self.root.join(&path))?;
            let count = stack.layers.len();
            let peak = stack.layers.iter().map(|l| l.area_cm2).fold(0., f32::max);
            let peak_layer = report["peak_layer"].as_u64().ok_or("缺少光固化峰层")? as usize;
            let approved = p.approved[id].decision_state == DecisionState::Committed;
            if count == 0
                || (stack.header.flags & SLD1_FLAG_TOP_DOWN_LASER != 0) != laser
                || (approved && preview.is_null() && data["validated"] != false)
                || !preview.is_null()
                    && (preview["sha256"] != data["sha256"] || preview["layers"] != count)
                || setup["supported_stl"] != stl
                || setup["sld_slice_file"] != path
                || report["sld_file"] != path
                || supported["size_bytes"]
                    != 84
                        + 50 * setup["supported_triangles"]
                            .as_u64()
                            .filter(|n| *n <= u32::MAX as u64)
                            .ok_or("无支撑几何")?
                || report["sld_sha256"] != data["sha256"]
                || report["sld_size_bytes"] != data["size_bytes"]
                || setup["total_layers"] != count
                || report["physical_layer_count"] != count
                || report["sliced_layer_count"] != count
                || report["total_hatch_vectors"] != stack.hatches.len()
                || report["total_rle_rects"] != stack.rects.len()
                || report["peak_area_cm2"]
                    .as_f64()
                    .is_none_or(|v| (v - peak as f64).abs() > 1e-5)
                || stack
                    .layers
                    .get(peak_layer)
                    .is_none_or(|v| v.area_cm2 != peak)
                || report["peak_area_layer_1_based"] != peak_layer + 1
                || setup["drains_enabled"] != (hollow && settings["sla_drain"] == true)
                || report["drain_holes_mm"] != setup["drain_holes_mm"]
                || [&report, &setup].iter().any(|d| {
                    d["printer_arch"] != arch
                        || d["tilt_deg"].as_f64() != Some(tilt)
                        || d["hollow"] != hollow
                        || d["lattice"] != (hollow && settings["sla_lattice"] == true)
                        || d["layer_height_mm"]
                            .as_f64()
                            .is_none_or(|v| (v - stack.header.layer_height_mm as f64).abs() > 1e-6)
                })
                || review["printer_arch"] != arch
                || review["islands"] != report["island_count"]
                || review["trapped_sections"] != report["suction_cups_after_drain"]
            {
                return Err(format!("{id} · 光固化方向、层数据或设备参数不一致"));
            }
            let (mask, exposure) = if laser {
                (Value::Null, Value::Null)
            } else {
                let file = format!("{base}.ctb");
                self.take(&file, "sla", "CTB")?;
                let check = solid_moldflow::ctb::verify_ctb(&self.root.join(&file), &stack)?;
                // JSON numbers travel through serde_json's shortest decimal form.
                let bytes = serde_json::to_vec(&json!(check)).map_err(|e| e.to_string())?;
                let checked: Value = serde_json::from_slice(&bytes).map_err(|e| e.to_string())?;
                (json!(file), checked)
            };
            if report["ctb_file"] != mask
                || setup["ctb_slice_file"] != mask
                || report["ctb_readback"] != exposure
                || setup["exposure_profile"] != exposure
            {
                return Err(format!("{id} · 掩膜与实际曝光数据不一致"));
            }
        }
        Ok(())
    }
}
