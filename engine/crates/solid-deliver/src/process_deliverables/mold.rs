use super::*;

pub(super) struct Summary {
    pub(super) risks: Vec<String>,
    pub(super) missing_gate: Vec<String>,
    pub(super) missing_source_step: Vec<String>,
    pub(super) expected_fill: usize,
    pub(super) md_path: String,
    pub(super) html_path: String,
}
impl Output<'_> {
    pub(super) fn mold(
        &mut self,
        mold_parts: &[&PartNode],
        mat: &solid_domain::MaterialEntry50,
        programs: &solid_moldflow::mechanics::Programs,
    ) -> Result<Summary, String> {
        use super::mold_report::{escape_html, render_mold_dfm_html, render_mold_dfm_markdown};
        let asm = self.assembly;
        let revision = self.revision;
        let batch = asm.batch_qty;
        let rates = self.rates;
        let out_dir = self.root;
        let dir_mold = out_dir.join("03_mold");
        let mut mold_risks = Vec::new();
        let mut missing_gate = Vec::new();
        let mut missing_source_step = Vec::new();
        let fill_jobs = revision
            .and_then(|r| r.settings.get("fill_jobs"))
            .map(|j| j.as_object().ok_or("Invalid filling plan map"))
            .transpose()?;
        if fill_jobs.is_some_and(|jobs| {
            jobs.keys()
                .any(|id| !mold_parts.iter().any(|p| p.part_id == *id))
        }) {
            return Err("Filling plan without a matching injection member".into());
        }
        let expected_fill = fill_jobs.map_or(0, |jobs| jobs.len());
        let mut mold_md_path_str = String::new();
        let mut mold_html_path_str = String::new();
        if !self.inspection_only && !mold_parts.is_empty() {
            std::fs::create_dir_all(&dir_mold).map_err(|e| e.to_string())?;
            let (layout, pin_diameter) = if let Some(r) = revision {
                let layout = match r.settings["cooling"].as_str() {
                    Some("Conformal") => "conformal",
                    Some("StraightDrilled") => "straight",
                    _ => return Err("Missing selected cooling layout".into()),
                };
                if r.settings["resin"] != mat.material_id {
                    return Err("Resin does not match the submitted revision".into());
                }
                let dia = r.settings["ejector"]
                    .as_f64()
                    .ok_or("Missing revision pin diameter")?;
                (layout, dia)
            } else {
                ("conformal", 4.)
            };
            for (part_index, &mp_part) in mold_parts.iter().enumerate() {
                let slug = sanitize_slug(&mp_part.part_id);
                let dir_mold = if part_index == 0 {
                    dir_mold.clone()
                } else {
                    dir_mold.join(&slug)
                };
                std::fs::create_dir_all(&dir_mold).map_err(|e| e.to_string())?;
                let p_mesh = part_mesh_path(mp_part);
                let mold = programs
                    .get(&mp_part.part_id)
                    .map(|s| s.mold.clone())
                    .unwrap_or_default();
                let mut cycle_from_fill = None;
                let mut flow_rate = None;
                let mut estimates = Vec::new();
                let mut fronts = None;
                if let Some(job) = fill_jobs.and_then(|jobs| jobs.get(&mp_part.part_id)) {
                    use solid_moldflow::surface_fill::{Plan, Surface, METHOD};
                    let plan: Plan =
                        serde_json::from_value(job.clone()).map_err(|e| e.to_string())?;
                    let surface = Surface::from_path(&p_mesh)?;
                    if plan.mesh_sha256 != surface.mesh_sha256
                        || plan.material_id != mat.material_id
                        || plan.feed() != mold.feed
                        || !revision.is_some_and(|r| r.settings["cavities"] == plan.cavities)
                    {
                        return Err(format!(
                            "{} · 改模、模穴或材料已变更，请重新选择浇口",
                            mp_part.part_id
                        ));
                    }
                    let results = surface.compare_studies(
                        &mat.material_id,
                        plan.cavities,
                        &plan.layout,
                        mold.tool,
                        layout == "conformal",
                    )?;
                    estimates = results
                        .iter()
                        .map(|result| result.metrics.clone())
                        .collect();
                    let metrics = &results[plan.layout.selected].metrics;
                    fronts = Some(results[plan.layout.selected].fronts.clone());
                    let (price, tool) =
                        release::quoted_price(rates, &mp_part.part_id, ProcessKind::Mold, batch)
                            .ok_or("Missing fill quote")?;
                    cycle_from_fill = Some(metrics.cycle_s);
                    flow_rate = Some(metrics.quote());
                    if plan.rate(mold.tool, layout == "conformal") != flow_rate
                        || metrics
                            .quote()
                            .iter()
                            .zip(plan.quote)
                            .any(|(a, b)| (*a - b).abs() > 0.000001)
                        || rates[&mp_part.part_id][ProcessKind::Mold.as_str()][0]
                            .as_f64()
                            .is_none_or(|base| (base - metrics.piece_cny).abs() > 1e-6)
                        || price
                            != solid_geometry::machining::quote(
                                true,
                                metrics.piece_cny,
                                tool,
                                batch as f64,
                            )
                            .0
                    {
                        return Err(format!("{} · 浇口估算与报价不同", mp_part.part_id));
                    }
                    let path = dir_mold.join(format!("{slug}_fill.json"));
                    let evidence = serde_json::json!({"method":METHOD,"verified_volume_solve":false,
                "mold_inputs":mold,"cooling_layout":layout,"cycle_model":"rust_fvm_3d_tool_paths",
                "part_id":mp_part.part_id,"mesh_sha256":surface.mesh_sha256,"layout":plan.layout,
                "batch_qty":batch,"amortized_unit_cny":price,"tooling_cny":tool,
                "thickness_mm":surface.thickness_mm,"vertices_mm":surface.nodes,"triangles":surface.triangles,
                "fields":["arrival_s","front_temperature_c","cavity_pressure_mpa"],"solutions":results});
                    let bytes = serde_json::to_vec(&evidence).map_err(|e| e.to_string())?;
                    std::fs::write(&path, &bytes).map_err(|e| e.to_string())?;
                    let check = std::fs::read(&path).map_err(|e| e.to_string())?;
                    let parsed: serde_json::Value =
                        serde_json::from_slice(&check).map_err(|e| e.to_string())?;
                    let valid = bytes == check
                        && parsed["solutions"].as_array().is_some_and(|a| {
                            a.len() == 4
                                && a.iter().all(|r| {
                                    r["scalars"]
                                        .as_array()
                                        .is_some_and(|values| values.len() == surface.nodes.len())
                                })
                        });
                    self.files.push(record_validated_file(
                        out_dir,
                        &path,
                        "mold",
                        "FILL",
                        valid,
                        format!(
                            "{} · G{} · Four surface filling estimates. Volume solve not verified.",
                            mp_part.part_id, plan.layout.selected
                        ),
                    )?);
                }
                if let Some(r) = revision {
                    release::check_mold_quote(
                        r,
                        mp_part,
                        mat,
                        &mold,
                        layout == "conformal",
                        flow_rate,
                    )?;
                }
                let mut pc_rep = simulate_packing_and_cooling(&PackingCoolingRequest {
                    mold_inputs: mold.clone(),
                    mesh_path: &p_mesh,
                    part_id: &mp_part.part_id,
                    material_id: Some(&mat.material_id),
                    packing_pressure_mpa: Some(65.0),
                    coolant_inlet_c: Some(22.0),
                    coolant_flow_lpm: Some(6.0),
                    batch_qty: batch,
                    write_openfoam_case: false,
                    run_openfoam: false,
                    out_dir: None,
                })?;
                pc_rep.select_layout(layout)?;
                let controls = WarpageControls {
                    mold_inputs: mold.clone(),
                    ..Default::default()
                };
                let solve = |channel: &str| {
                    simulate_warpage_controlled(
                        &WarpageFeaRequest {
                            mesh_path: &p_mesh,
                            part_id: &mp_part.part_id,
                            material_id: Some(&mat.material_id),
                            cooling_layout: channel,
                            tolerance_mm: Some(0.50),
                            export_calculix_inp: false,
                            out_dir: None,
                        },
                        &controls,
                    )
                };
                let warp_conf = solve("conformal")?;
                let warp_str = solve("straight")?;
                let uc_rep = analyze_ejection_with_channels(
                    &p_mesh,
                    &mp_part.part_id,
                    "z",
                    Some(&mat.material_id),
                    Some(pin_diameter),
                    layout,
                )?;
                let active = if layout == "straight" {
                    &warp_str
                } else {
                    &warp_conf
                };
                let cycle = if layout == "straight" {
                    &pc_rep.straight
                } else {
                    &pc_rep.conformal
                };
                if cycle_from_fill.is_some_and(|t| (t - cycle.total_cycle_s).abs() > 1e-7)
                    || cycle
                        .thermal
                        .as_ref()
                        .is_none_or(|t| t.start.mold_inputs != mold)
                    || !pc_rep.complete()
                    || !uc_rep.complete()
                    || !warp_conf.complete()
                    || !warp_str.complete()
                    || serde_json::to_value(&cycle.thermal).ok()
                        != serde_json::to_value(&active.thermal).ok()
                    || (std::env::var_os("SOLID_CCX").is_some()
                        && active.calculix_comparison.is_none())
                {
                    return Err(format!(
                        "{} · Thermal and structural evidence do not match the selected study",
                        mp_part.part_id
                    ));
                }
                let gate_clear = mold.feed.as_ref().is_none_or(|feed| {
                    estimates
                        .get(feed.candidate)
                        .is_some_and(|m| m.warning.is_empty())
                });
                let passed = gate_clear
                    && pc_rep.sink_mark_pass
                    && active.pass
                    && active.pcg_residual <= 1e-5
                    && cycle.center_temperature_c <= cycle.ejection_temperature_c
                    && uc_rep.ejection_pass
                    && !uc_rep.ejector_pins.is_empty()
                    && uc_rep
                        .ejector_pins
                        .iter()
                        .all(|pin| (pin.dia_mm as f64 - pin_diameter).abs() < 0.001);
                let body = Path::new(&mp_part.source_mesh_path);
                let original_step = is_component_brep(body);
                if original_step && !release::valid_component_step(body, mp_part) {
                    return Err(format!(
                        "Invalid source for {}. Reload the component.",
                        mp_part.part_id
                    ));
                }
                let source_check = if original_step {
                    solid_geometry::draw::inspect(body).ok()
                } else {
                    None
                };
                let checked_source =
                    original_step && release::agree_with_kernel(body, source_check.as_ref());
                let eligible = passed && checked_source && mold.feed.is_some();
                if !passed {
                    mold_risks.push(mp_part.part_id.clone());
                }
                if !original_step {
                    missing_source_step.push(mp_part.part_id.clone());
                }
                if mold.feed.is_none() {
                    missing_gate.push(mp_part.part_id.clone());
                }
                let evidence = dir_mold.join(format!("{slug}_thermal.json"));
                let design_sha = sha256_file(&p_mesh).map_err(|e| e.to_string())?.1;
                let source_sha = if original_step {
                    Some(sha256_file(body).map_err(|e| e.to_string())?.1)
                } else {
                    None
                };
                let mut checks = serde_json::json!({"part_id":mp_part.part_id,"material_id":mat.material_id,
            "design_mesh_sha256":design_sha,"source_step_sha256":source_sha,
            "source_kernel":source_check,
            "geometry_basis":if original_step{"source_step"}else{"faceted_reconstruction"},
            "gate_selected":mold.feed.is_some(),"mold_requirements_met":eligible,
            "planning_shots_per_tool":mold.tool.shots(),"tool_sets":batch.div_ceil(mold.tool.capacity(mold.cavities)),
            "cooling_layout":layout,"pin_diameter_mm":pin_diameter,"passed":passed,
            "cost_basis":if flow_rate.is_some(){"selected_gate_and_cycle"}else{"preliminary_no_gate"},
            "mold_inputs":mold,
            "packing":pc_rep,"warpage":active,"ejection":uc_rep});
                for key in ["packing", "warpage", "ejection"] {
                    checks[key]["mesh_path"] = format!("sha256:{design_sha}").into();
                }
                let dfm_input = if original_step {
                    body
                } else {
                    p_mesh.as_path()
                };
                let dfm_res = cad_apply_dfm_brep(&CadApplyDfmBrepRequest {
                    input_path: dfm_input,
                    process: "mold",
                    // The approved finished part already contains its chosen changes.
                    draft_deg: 0.,
                    fillet_mm: 0.,
                    shell_wall_mm: 0.0,
                    shrinkage_pct: mat.shrink_flow_pct,
                    cnc_corner_r_mm: 0.0,
                    out_dir: Some(&dir_mold),
                })
                .map_err(|e| e.to_string())?;

                let mold_step = dfm_res
                    .output_step_path
                    .as_ref()
                    .map(PathBuf::from)
                    .unwrap_or_else(|| dir_mold.join(format!("{}_mold_dfm.step", slug)));
                self.sources.insert(
                    mp_part.part_id.clone(),
                    crate::datum_audit::Source::Cavity(
                        mold_step.clone(),
                        PathBuf::from(&dfm_res.output_stl_path),
                        1. + mat.shrink_flow_pct / 100.,
                    ),
                );
                if dfm_res.output_step_path.is_none() {
                    let dfm_tris = read_triangles_mm(Path::new(&dfm_res.output_stl_path))
                        .map_err(|e| e.to_string())?;
                    write_faceted_brep_step(
                        &mold_step,
                        &mp_part.part_id,
                        "Mold cavity faceted reconstruction for review",
                        &[(mp_part.part_id.clone(), dfm_tris)],
                    )?;
                }
                let readback = solid_geometry::draw::inspect(&mold_step).ok();
                let checked_cavity = dfm_res.valid_solid
                    && release::agree_with_kernel(&mold_step, readback.as_ref());
                checks["cavity_kernel"] = serde_json::json!(readback);
                checks["mold_requirements_met"] = (eligible && checked_cavity).into();
                self.files.push(record_validated_file(
                    out_dir,
                    &mold_step,
                    "mold",
                    "STEP",
                    checked_cavity && (!original_step || checked_source),
                    format!(
                        "{} ({})",
                        if original_step {
                            "OCCT B-Rep DFM STEP"
                        } else {
                            "Review only, faceted mold cavity STEP"
                        },
                        mp_part.part_id
                    ),
                )?);
                std::fs::write(
                    &evidence,
                    serde_json::to_vec_pretty(&checks).map_err(|e| e.to_string())?,
                )
                .map_err(|e| e.to_string())?;
                let check: serde_json::Value =
                    serde_json::from_slice(&std::fs::read(&evidence).map_err(|e| e.to_string())?)
                        .map_err(|e| e.to_string())?;
                self.files.push(record_validated_file(
                    out_dir,
                    &evidence,
                    "mold",
                    "THERMAL",
                    serde_json::to_vec_pretty(&checks).is_ok_and(|expected| {
                        std::fs::read(&evidence).is_ok_and(|b| b == expected)
                    }) && check["part_id"] == mp_part.part_id
                        && check["passed"] == passed
                        && check["warpage"]["cooling_layout"] == layout
                        && check["ejection"]["material_id"] == mat.material_id,
                    format!(
                        "{} · {} · Ø{pin_diameter} · {}",
                        mp_part.part_id,
                        layout,
                        if passed { "pass" } else { "review" }
                    ),
                )?);
                for (path_s, fmt, note) in [
                    (&dfm_res.output_stl_path, "STL", "DFM-modified mold STL"),
                    (
                        &dfm_res.output_meshbin_path,
                        "MESHBIN",
                        "DFM-modified SM3D meshbin",
                    ),
                    (
                        &dfm_res.spec_json_path,
                        "JSON",
                        "DFM transformation spec JSON",
                    ),
                ] {
                    let pp = PathBuf::from(path_s);
                    if pp.is_file() {
                        self.files.push(record_validated_file(
                            out_dir,
                            &pp,
                            "mold",
                            fmt,
                            dfm_res.valid_solid || fmt == "JSON",
                            format!("{} ({})", note, mp_part.part_id),
                        )?);
                    }
                }
                let dfm_res = &dfm_res;
                let digest = checks["design_mesh_sha256"]
                    .as_str()
                    .ok_or("Missing design mesh digest")?;
                let study = crate::iso_drawing_pdf::mold_report::Study {
                    revision: revision.map_or("draft", |r| r.revision.as_str()),
                    mesh_digest: digest,
                    material: mat,
                    mold: &mold,
                    packing: &pc_rep,
                    conformal: &warp_conf,
                    straight: &warp_str,
                    eject: &uc_rep,
                    prices: release::quoted_price(
                        rates,
                        &mp_part.part_id,
                        ProcessKind::Mold,
                        batch,
                    ),
                    estimates: &estimates,
                    fronts: fronts.as_ref(),
                    passed,
                    original_step,
                };
                let pdf = dir_mold.join(format!("{slug}_mold_review.pdf"));
                let pdf_ok = study.write(&p_mesh, &pdf)?;
                self.files.push(record_validated_file(
                    out_dir,
                    &pdf,
                    "mold",
                    "PDF",
                    pdf_ok,
                    format!(
                        "{} · A4 process review with cooling, warpage and ejection",
                        mp_part.part_id
                    ),
                )?);
                let feed = mold.feed.as_ref().map_or_else(
                    || "未指定浇口，按等效浇口与均匀初温进行初估".into(),
                    |f| {
                        format!(
                            "G{} · {} 个浇口 · 表面充模估算，未校核三维充模",
                            f.candidate,
                            f.gates.len()
                        )
                    },
                );
                let lineage = if original_step {
                    "已核对源 STEP"
                } else {
                    "网格重建，仅限评审，需关联源 STEP"
                };
                let verdict=format!("{lineage} · {} · {} · Ø{pin_diameter} mm · 缩痕 {:.3} mm · 翘曲 {:.3} mm · 顶白 {} 处 · 顶穿 {} 处 · {}",
                mat.material_id,if layout=="straight"{"直钻"}else{"随形"},pc_rep.max_sink_mark_mm,active.max_warpage_mm,
                uc_rep.whitening_risk_count,uc_rep.punching_risk_count,if passed {"估算符合限值"} else {"需复核"});
                let balance = cycle.thermal.as_ref().ok_or("Missing heat balance")?;
                let structural=active.calculix_comparison.as_ref().map_or_else(||"C3D8I · 未运行位移数值对照".to_owned(),
                |c|format!("C3D8I 与 CalculiX {} 同网格同载荷对照 {} 个节点，最大位移差 {:.3e} mm，实物翘曲仍需测量",c.version,c.nodes_checked,c.max_vector_error_mm));
                let details=format!("充模 {:.2} s · 保压 {:.2} s · 保压后冷却 {:.2} s · 开合模和顶出 {:.2} s，共 {:.2} s。热模型 {} 个单元，热平衡相对误差 {:.2e}。{}。顶针座 {}/{}，{}，{}。{feed}。单周期估算采用{}（{} 穴）的局部导热路径与串联水路。未验证三域流固耦合、模具寿命或工厂量产能力。",
                pc_rep.fill_time_s,pc_rep.gate_freeze_time_s,cycle.after_pack_s,pc_rep.open_close_s,cycle.total_cycle_s,
                balance.active_cells,balance.relative_energy_error,structural,uc_rep.ejector_pins.len(),uc_rep.requested_pin_count,
                if uc_rep.reactions_balanced{"反力平衡"}else{"反力未平衡"},if uc_rep.direct_pull_clear{"未检测到直出倒扣"}else{"存在倒扣，直出未通过"},study.tool_name(),mold.cavities);
                let mold_md_path = dir_mold.join("mold_dfm_report.md");
                let mold_html_path = dir_mold.join("mold_dfm_report.html");
                let mut md_body = render_mold_dfm_markdown(
                    asm, mp_part, mat, &pc_rep, &warp_conf, &warp_str, &uc_rep, dfm_res,
                );
                let html_body = render_mold_dfm_html(
                    asm, mp_part, mat, &pc_rep, &warp_conf, &warp_str, &uc_rep, dfm_res, rates,
                );
                md_body.insert_str(
                    0,
                    &format!(
                        "**{verdict}**\n\n{details}\n\n{}\n\n{}\n\n",
                        pc_rep.provenance, active.provenance
                    ),
                );
                let html_body = html_body.replacen(
                    "<body>",
                    &format!(
                        "<body><p><b>{}</b></p><p>{}</p><p>{}</p><p>{}</p>",
                        escape_html(&verdict),
                        escape_html(&details),
                        escape_html(&pc_rep.provenance),
                        escape_html(&active.provenance)
                    ),
                    1,
                );
                std::fs::write(&mold_md_path, &md_body).map_err(|e| e.to_string())?;
                std::fs::write(&mold_html_path, &html_body).map_err(|e| e.to_string())?;
                if part_index == 0 {
                    mold_md_path_str = mold_md_path.display().to_string();
                    mold_html_path_str = mold_html_path.display().to_string();
                }

                self.files.push(record_validated_file(
                    out_dir,
                    &mold_md_path,
                    "mold",
                    "MARKDOWN",
                    md_body.contains("## ") && md_body.len() > 200,
                    "Chinese factory Mold DFM + Cooling/Warpage/Ejector spec".to_string(),
                )?);
                self.files.push(record_validated_file(
                    out_dir,
                    &mold_html_path,
                    "mold",
                    "HTML",
                    html_body.contains("<!DOCTYPE html>") && html_body.contains("<svg"),
                    "Printable standalone HTML with 3 embedded inline SVG charts".to_string(),
                )?);
            }
        }
        Ok(Summary {
            risks: mold_risks,
            missing_gate: missing_gate,
            missing_source_step: missing_source_step,
            expected_fill: expected_fill,
            md_path: mold_md_path_str,
            html_path: mold_html_path_str,
        })
    }
}
