use super::*;

impl Inventory<'_> {
    pub(super) fn powder(
        &mut self,
        p: &Pending,
        gate: &Value,
        ids: &BTreeSet<String>,
    ) -> Result<(), String> {
        use solid_moldflow::powder::{self, Tray};
        let mut found = BTreeSet::new();
        let mut review = BTreeSet::new();
        let mut trays = BTreeSet::new();
        if !ids.is_empty() {
            self.take(
                "06_sls_mjf/sls_powder_escape_checklist.md",
                "sls_mjf",
                "MARKDOWN",
            )?;
        }
        let paths = self
            .remaining
            .iter()
            .filter(|(_, f)| f["category"] == "sls_mjf")
            .map(|(&k, _)| k)
            .collect::<Vec<_>>();
        for path in paths {
            self.take(path, "sls_mjf", "3MF")?;
            let file = self.root.join(path);
            let mut zip = open_archive(&file)?;
            let profile = zip
                .by_name("Metadata/print_profile.json")
                .map_err(|e| e.to_string())?;
            let tray: Tray = serde_json::from_slice(&solid_domain::storage::read_capped(
                profile,
                8 * 1024 * 1024,
            )?)
            .map_err(|e| e.to_string())?;
            tray.validate()?;
            let tag = if tray.material == powder::GF {
                "pa12gf"
            } else {
                "pa12"
            };
            let objects =
                solid_ingest::assembly::read_powder_objects(&file).map_err(|e| e.to_string())?;
            if !trays.insert(tray.tray)
                || path != format!("06_sls_mjf/sls_mjf_{tag}_nested_{:03}.3mf", tray.tray)
                || objects.len() != tray.placements.len()
                || objects.is_empty()
            {
                return Err("粉末床构建箱编号或零件数量有误".into());
            }
            for (place, object) in tray.placements.iter().zip(objects) {
                let id = &place.part_id;
                if !ids.contains(id)
                    || !found.insert(id.clone())
                    || object.mesh.display_name != *id
                    || object.base_name != place.material
                    || p.input["workspace"]["settings"]["powder_materials"][id] != place.material
                    || (0..3)
                        .any(|k| (object.translation_mm[k] - place.translation_mm[k]).abs() > 1e-7)
                {
                    return Err(format!("{id} · 粉材、排布或成员与订单不符"));
                }
                let approved = spatial::triangles(&p.approved[id])?;
                let mesh = &object.mesh.triangles_mm;
                let mut lo = [f64::INFINITY; 3];
                let mut hi = [f64::NEG_INFINITY; 3];
                if mesh.len() != approved.len() {
                    return Err(format!("{id} · 粉末床三角面数量改变"));
                }
                for (a, b) in mesh.iter().flatten().zip(approved.iter().flatten()) {
                    for k in 0..3 {
                        if (a[k] - place.translation_mm[k] - b[k] as f64).abs() > 1e-6 {
                            return Err(format!("{id} · 粉末床零件位置或几何不符"));
                        }
                        lo[k] = lo[k].min(a[k]);
                        hi[k] = hi[k].max(a[k]);
                    }
                }
                if (0..3).any(|k| {
                    (lo[k] - place.bounds_min_mm[k]).abs() > 1e-6
                        || (hi[k] - place.bounds_max_mm[k]).abs() > 1e-6
                }) {
                    return Err(format!("{id} · 粉末床包络不符"));
                }
                powder::verify_screen(place, &object.untransformed_mm)?;
                if !place.powder_escape.clear() {
                    review.insert(id.clone());
                }
            }
        }
        if &found != ids || trays.iter().copied().ne(1..=trays.len()) {
            return Err("粉末床交付缺少构建箱或零件".into());
        }
        expected_set(&gate["powder_review"], &review, "清粉")
    }
}
