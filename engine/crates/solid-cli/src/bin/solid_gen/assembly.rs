use super::assembly_args::AssemblySubcommand;
use solid_cli::EngineSession;
use std::path::PathBuf;
pub(super) fn handle_assembly_cmd(
    session: &mut EngineSession,
    action: AssemblySubcommand,
) -> Result<(), String> {
    match action {
        AssemblySubcommand::Compare {
            path,
            part_id,
            batch,
            stl_unit,
            json,
        } => {
            let study = EngineSession::compare_file(
                &path,
                part_id.as_deref(),
                batch,
                stl_unit.millimetres(),
            )?;
            if json {
                println!(
                    "{}",
                    serde_json::to_string_pretty(&study).map_err(|e| e.to_string())?
                );
            } else {
                println!(
                    "{} · {} · {} 件 · 仅试算",
                    study.display_name, study.part_id, batch
                );
                println!("当前分配 · {}", study.assigned.display_zh());
                println!("{}", study.note);
                for item in study.processes {
                    let unit = item
                        .unit_cost_cny
                        .map_or("待估".into(), |v| format!("¥{v:.2}/件"));
                    let total = item
                        .batch_cost_cny
                        .map_or(String::new(), |v| format!(" · 整批 ¥{v:.2}"));
                    let tool = item
                        .tooling_included_cny
                        .filter(|v| *v > 0.)
                        .map_or(String::new(), |v| format!(" · 已含模费 ¥{v:.2}"));
                    let delta = if item.assigned {
                        " · 已选".to_owned()
                    } else {
                        item.difference_per_piece_cny
                            .map_or(String::new(), |v| format!(" · 相对已选 {v:+.2} 元/件"))
                    };
                    println!("{}  {unit}{total}{tool}{delta}", item.process.display_zh());
                    println!(
                        "  {} · {}",
                        item.geometry_block.as_deref().unwrap_or("待复核"),
                        item.next_check
                    );
                }
            }
            Ok(())
        }
        AssemblySubcommand::Load {
            path,
            stl_unit,
            batch,
            out,
            name,
            json,
        } => {
            let out_pb = out.map(PathBuf::from);
            let loaded = session.cad_load_assembly_units(
                std::path::Path::new(&path),
                batch,
                out_pb.as_deref(),
                name.as_deref(),
                stl_unit.millimetres(),
            )?;
            if json {
                println!(
                    "{}",
                    serde_json::to_string_pretty(&loaded.assembly).unwrap()
                );
            } else {
                let a = &loaded.assembly;
                println!(
                    "=== Loaded Universal CAD Assembly '{}' ({}, N={}) ===",
                    a.assembly_name, a.source_format, a.batch_qty
                );
                if a.rollup.unpriced_part_ids.is_empty() {
                    println!(
                        "Parts: {} | Units: {} | Total Unit Cost: ¥{:.2} | Tooling: ¥{:.0}",
                        a.rollup.total_parts,
                        a.rollup.unit_count,
                        a.rollup.total_unit_cost_cny,
                        a.rollup.total_tooling_cny
                    );
                } else {
                    println!(
                        "Parts: {} | Units: {} | Total unavailable. Repair before pricing: {}",
                        a.rollup.total_parts,
                        a.rollup.unit_count,
                        a.rollup.unpriced_part_ids.join(", ")
                    );
                }
                println!("Graph: {}", loaded.assembly_json_path.display());
            }
            Ok(())
        }
        AssemblySubcommand::SliceBeads {
            stl,
            part_id,
            layer_height,
            nozzle,
            infill_pct,
            infill_pattern,
            wall_loops,
            support,
            out,
            json,
        } => {
            let out_pb = out.map(PathBuf::from);
            let rep = session.fab_slice_beads(
                part_id.as_deref(),
                Some(std::path::Path::new(&stl)),
                layer_height,
                nozzle,
                infill_pct,
                &infill_pattern,
                wall_loops,
                support,
                out_pb.as_deref(),
            )?;
            if json {
                println!("{}", serde_json::to_string_pretty(&rep).unwrap());
            } else {
                println!(
                    "=== Makepad Fab SBD1 Sliced '{}' ({} layers, {} moves) ===",
                    rep.part_id, rep.layer_count, rep.total_moves
                );
                println!(
                    "Roles    : outer={} inner={} infill={} ({}) support={} travel={} top_bottom={}",
                    rep.role_counts.outer_wall,
                    rep.role_counts.inner_wall,
                    rep.role_counts.infill,
                    rep.infill_pattern,
                    rep.role_counts.support,
                    rep.role_counts.travel,
                    rep.role_counts.top_bottom
                );
                println!(
                    "Beads    : {} ({} B, sha256={}..)",
                    rep.beads_path,
                    rep.beads_size_bytes,
                    solid_domain::prefix(&rep.beads_sha256, 12)
                );
                println!(
                    "3MF      : {} (sha256={}..)",
                    rep.gcode_3mf_path,
                    solid_domain::prefix(&rep.gcode_3mf_sha256, 12)
                );
            }
            Ok(())
        }
        AssemblySubcommand::DeliverUnits {
            path,
            batch,
            out,
            json,
        } => {
            let out_root = PathBuf::from(&out);
            session.cad_load_assembly(
                std::path::Path::new(&path),
                batch,
                Some(&out_root.join("_assembly")),
                None,
            )?;
            let rep = session.deliver_by_atomic_units(Some(&out_root.join("units")), None)?;
            if json {
                println!("{}", serde_json::to_string_pretty(&rep).unwrap());
            } else {
                println!(
                    "=== Unit-Packaged Delivery '{}' ({} units, {} files) ===",
                    rep.assembly_name, rep.total_units, rep.total_files
                );
                println!(
                    "Manifest : {} (sha256={}..)",
                    rep.manifest_path,
                    solid_domain::prefix(&rep.manifest_sha256, 12)
                );
            }
            Ok(())
        }
        AssemblySubcommand::MoldDemold {
            mesh,
            pull_axis,
            batch,
            steel,
            cavities,
            json,
        } => {
            let rep = session.mold_analyze_demold(
                Some(std::path::Path::new(&mesh)),
                None,
                pull_axis.as_deref(),
                batch,
                &steel,
                cavities,
            )?;
            if json {
                println!("{}", serde_json::to_string_pretty(&rep).unwrap());
            } else {
                println!(
                    "=== Mold Demold (axis={}, safe={:.1}%, risk={:.1}%, undercut={:.1}%, sliders={}) ===",
                    rep.pull_axis, rep.safe_draft_pct, rep.risk_draft_pct, rep.undercut_pct, rep.slider_count
                );
            }
            Ok(())
        }
        AssemblySubcommand::MoldMorph {
            mesh,
            step,
            batch,
            fillet_mm,
            draft_deg,
            wall_mm,
            commit_step,
            out,
            json,
        } => {
            let sp = step.map(PathBuf::from);
            let out_pb = out.map(PathBuf::from);
            let rep = session.mold_simulate_dfm_morph(
                Some(std::path::Path::new(&mesh)),
                None,
                sp.as_deref(),
                batch,
                fillet_mm,
                draft_deg,
                true,
                wall_mm,
                commit_step,
                out_pb.as_deref(),
            )?;
            if json {
                println!("{}", serde_json::to_string_pretty(&rep).unwrap());
            } else {
                println!(
                    "Mold geometry {}. Fillets {}, sampled rim displacement {:.3} mm, estimated tooling savings ¥{:.2}. Strength not evaluated.",
                    rep.blocked_reason.as_deref().unwrap_or("verified"), rep.fillet_edge_count,
                    rep.max_exterior_delta_mm, rep.mold_savings_cny
                );
            }
            Ok(())
        }
        AssemblySubcommand::CncAnalyze {
            mesh,
            batch,
            material,
            cutter_mm,
            enlarge_fillet_mm,
            json,
        } => {
            let rep = session.cnc_analyze_toolpath(
                Some(std::path::Path::new(&mesh)),
                None,
                batch,
                &material,
                cutter_mm,
                enlarge_fillet_mm,
            )?;
            if json {
                println!("{}", serde_json::to_string_pretty(&rep).unwrap());
            } else {
                println!(
                    "=== CNC Toolpath ({}, removal={:.1}%, 3ax setups={}, sharp_corners={}) ===",
                    rep.material, rep.removal_pct, rep.setups_3axis, rep.sharp_corner_count
                );
            }
            Ok(())
        }
        AssemblySubcommand::SlaAnalyze {
            mesh,
            batch,
            layer_mm,
            wall_mm,
            resin,
            json,
        } => {
            let rep = session.sla_analyze_orientation(
                Some(std::path::Path::new(&mesh)),
                None,
                batch,
                layer_mm,
                wall_mm,
                &resin,
            )?;
            if json {
                println!("{}", serde_json::to_string_pretty(&rep).unwrap());
            } else {
                if let Some(option) = rep.options.iter().find(|o| o.recommended) {
                    println!(
                        "=== SLA Orientation (rec={}, layers={}, unit ¥{:.2}) ===",
                        option.option_id, option.total_layers, option.unit_cost_cny
                    );
                } else {
                    println!(
                        "SLA orientation requires review. No pose cleared the suction screen."
                    );
                }
            }
            Ok(())
        }
        AssemblySubcommand::Allocate {
            assembly_json,
            batch,
            strategy,
            budget,
            min_sf,
            json,
        } => {
            let rep = session.assembly_optimize_process_mix(
                Some(std::path::Path::new(&assembly_json)),
                None,
                batch,
                &strategy,
                budget,
                min_sf,
            )?;
            if json {
                println!("{}", serde_json::to_string_pretty(&rep).unwrap());
            } else {
                println!(
                    "=== Global Allocator ('{}', N={}, strategy={}, unit ¥{:.2}, tooling ¥{:.0}, top2={:.1}%) ===",
                    rep.assembly_name, rep.batch_qty, rep.strategy, rep.total_unit_tco_cny, rep.total_tooling_cny, rep.top2_share_pct
                );
            }
            Ok(())
        }
        AssemblySubcommand::DfmDelta {
            assembly_json,
            batch,
            json,
        } => {
            let rep = session.assembly_evaluate_dfm_delta(
                None,
                Some(std::path::Path::new(&assembly_json)),
                batch,
            )?;
            if json {
                println!("{}", serde_json::to_string_pretty(&rep).unwrap());
            } else {
                println!(
                    "=== DFM Delta ('{}', N={}, cur ¥{:.2} -> pot ¥{:.2}, batch save ¥{:.0}) ===",
                    rep.assembly_name,
                    rep.batch_qty,
                    rep.current_unit_tco_cny,
                    rep.potential_after_all_dfm_unit_cny,
                    rep.pending_batch_savings_cny
                );
            }
            Ok(())
        }
        AssemblySubcommand::Materials {
            action,
            id,
            category,
            query,
            min_yield,
            max_cost,
            process,
            json,
        } => {
            let rep = session.mold_material_library(
                &action,
                id.as_deref(),
                category.as_deref(),
                query.as_deref(),
                min_yield,
                max_cost,
                process.as_deref(),
            )?;
            if json {
                println!("{}", serde_json::to_string_pretty(&rep).unwrap());
            } else {
                println!(
                    "=== Mold Material Library (action={}, returned={}/{}) ===",
                    rep.action, rep.returned_count, rep.total_catalog_count
                );
                for m in rep.materials.iter().take(12) {
                    println!(
                        "  {:18} | {:10} | E={:7.0} MPa | Sy={:5.1} MPa | shrink={:.2}%/{:.2}% | ¥{:>5.1}/kg",
                        m.material_id, m.category, m.modulus_mpa, m.yield_mpa, m.shrink_flow_pct, m.shrink_trans_pct, m.cost_cny_per_kg
                    );
                }
            }
            Ok(())
        }
        AssemblySubcommand::PackCool {
            mesh,
            material,
            batch,
            write_openfoam_case,
            out,
            json,
        } => {
            let out_pb = out.map(PathBuf::from);
            let rep = session.mold_simulate_packing_cooling(
                Some(std::path::Path::new(&mesh)),
                None,
                Some(&material),
                None,
                None,
                None,
                batch,
                write_openfoam_case,
                false,
                out_pb.as_deref(),
                Default::default(),
            )?;
            if json {
                println!("{}", serde_json::to_string_pretty(&rep).unwrap());
            } else {
                println!(
                    "=== Packing & Cooling ({}, {}) | conf {:.1}s vs straight {:.1}s (save {:.1}s / ¥{:.2}/pc) | sink {:.3}mm ===",
                    rep.part_id, rep.material_id, rep.conformal.cooling_time_s, rep.straight.cooling_time_s, rep.cycle_time_saved_s, rep.unit_cost_savings_cny, rep.max_sink_mark_mm
                );
            }
            Ok(())
        }
        AssemblySubcommand::WarpageFea {
            mesh,
            material,
            cooling,
            tolerance_mm,
            export_calculix_inp,
            out,
            json,
        } => {
            let out_pb = out.map(PathBuf::from);
            let rep = session.mold_simulate_warpage_fea(
                Some(std::path::Path::new(&mesh)),
                None,
                Some(&material),
                &cooling,
                Some(tolerance_mm),
                export_calculix_inp,
                out_pb.as_deref(),
            )?;
            if json {
                println!("{}", serde_json::to_string_pretty(&rep).unwrap());
            } else {
                println!(
                    "=== Hex8 Warpage FEA ({}, {}, {}) | {} elems ({} DOFs, {} PCG iters) | max={:.3}mm flat={:.3}mm pass={} ===",
                    rep.part_id, rep.material_id, rep.cooling_layout, rep.hex_element_count, rep.dof_count, rep.pcg_iterations, rep.max_warpage_mm, rep.flatness_error_mm, rep.pass
                );
            }
            Ok(())
        }
        AssemblySubcommand::UndercutEjector {
            mesh,
            pull_axis,
            material,
            pin_dia,
            json,
        } => {
            let rep = session.mold_verify_undercut_ejector(
                Some(std::path::Path::new(&mesh)),
                None,
                &pull_axis,
                Some(&material),
                Some(pin_dia),
            )?;
            if json {
                println!("{}", serde_json::to_string_pretty(&rep).unwrap());
            } else {
                println!(
                    "=== BVH Undercut & Ejector ({}, axis={}) | undercuts={}/{} ({} pockets) | F_demold={:.2}kN | pins={} pass={} ===",
                    rep.part_id, rep.pull_axis, rep.undercut_tri_count, rep.total_tri_count, rep.pocket_count, rep.demold_force_kn, rep.ejector_pins.len(), rep.ejection_pass
                );
            }
            Ok(())
        }
        AssemblySubcommand::ImportStep {
            path,
            deflection_mm,
            batch,
            out,
            json,
        } => {
            let out_pb = out.map(PathBuf::from);
            let rep = session.cad_import_step(
                std::path::Path::new(&path),
                deflection_mm,
                batch,
                out_pb.as_deref(),
            )?;
            if json {
                println!("{}", serde_json::to_string_pretty(&rep).unwrap());
            } else {
                println!(
                    "=== OCCT STEP Import ({} | cache_hit={} | {} ms) | {} parts | {:.2} cm³ | {:.1}×{:.1}×{:.1} mm ===",
                    rep.occt_version, rep.cache_hit, rep.solve_time_ms, rep.part_count, rep.total_volume_cm3, rep.bbox_mm[0], rep.bbox_mm[1], rep.bbox_mm[2]
                );
            }
            Ok(())
        }
        AssemblySubcommand::DfmBrep {
            input,
            part_id,
            input_sha256,
            process,
            draft_deg,
            fillet_mm,
            shell_wall_mm,
            shrinkage_pct,
            cnc_corner_r_mm,
            out,
            json,
        } => {
            let out_pb = out.map(PathBuf::from);
            let selected = solid_occt::dfm_input(
                std::path::Path::new(&input),
                part_id.as_deref(),
                input_sha256.as_deref(),
                session.assembly.as_ref(),
            )
            .map_err(|e| e.to_string())?;
            let rep = session.cad_apply_dfm_brep(
                &selected,
                &process,
                draft_deg,
                fillet_mm,
                shell_wall_mm,
                shrinkage_pct,
                cnc_corner_r_mm,
                out_pb.as_deref(),
            )?;
            if json {
                println!("{}", serde_json::to_string_pretty(&rep).unwrap());
            } else {
                println!(
                    "=== DFM B-Rep ({}, backend={}, roundtrip={}, valid={}) | vol {:.2} -> {:.2} cm³ ({:+.2}%) ===",
                    rep.process, rep.geometry_backend, rep.roundtrip_reread_ok, rep.valid_solid, rep.before_volume_cm3, rep.after_volume_cm3, rep.volume_delta_pct
                );
            }
            Ok(())
        }
        AssemblySubcommand::FeaLoad {
            mesh,
            material,
            load_n,
            load_axis,
            fixed_end,
            export_calculix_inp,
            out,
            json,
        } => {
            let out_pb = out.map(PathBuf::from);
            let rep = session.fea_analyze_load(
                Some(std::path::Path::new(&mesh)),
                None,
                Some(&material),
                load_n,
                &load_axis,
                &fixed_end,
                export_calculix_inp,
                out_pb.as_deref(),
            )?;
            if json {
                println!("{}", serde_json::to_string_pretty(&rep).unwrap());
            } else {
                println!(
                    "=== 3D Hex8 FEA ({}, {}, {:.2}N {}) | disp={:.3}mm | VM={:.2}MPa | FoS={:.2}x [{}] | mass={:.1}g ===",
                    rep.part_id, rep.material_id, rep.load_n, rep.load_axis, rep.max_disp_mm, rep.max_von_mises_mpa, rep.min_fos, rep.verdict, rep.mass_g
                );
            }
            Ok(())
        }
        AssemblySubcommand::FeaCompare {
            mesh,
            load_n,
            load_axis,
            fixed_end,
            batch,
            min_fos,
            json,
        } => {
            let rep = session.fea_compare_materials(
                Some(std::path::Path::new(&mesh)),
                None,
                None,
                load_n,
                &load_axis,
                &fixed_end,
                batch,
                min_fos,
            )?;
            if json {
                println!("{}", serde_json::to_string_pretty(&rep).unwrap());
            } else {
                println!(
                    "=== FEA Material Compare ({}, {:.2}N, N={}) | Rec: {} ({}) ===",
                    rep.part_id,
                    rep.load_n,
                    rep.batch_qty,
                    rep.recommended_material_id,
                    rep.recommended_process
                );
                for r in &rep.rows {
                    println!(
                        "  #{} {:14} ({:4}) | VM {:6.2} MPa | disp {:6.3} mm | FoS {:5.2}x [{}] | {:6.1}g | ¥{:6.2}",
                        r.rank, r.material_id, r.process, r.max_von_mises_mpa, r.max_disp_mm, r.min_fos, r.verdict, r.mass_g, r.est_unit_cost_cny
                    );
                }
            }
            Ok(())
        }
        AssemblySubcommand::ExportPack {
            assembly,
            batch,
            out,
            material,
            json,
        } => {
            let out_pb = out.map(PathBuf::from);
            let rep = session.export_process_deliverables(
                Some(std::path::Path::new(&assembly)),
                batch,
                out_pb.as_deref(),
                None,
                Some(&material),
            )?;
            if json {
                println!("{}", serde_json::to_string_pretty(&rep).unwrap());
            } else {
                println!(
                    "=== Process package '{}' (N={}, {} files, validated={}) -> {} ===",
                    rep.assembly_name,
                    rep.batch_qty,
                    rep.total_files,
                    rep.all_validated,
                    rep.out_dir
                );
            }
            Ok(())
        }
        AssemblySubcommand::DispatchPrint {
            file,
            profile,
            mode,
            endpoint,
            manifest,
            manifest_sha256,
            revision,
            json,
        } => {
            use solid_deliver::printer_dispatch::{dispatch_released, Receipt};
            let file = std::path::Path::new(&file);
            let rep=match (manifest.as_deref(),manifest_sha256.as_deref(),revision.as_deref()) {
                (Some(path),Some(sha256),Some(revision))=>dispatch_released(
                    file,&profile,&mode,endpoint.as_deref(),None,
                    Receipt{manifest:std::path::Path::new(path),sha256,revision},
                )?,
                (None,None,None) if mode.trim().eq_ignore_ascii_case("dry_run")=>
                    session.printer_dispatch_job(file,&profile,&mode,endpoint.as_deref(),None)?,
                _=>return Err("Provide --manifest, --manifest-sha256 and --revision or use --mode dry_run for a local preview".into())
            };
            if json {
                println!("{}", serde_json::to_string_pretty(&rep).unwrap());
            } else {
                println!(
                    "=== Print Dispatch {} ({}, mode={}, status={}, fits={}, {:.1}min, {:.1}g) ===",
                    rep.job_id,
                    rep.printer_profile,
                    rep.effective_mode,
                    rep.status,
                    rep.fits_build_volume,
                    rep.estimated_duration_min,
                    rep.estimated_material_g
                );
            }
            Ok(())
        }
        AssemblySubcommand::OctosOptimize {
            assembly,
            batch,
            target_cost,
            min_load_kg,
            min_fos,
            lock,
            json,
        } => {
            let rep = session.octos_optimize_design(
                Some(std::path::Path::new(&assembly)),
                batch,
                target_cost,
                min_load_kg,
                min_fos,
                &lock,
            )?;
            if json {
                println!("{}", serde_json::to_string_pretty(&rep).unwrap());
            } else {
                println!(
                    "=== Octos Optimize '{}' (N={}, rec={}) ===",
                    rep.assembly_name, rep.batch_qty, rep.recommended_plan_id
                );
                for p in &rep.plans {
                    println!(
                        "  [{}]{} ¥{:.2}/unit | capex ¥{:.0} | FoS {:.2}x | cost_ok={} fos_ok={}",
                        p.plan_id,
                        if p.recommended { " ★" } else { "" },
                        p.unit_tco_cny,
                        p.mold_capex_cny,
                        p.min_fos,
                        p.meets_cost_target,
                        p.meets_fos_target
                    );
                }
            }
            Ok(())
        }
        AssemblySubcommand::SlaSliceTiles {
            mesh,
            part_id,
            tilt_deg,
            layer_height,
            hollow,
            wall_mm,
            lattice,
            drain_holes,
            printer_arch,
            out_sld,
            json,
        } => {
            let out_pb = out_sld.map(PathBuf::from);
            let rep = session.sla_slice_tiles(
                Some(std::path::Path::new(&mesh)),
                part_id.as_deref(),
                tilt_deg,
                layer_height,
                hollow,
                wall_mm,
                lattice,
                drain_holes,
                &printer_arch,
                out_pb.as_deref(),
            )?;
            if json {
                println!("{}", serde_json::to_string_pretty(&rep).unwrap());
            } else {
                println!(
                    "=== SLA SLD1 '{}' ({}, {} slices / {} phys, {:.1}% resin saved, {} RLE rects, {} hatch vecs, islands={}, suction {}->{}, peak peel {:.2}N) ===",
                    rep.part_id,
                    rep.printer_arch,
                    rep.sliced_layer_count,
                    rep.physical_layer_count,
                    rep.resin_savings_pct,
                    rep.total_rle_rects,
                    rep.total_hatch_vectors,
                    rep.island_count,
                    rep.suction_cups_before_drain,
                    rep.suction_cups_after_drain,
                    rep.peak_peel_force_n
                );
            }
            Ok(())
        }
        AssemblySubcommand::MdoMix {
            assembly,
            initial_batch,
            scale_batch,
            scenario,
            load_kg,
            min_fos,
            surface_grade,
            json,
        } => {
            let rep = session.mdo_recommend_process_mix(
                None,
                Some(std::path::Path::new(&assembly)),
                initial_batch,
                scale_batch,
                &scenario,
                load_kg,
                min_fos,
                &surface_grade,
                None,
                &[],
            )?;
            if json {
                println!("{}", serde_json::to_string_pretty(&rep).unwrap());
            } else {
                println!("{}", rep.summary_zh);
            }
            Ok(())
        }
        AssemblySubcommand::SizeWall {
            mesh,
            scenario,
            load_n,
            target_fos,
            max_deflection_mm,
            batch,
            json,
        } => {
            let rep = session.fea_size_wall_anisotropic(
                Some(std::path::Path::new(&mesh)),
                None,
                &scenario,
                load_n,
                target_fos,
                max_deflection_mm,
                None,
                None,
                batch,
            )?;
            if json {
                println!("{}", serde_json::to_string_pretty(&rep).unwrap());
            } else {
                println!("{}", rep.summary_zh);
            }
            Ok(())
        }
        AssemblySubcommand::DatumLock { assembly, json } => {
            let rep =
                session.datum_lock_and_offset(None, Some(std::path::Path::new(&assembly)), &[])?;
            if json {
                println!("{}", serde_json::to_string_pretty(&rep).unwrap());
            } else {
                println!("{}", rep.summary_zh);
            }
            Ok(())
        }
        AssemblySubcommand::DeformedFit {
            assembly,
            auto_compensate,
            json,
        } => {
            let rep = session.assembly_verify_deformed_fit(
                None,
                Some(std::path::Path::new(&assembly)),
                auto_compensate,
            )?;
            if json {
                println!("{}", serde_json::to_string_pretty(&rep).unwrap());
            } else {
                println!("{}", rep.summary_zh);
            }
            Ok(())
        }
        AssemblySubcommand::MonteCarloYield {
            assembly,
            trials,
            seed,
            json,
        } => {
            let rep = session.assembly_monte_carlo_yield(
                None,
                Some(std::path::Path::new(&assembly)),
                trials,
                seed,
            )?;
            if json {
                println!("{}", serde_json::to_string_pretty(&rep).unwrap());
            } else {
                println!("{}", rep.summary_zh);
            }
            Ok(())
        }
        AssemblySubcommand::ContactFit {
            assembly,
            load_kg,
            frames,
            json,
        } => {
            let rep = session.assembly_simulate_contact_fit(
                None,
                Some(std::path::Path::new(&assembly)),
                load_kg,
                frames,
            )?;
            if json {
                println!("{}", serde_json::to_string_pretty(&rep).unwrap());
            } else {
                println!("{}", rep.summary_zh);
            }
            Ok(())
        }
        AssemblySubcommand::IsoDrawing {
            input,
            out_pdf,
            material,
            finish,
            batch,
            json,
        } => {
            let rep = session.drawing_export_iso_2d_pdf(
                Some(std::path::Path::new(&input)),
                None,
                Some(std::path::Path::new(&out_pdf)),
                material.as_deref(),
                finish.as_deref(),
                batch,
                None,
            )?;
            if json {
                println!("{}", serde_json::to_string_pretty(&rep).unwrap());
            } else {
                println!(
                    "=== ISO 128 2D PDF '{}' ({} bytes, {} segs, {} hatches, {} callouts) -> {} ===",
                    rep.part_id,
                    rep.pdf_size_bytes,
                    rep.vector_segment_count,
                    rep.hatch_line_count,
                    rep.callouts.len(),
                    rep.pdf_path
                );
            }
            Ok(())
        }
    }
}
