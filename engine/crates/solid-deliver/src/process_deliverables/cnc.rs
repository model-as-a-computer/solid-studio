use super::*;

pub(super) struct Summary {
    pub(super) review: Vec<String>,
    pub(super) drawing_pdf_count: usize,
    pub(super) setup_sheet_path: String,
}
impl Output<'_> {
    pub(super) fn cnc(&mut self, cnc_parts: &[&PartNode]) -> Result<Summary, String> {
        let asm = self.assembly;
        let revision = self.revision;
        let batch = asm.batch_qty;
        let out_dir = self.root;
        let dir_cnc = out_dir.join("04_cnc");
        let mut cnc_review = Vec::new();
        let mut cnc_drawing_pdf_count = 0usize;
        let mut cnc_setup_sheet_path_str = String::new();
        if !self.inspection_only && !cnc_parts.is_empty() {
            std::fs::create_dir_all(&dir_cnc).map_err(|e| e.to_string())?;
            let mut setup_sheet_sections: Vec<String> = Vec::new();
            for p in cnc_parts {
                let mp = part_mesh_path(p);
                if !mp.is_file() {
                    return Err(format!(
                        "Component mesh disappeared during export for {}",
                        p.part_id
                    ));
                }
                use solid_geometry::dfm::{self, Measurement, Method, Recipe};
                let slug = sanitize_slug(&p.part_id);
                let tris = read_triangles_mm(&mp)?;
                let design = tris
                    .iter()
                    .map(|t| t.map(|p| p.map(|x| x as f32)))
                    .collect::<Vec<_>>();
                let approved = revision
                    .and_then(|r| r.settings["geometry_changes"].get(&p.part_id))
                    .and_then(|c| c.get("adaptation"))
                    .filter(|v| v["process"] == "cnc");
                let proof: Measurement = if let Some(v) = approved {
                    let proof = serde_json::from_value(v.clone()).map_err(|e| e.to_string())?;
                    dfm::verify(&design, &proof)?;
                    proof
                } else {
                    dfm::manufacture(&design, Recipe::cnc(Method::FiveAxis))?.1
                };
                let (method, corner) = match proof.recipe.method {
                    Method::FiveAxis => ("C-A 五轴", "保留原角"),
                    Method::ThreeAxisR3 => ("C-B 三轴", "内角 R3.0 mm"),
                    Method::ThreeAxisPreserve => ("C-C 三轴", "保留原角"),
                    Method::Mold => return Err("Cannot apply mold operation as CNC method".into()),
                };
                let step_path = dir_cnc.join(format!("{}.step", slug));
                let body = Path::new(&p.source_mesh_path);
                if is_component_brep(body) {
                    std::fs::copy(body, &step_path).map_err(|e| e.to_string())?;
                } else {
                    write_faceted_brep_step(
                        &step_path,
                        &p.part_id,
                        "ADR-24 CNC faceted STEP",
                        &[(p.part_id.clone(), tris)],
                    )?;
                }
                // DRAW checks the delivered bytes as a separately loaded solid,
                // including exact curve/surface consistency and intersections.
                let projection = solid_geometry::draw::project(&step_path)
                    .map_err(|error| {
                        eprintln!("{} · {error}", p.part_id);
                        error
                    })
                    .ok();
                let kernel = projection
                    .as_ref()
                    .map(|p| p.inspection.clone())
                    .or_else(|| solid_geometry::draw::inspect(&step_path).ok());
                let valid = release::valid_component_step(&step_path, p)
                    && release::agree_with_kernel(&step_path, kernel.as_ref());
                if valid {
                    self.sources.insert(
                        p.part_id.clone(),
                        crate::datum_audit::Source::Step(step_path.clone()),
                    );
                }
                let undersize = proof
                    .cnc_features
                    .as_ref()
                    .ok_or("Missing tool clearance evidence")?
                    .undersize(3.);
                let rate = solid_geometry::machining::estimate(
                    proof.recipe.method,
                    p.metrics.bbox_size_mm,
                    p.metrics.volume_cm3,
                    p.metrics.surface_area_cm2,
                    undersize,
                    1.,
                );
                let clearance =
                    solid_geometry::mill_access::survey(&design, proof.recipe.method, 6.)?;
                if clearance.mesh_sha256 != proof.finished_sha256 {
                    return Err("Mismatched machining surface".into());
                }
                let feasible = valid
                    && projection.is_some()
                    && proof.accessible()
                    && undersize == 0
                    && clearance.passed()
                    && (proof.recipe.method != Method::ThreeAxisR3
                        || (!proof.radii.is_empty()
                            && proof
                                .radii
                                .iter()
                                .all(|r| r.internal && (r.radius_mm - 3.).abs() < 0.01)));
                if !feasible {
                    cnc_review.push(p.part_id.clone());
                }
                let detail = dir_cnc.join(format!("{slug}_features.json"));
                let doc = serde_json::json!({"part_id":p.part_id,"method":method,"corner_policy":corner,
                "step_sha256":sha256_file(&step_path).map_err(|e|e.to_string())?.1,
                "kernel_check":kernel,"projection":projection.as_ref().map(|p|p.proof()),
                "step_basis":if is_component_brep(body){"source_step"}else{"faceted_from_approved_mesh"},
                "step_matches_part":valid,"geometry_screen_passed":feasible,
                "tool_diameter_mm":6.0,"features_below_tool_radius":undersize,
                "stock_mm":rate.stock_mm,"removed_percent":rate.removed_percent,
                "estimated_unit_cny":rate.single_piece_cny*solid_geometry::machining::quantity_factor(batch as f64),
                "fixture_and_toolholder_collision_verified":false,"clearance":clearance,
                "scope":"Sampled ball-end and cylindrical holder approaches against finished geometry. No stock, inter-site moves, machine travel or fixtures checked.",
                "measurements":proof});
                std::fs::write(
                    &detail,
                    serde_json::to_vec_pretty(&doc).map_err(|e| e.to_string())?,
                )
                .map_err(|e| e.to_string())?;
                let result: serde_json::Value =
                    serde_json::from_slice(&std::fs::read(&detail).map_err(|e| e.to_string())?)
                        .map_err(|e| e.to_string())?;
                self.files.push(record_validated_file(
                    out_dir,
                    &detail,
                    "cnc",
                    "FEATURES",
                    result["geometry_screen_passed"] == feasible
                        && result["measurements"]["setups"] == proof.setups
                        && serde_json::from_value::<solid_geometry::mill_access::Survey>(
                            result["clearance"].clone(),
                        )
                        .ok()
                        .as_ref()
                            == Some(&clearance),
                    format!(
                        "{method} · {corner} · {} faces · {} blocked",
                        proof.checked_faces,
                        proof.inaccessible_faces.len()
                    ),
                )?);
                self.files.push(record_validated_file(
                out_dir,
                &step_path,
                "cnc",
                "STEP",
                valid,
                format!(
                    "CNC component STEP, independent validity and dimensions required ({:.1}% removal, {} setups)",
                    rate.removed_percent, proof.setups
                ),
            )?);

                let pdf_path = dir_cnc.join(format!("{}_iso_drawing.pdf", slug));
                let pdf_rep = draw_part(
                    &Iso2dDrawingRequest {
                        input_path: &mp,
                        part_id: Some(&p.part_id),
                        out_pdf_path: &pdf_path,
                        material_label: Some("AL 6061-T6"),
                        finish_spec: None,
                        batch_qty: batch,
                        process_hint: Some(ProcessKind::Cnc),
                    },
                    projection.as_ref(),
                )?;
                self.files.push(record_validated_file(
                out_dir,
                &pdf_path,
                "cnc",
                "PDF",
                pdf_rep.valid_pdf_header && pdf_rep.vector_segment_count>0,
                format!(
                    "ISO 128 2D Tolerance Engineering Drawing PDF ({} views, {} callouts, {} vector segs)",
                    pdf_rep.views_rendered.len(),
                    pdf_rep.callout_count,
                    pdf_rep.vector_segment_count
                ),
            )?);
                cnc_drawing_pdf_count += 1;

                setup_sheet_sections.push(format!(
                "## {} · {method}\n\n- {slug}.step · {slug}_iso_drawing.pdf\n- {corner} · {} 次装夹 · 已复测 {} 处圆角\n- 6061-T6 · 毛坯 {:.2} × {:.2} × {:.2} mm · 预计去料 {:.1}%\n- {} 个检查面，{} 面刀轴不可达，{} 处需小刀或清根。{}\n- Ø6 球头刀 · 伸出 25 mm · Ø20 圆柱刀柄 · {}。\n- 仅复核成品曲面采样点进退刀。夹具、余料、连刀、机床行程、表面处理与配合公差仍需工厂复核。\n\n{}",
                p.part_id,proof.setups,proof.radii.len(),rate.stock_mm[0],
                rate.stock_mm[1],rate.stock_mm[2],rate.removed_percent,
                proof.checked_faces,proof.inaccessible_faces.len(),undersize,
                if feasible {"几何检查通过"}else{"禁止按此方案直接加工"},clearance.description(),clearance.feature_table()));
            }
            let cnc_setup_sheet_path = dir_cnc.join("cnc_setup_sheet.md");
            let setup_md = format!(
                "# CNC 加工方案与 2D 工程图（`{}` · 批量 `N = {}`）\n\n{}\n",
                asm.assembly_name,
                batch,
                setup_sheet_sections.join("\n")
            );
            std::fs::write(&cnc_setup_sheet_path, &setup_md).map_err(|e| e.to_string())?;
            cnc_setup_sheet_path_str = cnc_setup_sheet_path.display().to_string();
            self.files.push(record_validated_file(
                out_dir,
                &cnc_setup_sheet_path,
                "cnc",
                "MARKDOWN",
                std::fs::read_to_string(&cnc_setup_sheet_path).is_ok_and(|s| s == setup_md)
                    && !setup_sheet_sections.is_empty(),
                "CNC STEP + ISO 2D Drawing factory handoff sheet".to_string(),
            )?);
        }
        Ok(Summary {
            review: cnc_review,
            drawing_pdf_count: cnc_drawing_pdf_count,
            setup_sheet_path: cnc_setup_sheet_path_str,
        })
    }
}
