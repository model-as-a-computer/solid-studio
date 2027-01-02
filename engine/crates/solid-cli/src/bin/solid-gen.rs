//! Offline command line for shared Studio operations.
use clap::Parser;
use projects::ProjectSubcommand;
use solid_cli::EngineSession;
use solid_domain::{OcctDfmEditRequest, ZoomLevel};
use std::path::PathBuf;
use std::process::ExitCode;
#[path = "solid_gen/projects.rs"]
mod projects;
use files::FsSubcommand;
use projects::handle_project_cmd;
#[path = "solid_gen/files.rs"]
mod files;
use files::handle_fs_cmd;
use print::PrintSubcommand;
#[path = "solid_gen/print.rs"]
mod print;
use print::handle_print_cmd;
#[path = "solid_gen/assembly_args.rs"]
mod assembly_args;
use assembly_args::AssemblySubcommand;
#[path = "solid_gen/assembly.rs"]
mod assembly;
use assembly::handle_assembly_cmd;
#[path = "solid_gen/commands.rs"]
mod commands;
#[path = "solid_gen/rp1.rs"]
mod rp1;
#[path = "solid_gen/recovery_book.rs"]
mod recovery_book;
use commands::{Cli, Commands, MoldflowSubcommand, OcctSubcommand};

fn main() -> ExitCode {
    // The JIT runtime resolves its target from the overlay. Resolve the
    // operator's CLI paths from the directory that launched the command.
    if let Some(base) = std::env::var_os("SOLID_CLI_CWD") {
        if let Err(e) = std::env::set_current_dir(&base) {
            eprintln!("Could not enter the CLI working directory: {e}");
            return ExitCode::FAILURE;
        }
    }
    let cli = Cli::parse();
    // Only commands operating explicitly on the legacy examples start
    // with a robot. Project, state, CAD, print and filesystem tools do not.
    let mut session = match &cli.command {
        Commands::Ingest { .. } | Commands::Explore { .. } | Commands::Zoom { .. }
        | Commands::Moldflow { .. } | Commands::Dfm { .. } | Commands::Bom { .. }
        | Commands::Deliver { .. } => EngineSession::adora_reference(),
        _ => EngineSession::default(),
    };

    let res: Result<(), String> = match cli.command {
        Commands::UrdfRecover { urdf, out, verify_rp1 } => {
            solid_ingest::assembly::recovery::recover(&urdf, &out)
                .and_then(|report| {
                    recovery_book::write(&out, &report)?;
                    if let Some(dir) = verify_rp1 {
                        rp1::verify_recovery(&dir, &out, &report)?;
                    }
                    println!("{}", serde_json::to_string_pretty(&report).map_err(|e|e.to_string())?);
                    Ok(())
                })
        }
        Commands::Rp1Check { fixtures, urdf } => rp1::run(&fixtures, &urdf),
        Commands::Ingest {
            adora_dir,
            so102_dir,
            json,
        } => {
            let brief = session.run_brief_ingest(adora_dir.as_deref(), so102_dir.as_deref(), None);
            match brief {
                Ok(b) => {
                    if json {
                        println!("{}", serde_json::to_string_pretty(&b).unwrap());
                    } else if let Some(rep) = &b.ingest_report {
                        println!("=== Adora Nano Brownfield Asset Ingest ===");
                        println!(
                            "URDF: {} | links={} joints={} spacing={:.2} mm reach={:.2} mm head_pan=[{:.1}°, {:.1}°]",
                            rep.urdf.robot_name,
                            rep.urdf.link_count,
                            rep.urdf.joint_count,
                            rep.urdf.dual_arm_spacing_mm,
                            rep.urdf.arm_reach_mm,
                            rep.urdf.head_pan_lower_deg,
                            rep.urdf.head_pan_upper_deg
                        );
                        for st in &rep.step_files {
                            println!(
                                "STEP: {:28} | solids={:3} faces={:6} bsplines={:4} cyl={:4} | sha256={}..",
                                st.file_name,
                                st.manifold_solid_brep,
                                st.advanced_face,
                                st.b_spline_surface_with_knots,
                                st.cylindrical_surface,
                                solid_domain::prefix(&st.sha256, 12)
                            );
                        }
                        println!(
                            "Catalog: {} parts | {} internal brackets (M11-M17) | {} baseline steel molds | {} inserts ({}x M3*8 + {}x M2*6)",
                            rep.base_catalog.len(),
                            rep.internal_bracket_count,
                            rep.baseline_steel_mold_count,
                            rep.total_heat_set_inserts,
                            rep.total_m3x8_inserts,
                            rep.total_m2x6_inserts
                        );
                    } else {
                        println!(
                            "Assets directory not found locally; loaded default Adora Nano brief."
                        );
                    }
                    Ok(())
                }
                Err(e) => Err(e),
            }
        }
        Commands::Explore {
            batch,
            payload,
            max_deflection,
            json,
        } => {
            if let Err(e) = session.model.set_batch_volume(batch) {
                Err(e.to_string())
            } else {
                let plans = session.model.explore_pareto(payload, max_deflection);
                if json {
                    println!("{}", serde_json::to_string_pretty(&plans).unwrap());
                } else {
                    println!(
                        "=== Explore Pareto (N={} units, payload={} g, limit<={} mm) ===",
                        batch, payload, max_deflection
                    );
                    for p in &plans {
                        println!(
                            "[{}] {:34} | TCO: ¥{:>7.0} | Molds: {:2} (¥{:>5.1}万) | Defl: {:.2} mm ({}) | SF: {:.2}{}",
                            p.code,
                            p.name,
                            p.unit_tco_cny,
                            p.mold_count,
                            p.upfront_mold_cny / 10_000.0,
                            p.physics.tip_deflection_mm,
                            if p.physics.deflection_pass { "PASS" } else { "FAIL" },
                            p.physics.safety_factor,
                            if p.recommended { "  <-- RECOMMENDED" } else { "" }
                        );
                    }
                }
                Ok(())
            }
        }
        Commands::Zoom {
            level,
            target,
            fullscreen,
            variant,
            batch,
            json,
        } => {
            if let Err(e) = session.model.set_batch_volume(batch) {
                Err(e.to_string())
            } else if let Some(zl) = ZoomLevel::from_str_loose(&level) {
                match session.zoom_navigate(zl, target.as_deref(), fullscreen, variant.as_deref()) {
                    Ok(scope) => {
                        if json {
                            println!("{}", serde_json::to_string_pretty(&scope).unwrap());
                        } else {
                            let bc: Vec<String> =
                                scope.breadcrumbs.iter().map(|b| b.label.clone()).collect();
                            println!(
                                "=== ADR-09 Semantic Zoom: {} | fullscreen={} | ghost={:.0}% ===",
                                bc.join(" › "),
                                scope.fullscreen,
                                scope.ghost_opacity * 100.0
                            );
                            for v in &scope.local_variants {
                                println!(
                                    "  [{:6}] {:36} | Local ¥{:>6.0} | {} | Robot TCO ¥{:>6.0} ({:+.0}){}",
                                    v.code,
                                    v.name,
                                    v.local_cost_cny,
                                    v.local_metric_value,
                                    v.bubble_up_robot_tco_cny,
                                    v.bubble_up_delta_cny,
                                    if v.id == scope.selected_variant_id { "  <-- SELECTED" } else { "" }
                                );
                            }
                            println!(
                                "  Bubble-Up: L3 ¥{:.0} -> L2 ¥{:.0}/side (¥{:.0} dual) -> L1 ¥{:.0} -> L0 ¥{:.0} (reconciled={})",
                                scope.bubble_up_chain.l3_part_cost_cny,
                                scope.bubble_up_chain.l2_per_side_cost_cny,
                                scope.bubble_up_chain.l2_dual_arm_cost_cny,
                                scope.bubble_up_chain.l1_module_cost_cny,
                                scope.bubble_up_chain.l0_whole_robot_tco_cny,
                                scope.bubble_up_chain.reconciled
                            );
                        }
                        Ok(())
                    }
                    Err(e) => Err(e),
                }
            } else {
                Err(format!(
                    "Invalid zoom level '{}'; expected L0|L1|L2|L3",
                    level
                ))
            }
        }
        Commands::Occt { action } => match action {
            OcctSubcommand::Inspect { input, json } => match session.run_occt_inspect(&input) {
                Ok(rep) => {
                    if json {
                        println!("{}", serde_json::to_string_pretty(&rep).unwrap());
                    } else {
                        println!(
                            "=== OCCT {} B-Rep Inspect: {} ===",
                            rep.occt_version, rep.input_path
                        );
                        println!(
                            "Solids={} Shells={} Faces={} Edges={} | Dims={:.2}×{:.2}×{:.2} mm | Vol={:.2} cm³ | Valid={}",
                            rep.solid_count,
                            rep.shell_count,
                            rep.face_count,
                            rep.edge_count,
                            rep.dims_mm[0],
                            rep.dims_mm[1],
                            rep.dims_mm[2],
                            rep.volume_cm3,
                            rep.brep_valid
                        );
                    }
                    Ok(())
                }
                Err(e) => Err(e),
            },
            OcctSubcommand::DfmEdit {
                input,
                output,
                draft_deg,
                fillet_mm,
                coring_mm,
                shrinkage_pct,
                stl,
                json,
            } => {
                let req = OcctDfmEditRequest {
                    input_step: input,
                    output_step: output,
                    output_stl: stl,
                    draft_deg,
                    fillet_mm,
                    coring_mm,
                    shrinkage_pct,
                };
                match session.run_occt_dfm_edit(&req) {
                    Ok(res) => {
                        if json {
                            println!("{}", serde_json::to_string_pretty(&res).unwrap());
                        } else {
                            println!(
                                "=== OCCT {} B-Rep DFM Edit (BRepCheck={}) ===",
                                res.occt_version, res.brep_check_passed
                            );
                            println!("Ops    : {}", res.operations_applied.join(" ; "));
                            println!(
                                "Before : {} faces | {:.2}×{:.2}×{:.2} mm | {:.2} cm³",
                                res.before.face_count,
                                res.before.dims_mm[0],
                                res.before.dims_mm[1],
                                res.before.dims_mm[2],
                                res.before.volume_cm3
                            );
                            println!(
                                "After  : {} faces | {:.2}×{:.2}×{:.2} mm | {:.2} cm³ (scale={:.5})",
                                res.after.face_count,
                                res.after.dims_mm[0],
                                res.after.dims_mm[1],
                                res.after.dims_mm[2],
                                res.after.volume_cm3,
                                res.scale_factor_applied
                            );
                            println!(
                                "Output : {} ({} B, sha256={}..)",
                                res.output_step_path,
                                res.output_step_size_bytes,
                                solid_domain::prefix(&res.output_step_sha256, 12)
                            );
                        }
                        Ok(())
                    }
                    Err(e) => Err(e),
                }
            }
        },
        Commands::Moldflow {
            action,
            resin,
            candidate,
            apply_gate,
            openfoam_dir,
            pptx,
            stl,
            json,
        } => {
            if let Some(sub) = action {
                match sub {
                    MoldflowSubcommand::Solve3d {
                        out_dir,
                        force,
                        json: j,
                    } => {
                        let od = out_dir.map(PathBuf::from);
                        match session.moldflow_solve_native_3d(
                            od.as_deref(),
                            force,
                            None,
                            None,
                            None,
                        ) {
                            Ok(rep) => {
                                if j {
                                    println!("{}", serde_json::to_string_pretty(&rep).unwrap());
                                } else {
                                    println!(
                                        "=== ADR-13 M02 reference ({} | executed now={}) ===",
                                        rep.source_kind, rep.executed_now
                                    );
                                    println!(
                                        "Method {} | Recorded wall time {:.1}s",
                                        rep.solver_used, rep.total_batch_wall_s
                                    );
                                    for note in &rep.limitations {
                                        println!("Review required · {note}");
                                    }
                                    for c in &rep.candidates {
                                        println!(
                                            "  [{}] {:30} | {:6} cells ({:5.1}s) | Fill {} | Clamp {} | Tmax {:5.1}°C | Cycle {}",
                                            c.candidate_id,
                                            c.runner_kind,
                                            c.mesh_cells,
                                            c.solve_wall_s,
                                            c.final_3d_fill_pct.map_or("n/a".to_string(),|v|format!("{v:.1}%")),
                                            c.peak_clamping_ton.map_or("n/a".to_string(),|v|format!("{v:.1}T")),
                                            c.peak_temp_c,
                                            c.cycle_time_s.map_or("n/a".to_string(),|v|format!("{v:.1}s"))
                                        );
                                    }
                                }
                                Ok(())
                            }
                            Err(e) => Err(e),
                        }
                    }
                    MoldflowSubcommand::ExportMeshbin {
                        out,
                        stl: stl_in,
                        json: j,
                    } => {
                        let stl_pb = stl_in.map(PathBuf::from);
                        match solid_moldflow::export_m02_shell_meshbin(
                            stl_pb.as_deref(),
                            std::path::Path::new(&out),
                        ) {
                            Ok(hdr) => {
                                if j {
                                    println!(
                                        "{}",
                                        serde_json::to_string_pretty(&serde_json::json!({
                                            "path": out,
                                            "version": hdr.version,
                                            "num_triangles": hdr.num_triangles,
                                            "size_bytes": hdr.size_bytes
                                        }))
                                        .unwrap()
                                    );
                                } else {
                                    println!(
                                        "Exported SM3D v{} meshbin: {} ({} tris, {} bytes)",
                                        hdr.version, out, hdr.num_triangles, hdr.size_bytes
                                    );
                                }
                                Ok(())
                            }
                            Err(e) => Err(e),
                        }
                    }
                    MoldflowSubcommand::DragGate {
                        candidate: cid,
                        gate,
                        dx,
                        dy,
                        dz,
                        json: j,
                    } => match session.moldflow_drag_gate(
                        &resin,
                        &cid,
                        gate,
                        None,
                        Some([dx, dy, dz]),
                        false,
                    ) {
                        Ok(res) => {
                            if j {
                                println!("{}", serde_json::to_string_pretty(&res).unwrap());
                            } else {
                                println!(
                                    "[DragGate {} #{}] snapped=({:.1}, {:.1}, {:.1}) mm in {} ms | Clamp {:.1}T -> {:.1}T ({:+.1}T) | TCO ¥{:.0}",
                                    res.candidate_id,
                                    res.gate_index,
                                    res.snapped_pos_mm[0],
                                    res.snapped_pos_mm[1],
                                    res.snapped_pos_mm[2],
                                    res.solve_time_ms,
                                    res.before_clamping_ton,
                                    res.after_clamping_ton,
                                    res.clamping_delta_ton,
                                    res.after_robot_tco_cny
                                );
                            }
                            Ok(())
                        }
                        Err(e) => Err(e),
                    },
                }
            } else {
                if let Some(ref g) = apply_gate {
                    if let Err(e) = session.model.apply_moldflow_gate_decision(g) {
                        return fail(&e.to_string());
                    }
                }
                let pptx_pb = pptx.map(PathBuf::from);
                let stl_pb = stl.map(PathBuf::from);
                let of_pb = openfoam_dir.map(PathBuf::from);

                if candidate.eq_ignore_ascii_case("all") {
                    match solid_moldflow::run_full_moldflow_reconciliation(
                        &resin,
                        pptx_pb.as_deref(),
                        stl_pb.as_deref(),
                        of_pb.as_deref(),
                        1680.0,
                    ) {
                        Ok(rep) => {
                            if json {
                                println!("{}", serde_json::to_string_pretty(&rep).unwrap());
                            } else {
                                println!(
                                    "=== ADR-10 Dual-Layer Moldflow ({} {}) ===",
                                    rep.resin.producer, rep.resin.grade_name
                                );
                                if let Some(ref fb) = rep.factory_baseline {
                                    println!(
                                        "Factory report, {} slides ({} media) | {} elements | {} chart scales | {:.2}s fill setting | placeholder conclusion={}",
                                        fb.slide_count,
                                        fb.embedded_media_count,
                                        fb.element_count,
                                        fb.chart_readings.len(),
                                        fb.filling_time_s,
                                        fb.blank_conclusion_slide_detected
                                    );
                                    for item in &fb.chart_readings {
                                        println!(
                                            "  Slide {} · {} scale upper label {} {}",
                                            item.slide_number, item.key, item.label, item.unit
                                        );
                                    }
                                }
                                if let Some(candidate) = rep.candidates.first() {
                                    println!(
                                        "{} | {} | No volume solve or release.",
                                        candidate.geometry_source, candidate.study_kind
                                    );
                                }
                                for c in &rep.candidates {
                                    println!(
                                        "  [{}] {:30} | {:5} tris ({:3} ms) | Clamp {:5.1}T ({}) | Tmax {:5.1}°C | Cycle {:5.1}s | budget {} shots | M02 {} -> Robot {}{}",
                                        c.candidate_id,
                                        c.runner_kind,
                                        c.mesh_triangles,
                                        c.solve_time_ms,
                                        c.peak_clamping_force_ton,
                                        c.recommended_press_ton.map_or_else(||"no listed press".to_string(),|t|format!("{t}t nominal press")),
                                        c.peak_melt_temp_c,
                                        c.estimated_cycle_time_s,
                                        c.alu_7075_expected_shots.map_or_else(|| "unknown".to_string(), |v| v.to_string()),
                                        c.m02_piece_cost_cny.map_or_else(|| "unpriced".to_string(), |v| format!("¥{v:.0}")),
                                        c.robot_tco_cny.map_or_else(|| "unpriced".to_string(), |v| format!("¥{v:.0}")),
                                        if c.recommended { "  <-- RECOMMENDED" } else { "" }
                                    );
                                }
                            }
                            Ok(())
                        }
                        Err(e) => Err(e),
                    }
                } else {
                    match solid_moldflow::run_fast_flow_candidate(
                        &resin,
                        &candidate,
                        stl_pb.as_deref(),
                        None,
                        1680.0,
                    ) {
                        Ok(c) => {
                            if json {
                                println!("{}", serde_json::to_string_pretty(&c).unwrap());
                            } else {
                                println!(
                                    "{} | {} | M02 reference costs only",
                                    c.geometry_source, c.study_kind
                                );
                                println!(
                                    "[{}] {} | {} tris in {} ms | Clamp {:.1}T ({}) | Tmax {:.1}°C | Cycle {:.1}s | Vent candidates={} | M02 {} -> Robot {}",
                                    c.candidate_id,
                                    c.name,
                                    c.mesh_triangles,
                                    c.solve_time_ms,
                                    c.peak_clamping_force_ton,
                                    c.recommended_press_ton.map_or_else(||"no listed press".to_string(),|t|format!("{t}t nominal press")),
                                    c.peak_melt_temp_c,
                                    c.estimated_cycle_time_s,
                                    c.air_trap_count,
                                    c.m02_piece_cost_cny.map_or_else(|| "unpriced".to_string(), |v| format!("¥{v:.0}")),
                                    c.robot_tco_cny.map_or_else(|| "unpriced".to_string(), |v| format!("¥{v:.0}"))
                                );
                            }
                            Ok(())
                        }
                        Err(e) => Err(e),
                    }
                }
            }
        }
        Commands::Project { action } => handle_project_cmd(&mut session, action),
        Commands::Fs { action } => handle_fs_cmd(&mut session, action),
        Commands::Print { action } => handle_print_cmd(&mut session, action),
        Commands::Assembly { action } => handle_assembly_cmd(&mut session, action),
        Commands::Dfm { batch, apply, json } => {
            if let Err(e) = session.model.set_batch_volume(batch) {
                Err(e.to_string())
            } else {
                for spec in &apply {
                    if let Some((fid, oid)) = spec.split_once('=') {
                        if let Err(e) = session.dfm_apply_decision(fid, oid) {
                            return fail(&e);
                        }
                    } else {
                        return fail(&format!("Expected finding=option, got '{}'", spec));
                    }
                }
                let report = session.model.dfm_inspect("plan_b");
                let gates = session.model.reference_checks();
                if json {
                    println!(
                        "{}",
                        serde_json::to_string_pretty(&serde_json::json!({
                            "dfm": report,
                            "gates": gates
                        }))
                        .unwrap()
                    );
                } else {
                    println!(
                        "=== DFM Inspection (N={} units) | action_required={} | passed={} | gates={}/8 ===",
                        batch,
                        report.action_required.len(),
                        report.passed.len(),
                        gates.iter().filter(|g| g.passed).count()
                    );
                }
                Ok(())
            }
        }
        Commands::Bom {
            batch,
            switch,
            apply_gate,
            json,
        } => {
            if let Err(e) = session.model.set_batch_volume(batch) {
                Err(e.to_string())
            } else {
                for spec in &switch {
                    if let Some((gid, proc_str)) = spec.split_once('=') {
                        if let Err(e) = session.switch_bom_process_str(gid, proc_str, None) {
                            return fail(&e);
                        }
                    } else {
                        return fail(&format!("Expected group=process, got '{}'", spec));
                    }
                }
                if let Some(ref g) = apply_gate {
                    if let Err(e) = session.model.apply_moldflow_gate_decision(g) {
                        return fail(&e.to_string());
                    }
                }
                let bom = session.model.compute_bom_ledger();
                if json {
                    println!("{}", serde_json::to_string_pretty(&bom).unwrap());
                } else {
                    println!(
                        "=== Hybrid BOM & TCO Ledger (N={} units) | Unit TCO: ¥{:.0} (vs 17-steel ¥{:.0}, -{:.1}%) ===",
                        bom.batch_volume, bom.unit_tco_cny, bom.baseline_steel_unit_tco_cny, bom.unit_savings_pct
                    );
                    for g in &bom.groups {
                        println!("  {} (小计 ¥{:.0})", g.title, g.subtotal_unit_cny);
                        for i in &g.items {
                            println!(
                                "    - {:36} | {:14} | 模摊 ¥{:>5.0} + 件 ¥{:>5.0} = ¥{:>5.0}",
                                i.name,
                                i.process.display_zh(),
                                i.mold_amort_per_unit_cny,
                                i.piece_cost_per_unit_cny,
                                i.unit_total_cny
                            );
                        }
                    }
                }
                Ok(())
            }
        }
        Commands::Deliver {
            out,
            batch,
            apply_gate,
            sync_urdf,
            json,
        } => {
            if let Err(e) = session.model.set_batch_volume(batch) {
                Err(e.to_string())
            } else {
                if let Some(ref g) = apply_gate {
                    if let Err(e) = session.model.apply_moldflow_gate_decision(g) {
                        return fail(&e.to_string());
                    }
                }
                match session.deliver(&out, sync_urdf.as_deref()) {
                    Ok(manifest) => {
                        if json {
                            println!("{}", serde_json::to_string_pretty(&manifest).unwrap());
                        } else {
                            println!(
                                "Adora Nano example archive · draft only · no production release"
                            );
                            println!("Directory : {}", manifest.output_dir);
                            println!(
                                "ZIP Pack  : {} (sha256={})",
                                manifest.zip_path, manifest.zip_sha256
                            );
                            println!(
                                "Unit TCO  : ¥{:.0} @ N={} units | {} tracked artifacts",
                                manifest.unit_tco_cny,
                                manifest.batch_volume,
                                manifest.files.len()
                            );
                            for f in &manifest.files {
                                println!(
                                    "  [{}] {:58} ({:>8} B) sha256={}..",
                                    f.format,
                                    f.relative_path,
                                    f.size_bytes,
                                    solid_domain::prefix(&f.sha256, 12)
                                );
                            }
                        }
                        Ok(())
                    }
                    Err(e) => Err(e),
                }
            }
        }
        Commands::State { project, template, batch, json: _ } => {
            let source = if let Some(path) = project {
                session.project_load(&path, false).map(|_| session)
            } else {
                EngineSession::from_template(&template, "", Some(batch))
            };
            source.map_err(|e| e.to_string()).and_then(|s| {
                let text = serde_json::to_string_pretty(&s.snapshot_state()).map_err(|e| e.to_string())?;
                println!("{text}");
                Ok(())
            })
        }
    };

    match res {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => fail(&e),
    }
}

fn fail(msg: &str) -> ExitCode {
    eprintln!("error: {}", msg);
    ExitCode::FAILURE
}
