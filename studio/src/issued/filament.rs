use super::*;

impl Inventory<'_> {
    pub(super) fn fdm(
        &mut self,
        id: &str,
        settings: &Value,
        profile: &Value,
        committed: bool,
    ) -> Result<(), String> {
        use sha2::{Digest, Sha256};
        let slug = delivery_slug(id);
        let base = format!("02_fdm/{slug}");
        let code = self.take(&format!("{base}.gcode"), "fdm", "GCODE")?;
        let archive = format!("{base}.gcode.3mf");
        let plate = self.take(&archive, "fdm", "GCODE_3MF")?;
        let raw = self.take(&format!("{base}.beads"), "fdm", "BEADS")?;
        let path = format!("{base}.sbd");
        let stream = self.take(&path, "fdm", "SBD1")?;
        let review = &settings["fdm_previews"][id];
        let mut h = [0u8; 48];
        File::open(self.root.join(&path))
            .and_then(|mut f| f.read_exact(&mut h))
            .map_err(|e| e.to_string())?;
        let word = |index: usize| u32::from_le_bytes(h[index..index + 4].try_into().unwrap());
        let (layers, moves) = (word(8), word(12));
        let layer = profile["layer_height_mm"].as_f64().ok_or("缺少层高")? as f32;
        let nozzle = profile["nozzle_mm"].as_f64().ok_or("缺少喷嘴直径")? as f32;
        if raw["sha256"] != stream["sha256"]
            || !h.starts_with(b"SBD1")
            || word(4) != 1
            || moves == 0
            || layers == 0
            || stream["size_bytes"] != 48 + 40 * moves as u64
            || word(16) != layer.to_bits()
            || word(20) != nozzle.to_bits()
            || (committed
                && review.is_null()
                && (stream["validated"] != false || code["validated"] != false))
            || !review.is_null()
                && (review["sha256"] != stream["sha256"]
                    || review["layers"] != layers
                    || review["moves"] != moves)
            || (raw["validated"] != stream["validated"] || code["validated"] != plate["validated"])
        {
            return Err(format!("{id} · FDM 轨迹与预览的层高、喷嘴或分段不符"));
        }
        let material = profile["filament"].as_str().ok_or("缺少耗材")?;
        let preset = solid_fab::filament(material)?;
        if plate["validated"] == true {
            let bytes = solid_domain::storage::read_capped(
                File::open(self.root.join(&archive)).map_err(|e| e.to_string())?,
                solid_fab::MAX_PLATE_BYTES,
            )?;
            if plate["sha256"] != format!("{:x}", Sha256::digest(&bytes)) {
                return Err(format!("{id} · 虚拟打印校验时 3MF 已更改"));
            }
            solid_fab::check_virtual_package(bytes, &slug, material, nozzle, layer)?;
        }
        let mut zip = open_archive(&self.root.join(&archive))?;
        let config = zip
            .by_name("Metadata/project_settings.config")
            .map_err(|e| e.to_string())?;
        let cfg: Value = serde_json::from_slice(&solid_domain::storage::read_capped(
            config,
            4 * 1024 * 1024,
        )?)
        .map_err(|e| e.to_string())?;
        for (name, expected) in [
            ("layer_height", format!("{layer:.2}")),
            ("nozzle_temperature_range_low", preset.hotend.to_owned()),
            ("nozzle_temperature_range_high", preset.hotend.to_owned()),
            ("nozzle_diameter", format!("{nozzle:.2}")),
            ("wall_loops", profile["wall_loops"].to_string()),
            (
                "sparse_infill_density",
                format!(
                    "{:.0}%",
                    profile["infill_pct"].as_f64().ok_or("缺少填充率")?
                ),
            ),
            (
                "sparse_infill_pattern",
                profile["infill_pattern"]
                    .as_str()
                    .ok_or("缺少填充方式")?
                    .to_owned(),
            ),
            (
                "filament_settings_id",
                profile["filament"].as_str().ok_or("缺少耗材")?.to_owned(),
            ),
            (
                "enable_support",
                if profile["support_enabled"] == true {
                    "1".to_owned()
                } else {
                    "0".to_owned()
                },
            ),
        ] {
            let actual = cfg[name].as_str().or_else(|| cfg[name].get(0)?.as_str());
            if actual != Some(expected.as_str()) {
                return Err(format!("{id} · 3MF 打印配置 {name} 不符"));
            }
        }
        let embedded = zip
            .by_name("Metadata/plate_1.gcode")
            .map_err(|e| e.to_string())?;
        let mut hash = Sha256::new();
        let expected = embedded.size();
        if code["size_bytes"] != expected
            || std::io::copy(&mut embedded.take(expected.saturating_add(1)), &mut hash)
                .map_err(|e| e.to_string())?
                != expected
            || code["sha256"] != format!("{:x}", hash.finalize())
        {
            return Err(format!("{id} · 归档的 G-code 与单独输出不一致"));
        }
        Ok(())
    }
}
