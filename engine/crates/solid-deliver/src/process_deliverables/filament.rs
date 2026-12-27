use super::*;

impl Output<'_> {
    pub(super) fn filament(
        &mut self,
        fdm_parts: &[&PartNode],
        profile: &release::SliceProfile,
        programs: &solid_moldflow::mechanics::Programs,
    ) -> Result<usize, String> {
        let previews = self.previews("fdm_previews", ProcessKind::Fdm)?;
        let rates = self.rates;
        let out_dir = self.root;
        let dir_fdm = out_dir.join("02_fdm");
        let mut fdm_gcode_count = 0usize;
        if !self.inspection_only && !fdm_parts.is_empty() {
            std::fs::create_dir_all(&dir_fdm).map_err(|e| e.to_string())?;
            for p in fdm_parts {
                let mp = part_mesh_path(p);
                if !mp.is_file() {
                    return Err(format!(
                        "Component mesh disappeared during export for {}",
                        p.part_id
                    ));
                }
                let slug = sanitize_slug(&p.part_id);
                let angle = programs
                    .get(&p.part_id)
                    .map_or(0, |s| s.boundary.fdm_orientation_deg);
                let rep = slice_oriented(
                    &FabSliceRequest {
                        part_id: &slug,
                        input_mesh_path: &mp,
                        out_dir: &dir_fdm,
                        layer_height_mm: profile.layer_height_mm,
                        nozzle_mm: profile.nozzle_mm,
                        infill_pct: profile.infill_pct,
                        infill_pattern: &profile.infill_pattern,
                        wall_loops: profile.wall_loops,
                        support_enabled: profile.support_enabled,
                    },
                    &profile.filament,
                    angle,
                )?;
                if p.decision_state == DecisionState::Committed
                    && previews.is_some_and(|m| m.contains_key(&p.part_id))
                {
                    let usage = solid_geometry::printing::Usage::Fdm {
                        minutes: rep.print_time_min,
                        material_cny: rep.material_cost_cny,
                        filament_g: rep.filament_g,
                    };
                    release::check_print_quote(rates, p, usage)?;
                }
                let sbd_path = dir_fdm.join(format!("{}.sbd", slug));
                std::fs::copy(&rep.beads_path, &sbd_path)
                    .map_err(|e| format!("Failed copying SBD1 to {}: {}", sbd_path.display(), e))?;
                let checks = release::verify_fdm(p, &slug, profile, &rep, angle).and_then(|note| {
                    if let Some(e) = previews.and_then(|v| v.get(&p.part_id)) {
                        if e["sha256"] != rep.beads_sha256
                            || e["layers"] != rep.layer_count
                            || e["moves"] != rep.total_moves
                        {
                            self.preview_conflicts.push(p.part_id.clone());
                            return Err(format!(
                                "{} · preview and exported toolpaths differ",
                                p.part_id
                            ));
                        }
                    } else if previews.is_some() && p.decision_state == DecisionState::Committed {
                        self.preview_conflicts.push(p.part_id.clone());
                        return Err(format!("{} · no confirmed toolpath", p.part_id));
                    }
                    Ok(note)
                });
                let sbd_ok = checks.is_ok()
                    && solid_ingest::sha256_file(&sbd_path)
                        .is_ok_and(|(n, h)| n == rep.beads_size_bytes && h == rep.beads_sha256);
                let gcode_p = PathBuf::from(&rep.gcode_path);
                if sbd_ok {
                    self.sources.insert(
                        p.part_id.clone(),
                        crate::datum_audit::Source::Beads(sbd_path.clone(), angle),
                    );
                }
                let gcode_ok = checks.is_ok();
                let beads_p = PathBuf::from(&rep.beads_path);
                let g3mf_p = PathBuf::from(&rep.gcode_3mf_path);

                self.files.push(record_validated_file(
                    out_dir,
                    &gcode_p,
                    "fdm",
                    "GCODE",
                    gcode_ok,
                    format!(
                        "{} layers, {} moves, {:.1}g, {:.1} min (Makepad Fab)",
                        rep.layer_count, rep.total_moves, rep.filament_g, rep.print_time_min
                    ),
                )?);
                self.files.push(record_validated_file(
                    out_dir,
                    &sbd_path,
                    "fdm",
                    "SBD1",
                    sbd_ok,
                    format!(
                        "SBD1 binary 3D extruded beads ({} segments)",
                        rep.total_moves
                    ),
                )?);
                if beads_p.is_file() {
                    self.files.push(record_validated_file(
                        out_dir,
                        &beads_p,
                        "fdm",
                        "BEADS",
                        sbd_ok,
                        "Primary Makepad Fab SBD1 beads stream".to_string(),
                    )?);
                }
                if g3mf_p.is_file() {
                    self.files.push(record_validated_file(
                        out_dir,
                        &g3mf_p,
                        "fdm",
                        "GCODE_3MF",
                        checks.is_ok(),
                        checks.unwrap_or_else(|e| format!("Unverified plate: {e}")),
                    )?);
                }
                fdm_gcode_count += 1;
            }
        }
        Ok(fdm_gcode_count)
    }
}
