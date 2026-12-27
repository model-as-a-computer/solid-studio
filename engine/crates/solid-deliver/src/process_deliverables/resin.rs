use super::*;

pub(super) struct Summary {
    pub(super) review: Vec<serde_json::Value>,
    pub(super) supported_stl_count: usize,
    pub(super) ctb_count: usize,
    pub(super) spec_path: String,
    pub(super) expected_masks: usize,
}
impl Output<'_> {
    pub(super) fn resin(&mut self, sla_parts: &[&PartNode]) -> Result<Summary, String> {
        let resin_previews = self.previews("sla_previews", ProcessKind::Sla)?;
        let asm = self.assembly;
        let revision = self.revision;
        let batch = asm.batch_qty;
        let rates = self.rates;
        let out_dir = self.root;
        let dir_sla = out_dir.join("05_sla");
        let mut sla_supported_stl_count = 0usize;
        let mut sla_ctb_count = 0usize;
        let mut sla_spec_path_str = String::new();
        let mut sla_review = Vec::new();
        let mut expected_masks = 0usize;
        if !self.inspection_only && !sla_parts.is_empty() {
            std::fs::create_dir_all(&dir_sla).map_err(|e| e.to_string())?;
            let mut sla_part_specs: Vec<serde_json::Value> = Vec::new();
            let mut sla_dfm_audits: Vec<serde_json::Value> = Vec::new();
            for p in sla_parts {
                let mp = part_mesh_path(p);
                if !mp.is_file() {
                    return Err(format!(
                        "Component mesh disappeared during export for {}",
                        p.part_id
                    ));
                }
                let settings = revision
                    .map(|r| &r.settings)
                    .unwrap_or(&serde_json::Value::Null);
                let tilt_deg = match settings["sla_variant"].as_str().unwrap_or("Tilt35Hollow") {
                    "Tilt35Hollow" => 35.,
                    "Tilt45Cosmetic" => 45.,
                    "Flat0Solid" => 0.,
                    _ => return Err("Unrecognized SLA orientation".into()),
                };
                let laser = match settings["sla_arch"].as_str().unwrap_or("BottomUpMsla") {
                    "BottomUpMsla" => false,
                    "TopDownLaser" => true,
                    _ => return Err("Unrecognized SLA architecture".into()),
                };
                let hollow = tilt_deg != 0. && settings["sla_hollow"].as_bool().unwrap_or(true);
                let drain = hollow && settings["sla_drain"].as_bool().unwrap_or(true);
                let lattice = hollow && settings["sla_lattice"].as_bool().unwrap_or(true);
                let slug = sanitize_slug(&p.part_id);
                let sld_path = dir_sla.join(format!("{slug}.sld"));
                let mesh = solid_moldflow::bvh_undercut::load_tri_mesh_mm(&mp)?;
                let orig_tri_count = mesh.tris.len();
                let job = prepare_sla_job(
                    &mesh,
                    &p.part_id,
                    &SlaSliceTilesRequest {
                        mesh_path: mp.clone(),
                        part_id: Some(p.part_id.clone()),
                        tilt_deg,
                        layer_height_mm: if laser { 0.10 } else { 0.05 },
                        hollow_enabled: hollow,
                        wall_thickness_mm: 2.,
                        lattice_infill: lattice,
                        drain_holes_enabled: drain,
                        printer_arch: if laser {
                            "top_down_laser"
                        } else {
                            "bottom_up_msla"
                        }
                        .into(),
                        out_sld_path: Some(sld_path.clone()),
                    },
                )?;
                let sld_rep = job.report;
                let reread = read_sld1(&sld_path)?;
                if p.decision_state == DecisionState::Committed
                    && resin_previews.is_some_and(|m| m.contains_key(&p.part_id))
                {
                    release::check_print_quote(
                        rates,
                        p,
                        solid_geometry::printing::Usage::Sla {
                            resin_cm3: sld_rep.cured_resin_cm3(),
                        },
                    )?;
                }
                let matches_preview = match resin_previews.and_then(|v| v.get(&p.part_id)) {
                    Some(e) => {
                        e["sha256"] == job.stream_sha256
                            && e["layers"] == sld_rep.physical_layer_count
                    }
                    None => {
                        resin_previews.is_none() || p.decision_state != DecisionState::Committed
                    }
                };
                if !matches_preview {
                    self.preview_conflicts.push(p.part_id.clone());
                }
                let sld_ok = matches_preview
                    && reread.layers == job.layers
                    && reread.hatches == job.hatches
                    && reread.rects == job.rects
                    && reread.layers.len() == sld_rep.physical_layer_count as usize
                    && reread
                        .layers
                        .iter()
                        .zip(&sld_rep.layer_areas_cm2)
                        .all(|(r, &a)| r.area_cm2 == a);
                self.files.push(record_validated_file(
                out_dir,
                &sld_path,
                "sla",
                "SLD1",
                sld_ok,
                format!(
                    "Pure-Rust SLD1 SLA slices ({} phys / {} stored layers, {} RLE rects, {} hatch vectors)",
                    sld_rep.physical_layer_count,
                    sld_rep.sliced_layer_count,
                    sld_rep.total_rle_rects,
                    sld_rep.total_hatch_vectors
                ),
            )?);

                let mut mask_path = None;
                let mut mask_check = None;
                if !laser {
                    expected_masks += 1;
                    let path = dir_sla.join(format!("{slug}.ctb"));
                    let checked = crate::ctb::write_masks(&reread, &path)?;
                    self.files.push(record_validated_file(out_dir,&path,"sla","CTB",sld_ok,
                    format!("{} × {} · {} CTB v2 masks decoded and matched. Review profile, device compatibility unverified.",
                        checked.resolution[0],checked.resolution[1],checked.layer_count))?);
                    sla_ctb_count += 1;
                    mask_path = Some(format!("05_sla/{slug}.ctb"));
                    mask_check = Some(checked);
                }
                // STL is a reference for the external shape and the same oriented
                // posts. Internal lattice and drain masks live in the slice job.
                let mut joined = job.oriented;
                joined.extend(job.supports);
                let merged_tri_count = joined.len();
                let sup_stl_path = dir_sla.join(format!("{slug}_supported.stl"));
                write_binary_stl(&joined, &sup_stl_path)?;
                let read = read_triangles_mm(&sup_stl_path)?;
                let sup_ok = read.len() == joined.len()
                    && solid_occt::dfm_mesh::count_boundary_edges_mm(&read) == 0
                    && read.iter().zip(&joined).all(|(a, b)| {
                        a.map(|p| p.map(|x| x as f32)) == b.map(|p| p.map(|x| x as f32))
                    });
                self.files.push(record_validated_file(out_dir,&sup_stl_path,"sla","STL",sup_ok,
                format!("External reference · {tilt_deg} deg, {} support contacts. Use SLD1 for internal geometry.",sld_rep.support_tips_mm.len()))?);
                sla_supported_stl_count += 1;
                sla_review.push(serde_json::json!({
                "part_id":p.part_id,"printer_arch":sld_rep.printer_arch,
                "open_review":"Device profile, exposure calibration and support adequacy require operator verification",
                "islands":sld_rep.island_count,"trapped_sections":sld_rep.suction_cups_after_drain
            }));

                sla_dfm_audits.push(serde_json::json!({
                "part_id": p.part_id,
                "sld_file": format!("05_sla/{}.sld", slug),
                "ctb_file":mask_path,"ctb_readback":mask_check,"printer_arch":sld_rep.printer_arch,
                "analysis_pitch_mm":sld_rep.analysis_pitch_mm,"support_tips_mm":sld_rep.support_tips_mm,
                "support_pixels":sld_rep.support_pixels,"hollow":hollow,"lattice":lattice,
                "peak_area_layer_1_based":sld_rep.peak_layer+1,"peak_force_layer_1_based":sld_rep.peak_force_layer+1,
                "sld_size_bytes": sld_rep.sld_size_bytes,
                "sld_sha256": sld_rep.sld_sha256,
                "tilt_deg": sld_rep.tilt_deg,
                "layer_height_mm": sld_rep.layer_height_mm,
                "physical_layer_count": sld_rep.physical_layer_count,
                "sliced_layer_count": sld_rep.sliced_layer_count,
                "grid_nx": sld_rep.grid_nx,
                "grid_ny": sld_rep.grid_ny,
                "tile_pitch_mm": sld_rep.tile_pitch_mm,
                "solid_volume_cm3": sld_rep.solid_volume_cm3,
                "hollow_volume_cm3": sld_rep.hollow_volume_cm3,
                "cured_resin_cm3": sld_rep.cured_resin_cm3(),
                "resin_savings_pct": sld_rep.resin_savings_pct,
                "wall_tile_count": sld_rep.wall_tile_count,
                "lattice_tile_count": sld_rep.lattice_tile_count,
                "total_rle_rects": sld_rep.total_rle_rects,
                "total_hatch_vectors": sld_rep.total_hatch_vectors,
                "island_count": sld_rep.island_count,
                "islands": sld_rep.islands,
                "suction_cups_before_drain": sld_rep.suction_cups_before_drain,
                "suction_cups_after_drain": sld_rep.suction_cups_after_drain,
                "drain_holes_mm": sld_rep.drain_holes_mm,
                "peak_layer": sld_rep.peak_layer,
                "peak_area_cm2": sld_rep.peak_area_cm2,
                "peak_peel_force_n": sld_rep.peak_peel_force_n
            }));

                // P1-12: Exposure spec shares the EXACT same `physical_layer_count` & `drain_holes_mm` as SLD1 & audit!
                sla_part_specs.push(serde_json::json!({
                "part_id": p.part_id,
                "supported_stl": format!("05_sla/{}_supported.stl", slug),
                "sld_slice_file": format!("05_sla/{}.sld", slug),
                "ctb_slice_file":mask_path,"exposure_profile":mask_check,"printer_arch":sld_rep.printer_arch,
                "hollow":hollow,"lattice":lattice,"drains_enabled":drain,"layer_height_mm":sld_rep.layer_height_mm,
                "original_triangles": orig_tri_count,
                "supported_triangles": merged_tri_count,
                "support_contacts":sld_rep.support_tips_mm.len(),
                "tilt_deg": sld_rep.tilt_deg,
                "total_layers":sld_rep.physical_layer_count,
                "drain_hole_diameter_mm": 4.0,
                "drain_holes_mm": sld_rep.drain_holes_mm,
            }));
            }

            let sla_dfm_audit_path = dir_sla.join("sla_dfm_audit.json");
            let sla_dfm_audit_doc = serde_json::json!({
                "schema_version": "3.0",
                "solver_backend": "pure_rust_sld1_tile_laser_slicer",
                "assembly_name": asm.assembly_name,
                "batch_qty": batch,
                "part_count": sla_dfm_audits.len(),
                "parts": sla_dfm_audits
            });
            std::fs::write(
                &sla_dfm_audit_path,
                serde_json::to_vec_pretty(&sla_dfm_audit_doc).map_err(|e| e.to_string())?,
            )
            .map_err(|e| e.to_string())?;
            self.files.push(record_validated_file(
                out_dir,
                &sla_dfm_audit_path,
                "sla",
                "JSON",
                !sla_dfm_audits.is_empty()
                    && serde_json::from_slice::<serde_json::Value>(
                        &std::fs::read(&sla_dfm_audit_path).map_err(|e| e.to_string())?,
                    )
                    .map_err(|e| e.to_string())?["parts"]
                        .as_array()
                        .is_some_and(|v| v.len() == sla_parts.len()),
                "Photopolymer DFM audit synchronized with SLD1 & CTB".to_string(),
            )?);

            let sla_spec_path = dir_sla.join("sla_exposure_spec.json");
            let sla_spec_json = serde_json::json!({
                "assembly_name": asm.assembly_name,
                "batch_qty": batch,
                "status":"review_required",
                "device_interoperability_verified":false,
                "external_stl_includes_internal_masks":false,
                "parts": sla_part_specs
            });
            let sla_spec_bytes =
                serde_json::to_vec_pretty(&sla_spec_json).map_err(|e| e.to_string())?;
            std::fs::write(&sla_spec_path, &sla_spec_bytes).map_err(|e| e.to_string())?;
            sla_spec_path_str = sla_spec_path.display().to_string();
            self.files.push(record_validated_file(
                out_dir,
                &sla_spec_path,
                "sla",
                "JSON",
                !sla_part_specs.is_empty()
                    && std::fs::read(&sla_spec_path).map_err(|e| e.to_string())? == sla_spec_bytes,
                "Selected SLA exposure parameters and machine review requirements".to_string(),
            )?);
        }
        Ok(Summary {
            review: sla_review,
            supported_stl_count: sla_supported_stl_count,
            ctb_count: sla_ctb_count,
            spec_path: sla_spec_path_str,
            expected_masks: expected_masks,
        })
    }
}
