    use super::*;
    use crate::cad_loader::write_synthetic_test_assembly_stl;
    use makepad_widgets::Cx;

    #[test]
    fn studio_ui_prefs_never_overwrite_project_json() {
        let dir = std::env::temp_dir().join("solid_studio_v21_proj_guard.solidproj");
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let proj_json = dir.join("project.json");
        let original = r#"{"schema_version":"2.1","owner":"engine","sentinel":99}"#;
        std::fs::write(&proj_json, original).unwrap();

        let prefs = StudioUiPrefs {
            schema_version: "2.1".to_string(),
            active_part_id: "part_01".to_string(),
            color_mode: ColorCodeMode::Progress,
            view_mode: PeelViewMode::Peel,
            peel_factor: 0.65,
            cam_yaw: -0.5,
            cam_pitch: 0.4,
            cam_distance: 4.2,
            cam_pan: Some([-0.5, 0.25]),
            section: Some(Default::default()),
            orthographic: Some(true),
            ai_follow: true,
            left_open: true,
            right_open: true,
            batch_qty: 1000,
            printer_protocol: Some("klipper".to_string()),
            printer_host: Some("192.168.1.42".to_string()),
            printer_port: Some(7125),
            printer_serial: None,
        };
        let saved = prefs.save_to_project_dir(&dir).unwrap();
        assert!(saved.ends_with("studio_ui.json"));
        assert_eq!(std::fs::read_to_string(&proj_json).unwrap(), original);
        let reloaded = StudioUiPrefs::load_from_project_dir(&dir).unwrap();
        assert_eq!(reloaded.batch_qty, 1000);
        assert_eq!(reloaded.cam_pan, prefs.cam_pan);
        assert_eq!(reloaded.printer_host.as_deref(), Some("192.168.1.42"));
        assert_eq!(reloaded.printer_port, Some(7125));
        let mut prior: serde_json::Value = serde_json::from_slice(&std::fs::read(&saved).unwrap()).unwrap();
        prior.as_object_mut().unwrap().remove("cam_pan");
        prior.as_object_mut().unwrap().remove("section");
        prior.as_object_mut().unwrap().remove("orthographic");
        std::fs::write(&saved, prior.to_string()).unwrap();
        assert!(StudioUiPrefs::load_from_project_dir(&dir).unwrap().cam_pan.is_none());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn resolve_project_assembly_source_relocates_cross_machine_paths() {
        let base = std::env::temp_dir().join("solid_studio_v211_proj_relocate");
        let _ = std::fs::remove_dir_all(&base);

        // Local valid URDF discovered on the current machine
        let local_pkg = base.join("local_assets/rover_pkg");
        std::fs::create_dir_all(local_pkg.join("meshes")).unwrap();
        write_synthetic_test_assembly_stl(&local_pkg.join("meshes/chassis.stl")).unwrap();
        let local_urdf = local_pkg.join("rover_unit.urdf");
        std::fs::write(
            &local_urdf,
            r#"<robot name="rover"><link name="chassis"><visual><geometry><mesh filename="meshes/chassis.stl"/></geometry></visual></link></robot>"#,
        )
        .unwrap();

        // Project created on another Mac with nested `urdf.path` + decoy `step_files.path` + orphan 01_brief URDF
        let proj_dir = base.join("Demo_Unit.solidproj");
        std::fs::create_dir_all(proj_dir.join("01_brief")).unwrap();
        let orig_project_json = r#"{
  "name": "Demo_Unit",
  "studio_state": {
    "brief": {
      "ingest_report": {
        "urdf": {
          "path": "/Users/other_machine/solidworks/refs/rover_pkg/rover_unit.urdf",
          "link_count": 1
        },
        "step_files": [
          { "path": "/Users/other_machine/solidworks/refs/decoy.stp" }
        ]
      }
    }
  }
}"#;
        std::fs::write(proj_dir.join("project.json"), orig_project_json).unwrap();
        std::fs::write(
            proj_dir.join("01_brief/rover_unit.urdf"),
            r#"<robot name="rover"><link name="chassis"><visual><geometry><mesh filename="meshes/chassis.stl"/></geometry></visual></link></robot>"#,
        )
        .unwrap();

        let hint = find_project_source_hint(&proj_dir).expect("must extract nested urdf.path");
        assert!(
            hint.ends_with("rover_unit.urdf"),
            "must extract urdf.path, not step_files.path: {}",
            hint.display()
        );

        let resolved = resolve_project_assembly_source(
            &proj_dir,
            Some(&hint),
            std::slice::from_ref(&local_urdf),
        )
        .expect("must relocate cross-machine URDF to local valid URDF");
        assert_eq!(resolved, local_urdf);

        let mut st = StudioState::new();
        st.discovered_cad_files = vec![local_urdf.clone()];
        st.open_project_dir(&proj_dir).expect("open cross-machine project cleanly");
        assert_eq!(st.screen, ScreenMode::Workspace);
        assert_eq!(st.graph.as_ref().unwrap().parts.len(), 1);
        assert_eq!(
            std::fs::read_to_string(proj_dir.join("project.json")).unwrap(),
            orig_project_json,
            "opening a project must NEVER modify project.json"
        );
        // Opening is read-only until a view is explicitly saved.
        assert!(!proj_dir.join("studio_ui.json").exists());
        st.save_ui_prefs_only();
        assert!(proj_dir.join("studio_ui.json").is_file());

        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn v21_all_4_stages_tco_curves_and_4_process_simulators_stay_under_50ms_ui() {
        let tmp = std::env::temp_dir().join("universal_v21_bench_gimbal.stl");
        write_synthetic_test_assembly_stl(&tmp).unwrap();

        let mut st = StudioState::new();
        st.load_cad_path(&tmp).expect("load synthetic STL");
        assert_eq!(st.top_stage, TopStage::Import);
        assert_eq!(st.graph.as_ref().unwrap().parts.len(), 3);

        // Timed UI responsiveness across ALL v2.1 stages & 4 process simulators (< 50 ms!)
        let t0 = Cx::monotonic_now();
        st.enter_allocate_stage();
        st.set_global_batch(1000);
        assert_eq!(st.batch_qty, 1000);
        assert!(st.tco_cache.points.iter().any(|p|p.qty==1000));
        assert!(st.tco_cache.steel_beats_alu_qty == 0 || st.tco_cache.steel_beats_alu_qty > 50);
        st.apply_global_strategy(GlobalStrategy::ZeroMold);
        st.apply_global_strategy(GlobalStrategy::HybridOptimal);

        st.enter_adapt_process(AdaptProcess::Fdm, None);
        st.enter_adapt_process(AdaptProcess::Mold, None);
        st.mold.sub_mode = MoldSubMode::DfmMorph;
        st.enter_adapt_process(AdaptProcess::Cnc, None);
        st.enter_adapt_process(AdaptProcess::Sla, None);
        st.enter_ship_stage();
        let ui_ms = (Cx::monotonic_now() - t0) * 1000.0;
        assert!(ui_ms < 50.0, "v2.1 full stage tour took {ui_ms:.2} ms (must be < 50 ms)");

        // Compound Octos commands drive batch, 5-axis CNC, Mold DFM Morph, and Peel + Progress
        st.run_ai_prompt("拉到 1,000 台重算工艺");
        assert!(st.proposal_text().is_some());
        st.resolve_prompt(true);
        assert_eq!(st.top_stage, TopStage::Allocate);
        assert_eq!(st.batch_qty, 1000);

        st.run_ai_prompt("演示五轴 CNC 切削");
        assert_eq!(st.top_stage, TopStage::Adapt);
        assert_eq!(st.adapt_process, AdaptProcess::Cnc);

        st.run_ai_prompt("演练注塑改模仿真倒圆角");
        assert_eq!(st.adapt_process, AdaptProcess::Mold);
        assert_eq!(st.mold.sub_mode, MoldSubMode::DfmMorph);

        st.run_ai_prompt("动感掀开 75% 并按进展染色");
        assert_eq!(st.top_stage, TopStage::Import);
        assert!((st.graph.as_ref().unwrap().peel_factor - 0.75).abs() < 0.01);
        assert_eq!(st.graph.as_ref().unwrap().color_mode, ColorCodeMode::Progress);

        st.wait_for_pending_fab_jobs();
        assert!(st.last_delivery.is_none() && !st.exporting_in_progress, "navigation must not export");
        let _ = std::fs::remove_file(&tmp);
    }

    #[test]
    fn adapt_process_tabs_preserve_exact_selected_part_across_all_4_processes() {
        let tmp = std::env::temp_dir().join("universal_v213_part_lock.stl");
        write_synthetic_test_assembly_stl(&tmp).unwrap();

        let mut st = StudioState::new();
        st.load_cad_path(&tmp).expect("load 3-part synthetic assembly");
        // Explicitly pick the 2nd part (internal bracket, NOT the main cover)
        let target_pid = st.graph.as_ref().unwrap().parts[1].part_id.clone();
        st.select_part(&target_pid);
        assert_eq!(st.selected_part_id, target_pid);

        // Switching across ALL 4 process tabs with explicit_part_id = None MUST stay on target_pid!
        st.enter_adapt_process(AdaptProcess::Fdm, None);
        assert_eq!(st.selected_part_id, target_pid);
        assert_eq!(st.adapt_process, AdaptProcess::Fdm);

        st.enter_adapt_process(AdaptProcess::Mold, None);
        assert_eq!(st.selected_part_id, target_pid);
        assert_eq!(st.adapt_process, AdaptProcess::Mold);

        st.enter_adapt_process(AdaptProcess::Cnc, None);
        assert_eq!(st.selected_part_id, target_pid);
        assert_eq!(st.adapt_process, AdaptProcess::Cnc);

        st.enter_adapt_process(AdaptProcess::Sla, None);
        assert_eq!(st.selected_part_id, target_pid);
        assert_eq!(st.adapt_process, AdaptProcess::Sla);

        // Switching SLA printer architecture between Bottom-Up MSLA and Top-Down Laser MUST keep target_pid!
        st.set_sla_printer_arch(SlaPrinterArch::TopDownLaser);
        assert_eq!(st.sla.printer_arch, SlaPrinterArch::TopDownLaser);
        assert_eq!(st.selected_part_id, target_pid);
        st.set_sla_printer_arch(SlaPrinterArch::BottomUpMsla);
        assert_eq!(st.sla.printer_arch, SlaPrinterArch::BottomUpMsla);
        assert_eq!(st.selected_part_id, target_pid);

        // Octos process commands must ALSO keep the user's selected part!
        st.run_ai_prompt("演练注塑倒模");
        assert_eq!(st.selected_part_id, target_pid);
        st.run_ai_prompt("演示五轴 CNC 切削");
        assert_eq!(st.selected_part_id, target_pid);
        st.run_ai_prompt("切到工业激光 SLA");
        assert!(st.proposal_text().is_some());
        st.resolve_prompt(true);
        assert_eq!(st.selected_part_id, target_pid);
        assert_eq!(st.sla.printer_arch, SlaPrinterArch::TopDownLaser);

        let _ = std::fs::remove_file(&tmp);
    }

    #[test]
    fn resin_catalog_has_50_distinct_engineering_polymers_with_aliases() {
        use crate::model::find_resin_by_id;
        let cat = resin_catalog_50();
        assert_eq!(cat.len(), 50, "must ship exactly 50 real engineering polymers");
        let mut ids = std::collections::HashSet::new();
        for m in cat {
            assert!(ids.insert(m.id), "duplicate resin material id: {}", m.id);
            assert!(m.shrink_flow_pct > 0.0 && m.shrink_trans_pct >= m.shrink_flow_pct);
            assert!(m.k_w_mk > 0.05 && m.modulus_mpa > 1.0 && m.eject_yield_mpa > 1.0);
            assert!(m.cost_cny_per_kg > 1.0 && m.density_g_cm3 > 0.5);
        }
        assert_eq!(find_resin_by_id("pc_abs_pc345k").id, "pc_abs");
        assert_eq!(find_resin_by_id("ABS").id, "abs_pa757");
        assert_eq!(find_resin_by_id("PA66+GF30").id, "pa66_gf30");
        assert_eq!(find_resin_by_id("pom").id, "pom_500p");
        assert_eq!(find_resin_by_id("PEEK").id, "peek_450g");
    }

    #[test]
    fn mold_budget_tracks_tooling_material_and_cavities_before_a_gate_is_selected() {
        let tmp = std::env::temp_dir().join("universal_v22_cooling_warpage.stl");
        write_synthetic_test_assembly_stl(&tmp).unwrap();

        let mut st = StudioState::new();
        st.load_cad_path(&tmp).expect("load synthetic STL");
        st.enter_adapt_process(AdaptProcess::Mold, None);
        st.set_mold_sub_mode(MoldSubMode::CoolingWarpage);
        let part = st.active_part().unwrap().clone();

        let rates=|s:&StudioState|s.mold_variant_quote(s.active_part().unwrap(),MoldVariant::WithSliders);
        let (before,tool)=rates(&st);
        st.set_mold_cooling_type(CoolingChannelKind::StraightDrilled);
        let (piece,straight)=rates(&st);
        assert!(piece<before && straight<tool);
        st.mold.steel=crate::model::MoldSteel::P20;
        st.refresh_tco();
        assert!(rates(&st).1>straight);
        st.select_mold_method(MoldVariant::Lifter);
        let p=st.active_part().unwrap();
        let combined=st.active_unit_for_selected_part().is_some_and(|u|u.locked_indivisible && u.part_ids.len()>1);
        assert_eq!(st.mold_variant_quote(p,MoldVariant::Lifter),p.price_at(ProcessKind::Mold,st.batch_qty as f64,combined));
        let resin=st.mold.budget_piece(&part);
        st.set_mold_material("pa66_gf30");
        assert_ne!(resin,st.mold.budget_piece(&part));
        let one=st.mold.budget_piece(&part);
        st.mold.cavities=2;
        st.refresh_tco();
        assert!(st.mold.budget_piece(&part)<one);
        assert!(st.cooling_report().is_none());

        // Octos NL command switches CoolingWarpage + material seamlessly
        st.run_ai_prompt("切直钻水路并换 POM 对比冷却翘曲");
        assert!(st.proposal_text().is_some());
        st.resolve_prompt(true);
        assert_eq!(st.mold.sub_mode, MoldSubMode::CoolingWarpage);
        assert_eq!(st.mold.cooling_type, CoolingChannelKind::StraightDrilled);
        assert_eq!(st.mold.material_id, "pom_500p");

        let _ = std::fs::remove_file(&tmp);
    }

    #[test]
    fn import_part_list_filter_and_pagination_handles_131_parts_cleanly() {
        let mut st = StudioState::new();
        let mut g = AssemblyGraph {
            assembly_name: "large_131_bot".to_string(),
            batch_qty: 200,
            ..Default::default()
        };
        let mut unit_a_ids = Vec::new();
        for i in 0..131usize {
            let pid = format!("part_{i:03}");
            let uid = if i < 90 { "unit_shell" } else { "unit_joint" };
            if uid == "unit_shell" {
                unit_a_ids.push(pid.clone());
            }
            g.parts.push(PartNode {
                fill_quote:None,
                part_id: pid.clone(),
                display_name: if i % 10 == 0 {
                    format!("servo_bracket_{i:03}")
                } else {
                    format!("structural_link_{i:03}")
                },
                unit_id: uid.to_string(),
                assigned_process: ProcessKind::Fdm,
                ..Default::default()
            });
        }
        g.units.push(ManufacturingUnit {
            unit_id: "unit_shell".to_string(),
            display_name: "外壳组".to_string(),
            part_ids: unit_a_ids,
            total_count: 90,
            ..Default::default()
        });
        st.graph = Some(g);
        st.expanded_unit_id = "unit_shell".to_string();

        // Unit-scoped browse shows all 90 parts across 12 pages of 8 rows
        assert_eq!(st.filtered_import_parts().len(), 90);
        st.step_part_page(1, 8);
        assert_eq!(st.part_page, 1);
        st.step_part_page(50, 8);
        assert_eq!(st.part_page, 11); // 90 / 8 = 11.25 -> last page index 11 (rows 88..90)

        // Toggle scope to full assembly: all 131 parts accessible across 17 pages (0..=16)
        st.toggle_part_scope();
        assert_eq!(st.part_page, 0);
        assert_eq!(st.filtered_import_parts().len(), 131);
        st.step_part_page(99, 8);
        assert_eq!(st.part_page, 16); // 16 * 8 = 128..131

        // Substring filter searches across all 131 parts immediately and resets page to 0
        st.set_part_filter_query("servo_bracket");
        assert_eq!(st.part_page, 0);
        assert_eq!(st.filtered_import_parts().len(), 14); // 0, 10, 20, ..., 130
    }

    #[test]
    fn structural_fea_detects_plastic_fracture_and_cnc_upgrade_passes_fos() {
        let tmp=std::env::temp_dir().join(format!("cantilever-test-{}.stl",std::process::id()));
        let mut mesh=vec![];
        solid_moldflow::bvh_undercut::append_box_tris(&mut mesh,[0.;3],[80.,14.,4.]);
        let triangles=mesh.iter().map(|t|t.map(|p|p.map(|c|c as f32))).collect::<Vec<_>>();
        crate::cad_loader::write_checked_stl(&tmp,&triangles).unwrap();
        let mut st = StudioState::new();
        st.load_cad_path(&tmp).unwrap();
        st.fdm_filament=FdmFilament::PlaPlus;
        let b=solid_moldflow::mechanics::Case{fdm_orientation_deg:90,..Default::default()};
        st.engineering.boundaries.insert(st.selected_part_id.clone(),b);
        if let Some(g) = &mut st.graph {
            for p in &mut g.parts {
                if !p.metrics.is_tiny_hardware {
                    p.assigned_process = ProcessKind::Fdm;
                }
            }
        }
        st.set_fea_load_kg(1.0);
        assert_eq!(
            st.graph.as_ref().unwrap().color_mode,
            ColorCodeMode::StressHeatmap
        );
        wait_for(&mut st, |s| !s.engineering_pending("fea_analyze_load"));
        assert!(st.fea_cache.complete,"{} {}",st.fea_cache.note,st.engineering_error());
        let loaded=st.fea_cache.weakest_fos;
        assert!(loaded<1.5 && st.fea_cache.risk_count==1);
        st.set_fea_load_kg(0.5);
        wait_for(&mut st, |s| !s.engineering_pending("fea_analyze_load"));
        assert!(st.fea_cache.complete,"{}",st.engineering_error());
        assert!((st.fea_cache.weakest_fos-2.*loaded).abs()<0.001);
        let before=st.engineering_fingerprint();
        // This case sits above the old 1.8 threshold and below the 2.5 design target.
        let fos_before = st.fea_cache.weakest_fos;
        assert!(
            st.fea_cache.risk_count == 1 && fos_before>1.8 && fos_before<st.advisor_goal.target_safety,
            "FDM beam must fail the selected threshold (got FoS={fos_before:.2}, risk={})",
            st.fea_cache.risk_count
        );

        // 1-click CNC 6061-T6 aluminum strengthening MUST lift FoS >= 2.0 & clear all fracture risk!
        let upgraded = st.strengthen_risky_parts_to_cnc();
        assert!(upgraded >= 1);
        assert!(!st.fea_cache.complete);
        wait_for(&mut st, |s| !s.engineering_pending("fea_analyze_load"));
        assert!(
            st.fea_cache.weakest_fos >= st.advisor_goal.target_safety && st.fea_cache.all_safe,
            "after 6061-T6 CNC upgrade, all parts must pass FoS >= 2.0 (got {:.2}, risk={})",
            st.fea_cache.weakest_fos,
            st.fea_cache.risk_count
        );

        assert!(st.undo_engineering_change());
        assert_eq!(st.engineering_fingerprint(),before);
        wait_for(&mut st,|s|s.fea_cache.complete);
        assert_eq!(st.fea_cache.weakest_fos,fos_before);

        // Octos NL FEA command switches StressHeatmap and updates load
        st.run_ai_prompt("查看 2.0 kg 末端负载受力热图");
        assert!(st.proposal_text().is_some());
        st.resolve_prompt(true);
        assert!((st.fea_load_kg - 2.0).abs() < 0.05);

        let _ = std::fs::remove_file(&tmp);
    }

    #[test]
    fn v24_chat_history_persists_without_touching_project_json() {
        let dir = std::env::temp_dir().join("universal_v24_chat_proj.solidproj");
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let orig_pj = "{\"schema_version\":\"1.0\",\"display_name\":\"ImmutableProj\"}\n";
        std::fs::write(dir.join("project.json"), orig_pj).unwrap();

        let mut st = StudioState::new();
        st.active_project_dir = Some(dir.clone());
        st.chat.clear();
        st.push_chat(true, "把 200 台成本压到 1 万以内".to_string());
        st.push_chat(false, "已生成 3 套降本强化方案".to_string());

        // Reload chat history into a fresh state
        let mut st2 = StudioState::new();
        st2.load_chat_history_from_project(&dir);
        assert_eq!(st2.chat.len(), 2);
        assert!(st2.chat[0].from_user);
        assert!(st2.chat[0].text.contains("200 台"));
        assert!(!st2.chat[1].from_user);
        assert!(st2.chat[1].text.contains("3 套"));

        // project.json MUST remain 100% byte-identical!
        let after_pj = std::fs::read_to_string(dir.join("project.json")).unwrap();
        assert_eq!(after_pj, orig_pj);

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn v24_autonomous_optimizer_generates_3_plans_and_applies_live_tco_and_fos() {
        let tmp = std::env::temp_dir().join("universal_v24_opt_gimbal.stl");
        write_synthetic_test_assembly_stl(&tmp).unwrap();

        let mut st = StudioState::new();
        st.load_cad_path(&tmp).expect("load synthetic assembly");
        if let Some(g) = &mut st.graph {
            for p in &mut g.parts {
                if !p.metrics.is_tiny_hardware {
                    p.assigned_process = ProcessKind::Fdm;
                }
            }
        }
        st.set_fea_load_kg(1.0);
        wait_for(&mut st, |s| !s.engineering_pending("fea_analyze_load"));
        assert!(st.fea_cache.complete,"{} {}",st.fea_cache.note,st.engineering_error());
        let fos_before = st.fea_cache.weakest_fos;
        assert!(fos_before>st.advisor_goal.target_safety && st.fea_cache.all_safe,"The thick control must pass without reinforcement");

        st.run_ai_prompt("把 200 台成本压到 1 万以内且保证 1kg 不断裂");
        let before=st.engineering_fingerprint();
        wait_for(&mut st,|s|!s.engineering_pending("octos_optimize_design"));
        assert_eq!(st.engineering_fingerprint(),before);
        let res = st
            .optimizer_result
            .as_ref()
            .unwrap_or_else(||panic!("{}",st.status_toast));
        assert_eq!(res.plans.len(),3);
        let idx=res.plans.iter().position(|p|p.recommended).expect("must have a feasible plan");
        let plan=res.plans[idx].clone();
        assert!(plan.meets_cost_target && plan.meets_fos_target);
        st.review_optimizer_plan(idx);
        assert_eq!(st.engineering_fingerprint(),before);
        assert!(st.apply_optimizer_plan(idx));
        assert_eq!(st.optimizer_result.as_ref().unwrap().applied_idx, Some(idx));
        assert_eq!(st.fea_cache.weakest_fos,plan.min_fos);
        assert_eq!(st.tco_cache.active_unit_tco_cny,plan.unit_tco_cny);
        assert!(st.undo_engineering_change());
        assert_eq!(st.engineering_fingerprint(),before);

        let _ = std::fs::remove_file(&tmp);
    }

    #[test]
    fn v24_adapt_scope_toggle_and_ship_manifest_and_printer_queue() {
        let tmp = std::env::temp_dir().join("universal_v24_ship_gimbal.stl");
        write_synthetic_test_assembly_stl(&tmp).unwrap();
        let out_dir = std::env::temp_dir().join("universal_v24_ship_out");
        let _ = std::fs::remove_dir_all(&out_dir);

        let mut st = StudioState::new();
        st.load_cad_path(&tmp).expect("load synthetic assembly");

        // SinglePart <-> IndivisibleUnit scope toggle preserves selected part
        let sel_before = st.selected_part_id.clone();
        assert_eq!(st.adapt_scope, AdaptScopeMode::SinglePart);
        st.set_adapt_scope(AdaptScopeMode::IndivisibleUnit);
        assert_eq!(st.adapt_scope, AdaptScopeMode::IndivisibleUnit);
        assert_eq!(st.selected_part_id, sel_before);
        assert!(!st.active_unit_parts().is_empty());
        st.set_adapt_scope(AdaptScopeMode::SinglePart);
        assert_eq!(st.adapt_scope, AdaptScopeMode::SinglePart);

        // Early dispatch is forbidden. A returned draft must contain exactly
        // the assigned processes, a complete index, and no simulated CNC code.
        assert!(st.dispatch_to_printer_queue().is_err());
        st.export_atomic_units();
        wait_for(&mut st,|s|!s.exporting_in_progress);
        let summary=st.last_delivery.as_ref().unwrap_or_else(||panic!("{}",st.status_toast));
        assert!(!summary.all_validated);
        assert!(summary.cnc_nc_path.is_none());
        assert!(summary.manifest_path.is_file());
        let bom=std::fs::read(summary.bom_csv_path.as_ref().expect("BOM")).unwrap();
        assert!(bom.starts_with(&[239,187,191]));
        let m:serde_json::Value=serde_json::from_slice(&std::fs::read(&summary.manifest_path).unwrap()).unwrap();
        assert_eq!(m["release_gates"].as_array().unwrap().len(),8);
        assert_eq!(m["part_processes"].as_object().unwrap().len(),st.graph.as_ref().unwrap().parts.len());
        assert_eq!(m["revision"],st.engineering_fingerprint());
        assert!(m["files"].as_array().unwrap().iter().all(|f|
            !f["relative_path"].as_str().unwrap().ends_with(".nc")));
        assert!(!st.can_release_production_pack().0);
        st.set_printer_profile(PrinterProfile::FormlabsForm4);
        assert!(st.dispatch_to_printer_queue().is_err());
        assert_eq!(st.printer_job.status,"rejected");
        assert!(!st.printer_job.active);
        // A reply for 1,000 must not publish after the user selects 5,000.
        st.set_global_batch(1000);
        st.export_atomic_units();
        st.set_global_batch(5000);
        wait_for(&mut st,|s|!s.exporting_in_progress);
        assert!(st.last_delivery.is_none());
        assert!(st.exported_fingerprint.is_empty());
        assert!(!st.can_release_production_pack().0);

        let _ = std::fs::remove_file(&tmp);
        let _ = std::fs::remove_dir_all(&out_dir);
    }

    #[test]
    fn switching_any_process_or_submode_stops_all_playback() {
        let tmp = std::env::temp_dir().join("universal_v26_stop_anim.stl");
        write_synthetic_test_assembly_stl(&tmp).unwrap();

        let mut st = StudioState::new();
        st.load_cad_path(&tmp).expect("load synthetic assembly");
        st.enter_adapt_process(AdaptProcess::Mold, None);
        st.mold.playing = true;
        assert!(st.is_any_sim_playing());

        // Switching sub-mode stops animation immediately
        st.set_mold_sub_mode(MoldSubMode::CoolingWarpage);
        assert!(!st.is_any_sim_playing());

        // Switching process stops animation immediately
        st.mold.playing = true;
        st.enter_adapt_process(AdaptProcess::Cnc, None);
        assert!(!st.is_any_sim_playing());

        // Switching to SLA & toggling printer arch or variant or scope stops animation immediately
        st.cnc.playing = true;
        st.enter_adapt_process(AdaptProcess::Sla, None);
        assert!(!st.is_any_sim_playing());
        st.sla.playing = true;
        st.sla.sla_move_playing = true;
        st.set_sla_printer_arch(SlaPrinterArch::TopDownLaser);
        assert!(!st.is_any_sim_playing());
        st.sla.playing = true;
        st.set_sla_variant(SlaVariant::Flat0Solid);
        assert!(!st.is_any_sim_playing());
        st.sla.playing = true;
        st.set_adapt_scope(AdaptScopeMode::IndivisibleUnit);
        assert!(!st.is_any_sim_playing());
        st.move_playing = true;
        st.enter_import_stage();
        assert!(!st.is_any_sim_playing());

        let _ = std::fs::remove_file(&tmp);
    }

    #[test]
    fn fdm_pure_3_variant_switching_preserves_selected_part_and_stops_anim() {
        let tmp = std::env::temp_dir().join("universal_v26_fdm_variants.stl");
        write_synthetic_test_assembly_stl(&tmp).unwrap();

        let mut st = StudioState::new();
        st.load_cad_path(&tmp).expect("load synthetic assembly");
        let target_pid = st.selected_part_id.clone();
        st.enter_adapt_process(AdaptProcess::Fdm, Some(&target_pid));
        st.move_playing = true;

        st.select_fdm_variant(FdmVariant::FastDraftPla);
        assert!(!st.is_any_sim_playing());
        assert_eq!(st.selected_part_id, target_pid);
        assert_eq!(st.fdm_variant, FdmVariant::FastDraftPla);
        assert_eq!(st.slice_params.infill_pattern, "grid");
        assert!((st.slice_params.infill_pct - 15.0).abs() < 0.1);

        st.move_playing = true;
        st.select_fdm_variant(FdmVariant::FineDetail);
        assert!(!st.is_any_sim_playing());
        assert_eq!(st.selected_part_id, target_pid);
        assert_eq!(st.fdm_variant, FdmVariant::FineDetail);
        assert_eq!(st.slice_params.infill_pattern, "gyroid");

        st.move_playing = true;
        st.set_fdm_nozzle(0.60);
        assert!(!st.is_any_sim_playing());
        assert!((st.slice_params.nozzle_mm - 0.60).abs() < 0.01);

        let _ = std::fs::remove_file(&tmp);
    }

    #[test]
    fn adapt_unit_stepper_cycles_all_parts_and_stops_playback() {
        let tmp = std::env::temp_dir().join("universal_v262_unit_stepper.stl");
        write_synthetic_test_assembly_stl(&tmp).unwrap();

        let mut st = StudioState::new();
        st.load_cad_path(&tmp).expect("load synthetic assembly");
        // Put multiple parts into the first unit so stepper cycles across >= 2 parts cleanly!
        let all_ids: Vec<String> = {
            let g = st.graph.as_mut().unwrap();
            let uid = g.units[0].unit_id.clone();
            let pids: Vec<String> = g.parts.iter().map(|p| p.part_id.clone()).collect();
            for p in &mut g.parts {
                p.unit_id = uid.clone();
            }
            g.units[0].part_ids = pids.clone();
            pids
        };
        assert!(all_ids.len() >= 2);
        st.enter_adapt_process(AdaptProcess::Sla, Some(&all_ids[0]));
        assert_eq!(st.adapt_unit_part_position(), (1, all_ids.len()));

        // Start playback -> stepping ▶ MUST stop playback and advance to part 2
        st.sla.playing = true;
        st.sla.sla_move_playing = true;
        st.step_adapt_unit_part(1);
        assert!(!st.is_any_sim_playing());
        assert_eq!(st.selected_part_id, all_ids[1]);
        assert_eq!(st.adapt_unit_part_position(), (2, all_ids.len()));

        // Stepping ◀ wraps back to part 1 cleanly
        st.sla.playing = true;
        st.step_adapt_unit_part(-1);
        assert!(!st.is_any_sim_playing());
        assert_eq!(st.selected_part_id, all_ids[0]);
        assert_eq!(st.adapt_unit_part_position(), (1, all_ids.len()));

        let _ = std::fs::remove_file(&tmp);
    }

    #[test]
    fn unit_group_double_click_switches_to_single_part_for_clicked_component() {
        let tmp = std::env::temp_dir().join("universal_v262_group_dblclick.stl");
        write_synthetic_test_assembly_stl(&tmp).unwrap();

        let mut st = StudioState::new();
        st.load_cad_path(&tmp).expect("load synthetic assembly");
        let p0 = st.graph.as_ref().unwrap().parts[0].part_id.clone();
        let p1 = st.graph.as_ref().unwrap().parts[1].part_id.clone();

        st.enter_adapt_process(AdaptProcess::Cnc, Some(&p0));
        st.set_adapt_scope(AdaptScopeMode::IndivisibleUnit);
        assert_eq!(st.adapt_scope, AdaptScopeMode::IndivisibleUnit);

        // Single-click on another component on the plate focuses it while staying in IndivisibleUnit!
        st.cnc.playing = true;
        st.select_part_in_adapt(&p1);
        assert!(!st.is_any_sim_playing());
        assert_eq!(st.selected_part_id, p1);
        assert_eq!(st.adapt_scope, AdaptScopeMode::IndivisibleUnit);

        // Double-click (or `精调此件 →`) drills straight into SinglePart for that exact component & active process!
        st.cnc.playing = true;
        st.drill_into_single_part_from_group(&p1);
        assert!(!st.is_any_sim_playing());
        assert_eq!(st.adapt_scope, AdaptScopeMode::SinglePart);
        assert_eq!(st.adapt_process, AdaptProcess::Cnc);
        assert_eq!(st.selected_part_id, p1);

        let _ = std::fs::remove_file(&tmp);
    }

    #[test]
    fn p1_16_negation_safe_parser_never_triggers_print_on_negated_prompt() {
        let tmp = std::env::temp_dir().join("solid_studio_p116_negation.stl");
        write_synthetic_test_assembly_stl(&tmp).unwrap();
        let mut st = StudioState::new();
        st.load_cad_path(&tmp).expect("load synthetic assembly");
        let orig_profile = st.printer_profile;

        for prompt in [
            "不要开始打印",
            "别打印了，先检查壁厚",
            "下发打印吗？",
            "don't start printing yet",
            "cancel print queue",
        ] {
            assert!(is_negated_or_question_prompt(&prompt.to_ascii_lowercase()));
            st.run_ai_prompt(prompt);
            assert!(
                !st.printer_job.active,
                "negated/question prompt `{prompt}` MUST NEVER start a printer job!"
            );
            assert_eq!(st.printer_job.queue_depth, 0);
            assert_eq!(st.printer_profile, orig_profile);
        }

        let _ = std::fs::remove_file(&tmp);
    }

    pub(super) fn wait_for(st: &mut StudioState, ready: impl Fn(&StudioState) -> bool) {
        // A cold JIT launch can take longer than a normal tool call. Use the
        // desktop harness limit for engine startup and file transactions.
        use std::time::{Duration, Instant};
        let cold = st.octos_bridge.starting() || st.workspace.loading;
        let budget = if cold || st.exporting_in_progress || st.saving() { 120 } else { 30 };
        let deadline = Instant::now() + Duration::from_secs(budget);
        while Instant::now() < deadline {
            st.poll_live_bridges();
            if ready(st) { return; }
            std::thread::sleep(Duration::from_millis(10));
        }
        panic!("engine timeout after {budget}s (starting={}, loading={}, saving={}, exporting={}): {}, {} / {}",
            st.octos_bridge.starting(), st.workspace.loading, st.saving(), st.exporting_in_progress,
            st.status_toast, st.last_save_error, st.workspace.engine_error);
    }

    #[test]
    fn advisor_budget_and_exclusion_use_real_engine_and_block_infeasible_changes(){
        let tmp=std::env::temp_dir().join("advice.stl");
        write_synthetic_test_assembly_stl(&tmp).unwrap();
        let mut st=StudioState::new();
        st.load_cad_path(&tmp).unwrap();
        st.set_global_batch(200);
        st.set_constraints("0.01","5000").unwrap();
        let before=st.engineering_fingerprint();
        st.request_advisor_mix();
        wait_for(&mut st,|s|!s.engineering_pending("mdo_recommend_process_mix"));
        assert_eq!(before,st.engineering_fingerprint());
        let error=st.allocation_issue().unwrap().to_owned();
        assert!(error.contains("预算"),"{}",st.status_toast);
        assert!(st.analysis_issue(&[engineering::WALL]).is_none());
        st.enter_allocate_stage();
        st.request_stress();
        wait_for(&mut st,|s|!s.engineering_pending(engineering::STRESS));
        assert_eq!(st.allocation_issue(),Some(error.as_str()));
        st.set_constraints("100000","3000").unwrap();
        assert!(st.allocation_issue().is_none());
        let id=st.small_part_id().unwrap();
        st.select_part(&id);
        st.toggle_exclusion();
        let basis=st.engineering_fingerprint();
        st.request_advisor_mix();
        wait_for(&mut st,|s|!s.engineering_pending("mdo_recommend_process_mix"));
        let r=st.current_report("mdo_recommend_process_mix").unwrap_or_else(||panic!("{}",st.status_toast));
        assert_eq!(r["initial_batch"],200);
        assert_eq!(r["scale_batch"],3000);
        assert_eq!(r["locked_part_count"],1);
        assert_eq!(r["feasible"],true);
        let frontier=r["frontier"].as_array().unwrap();
        assert!(!frontier.is_empty());
        assert!(frontier.windows(2).all(|w|w[0][0].as_f64()<w[1][0].as_f64() && w[0][1].as_f64()<w[1][1].as_f64()));
        let frontier_len=frontier.len();
        let other_len=r["stiffness_frontier"].as_array().unwrap().len();
        let points=st.trade_plot();
        assert_eq!(points.axis,TradeAxis::Score);
        assert_eq!(points.selected,Some(frontier_len-1));
        assert!(st.plan_preview().is_some());
        assert_eq!(st.engineering_fingerprint(),basis);
        assert!(other_len>0);
        for (axis,n) in [(TradeAxis::Displacement,other_len),(TradeAxis::Score,frontier_len)] {
            for i in 0..n{
                st.explore_mix(axis,Some(i));
                let view=st.trade_plot();
                assert_eq!(view.selected,Some(i));
                let (plan,candidate,_)=st.plan_preview().unwrap();
                assert!((candidate.rollup.total_unit_cost_cny-view.points[i][0]).abs()<0.005);
                assert_eq!(candidate.process_shares().iter().map(|x|*x as u32).sum::<u32>(),100);
                assert!(candidate.part_by_id(&id).unwrap().metrics.is_tiny_hardware);
                assert!(plan.meets_cost_target && plan.meets_fos_target);
                assert_eq!(st.engineering_fingerprint(),basis);
            }
        }
        st.resolve_plan(false);
        assert!(st.plan_preview().is_none());
        assert_eq!(st.engineering_fingerprint(),basis);
        st.explore_mix(TradeAxis::Score,Some(0));
        st.set_global_batch(5000);
        assert!(st.plan_preview().is_none());
        let changed=st.engineering_fingerprint();
        assert_ne!(basis,changed);
        st.resolve_plan(true);
        assert_eq!(changed,st.engineering_fingerprint());
        let _=std::fs::remove_file(tmp);
    }

    #[test]
    fn analyses_use_bound_mesh_and_current_force_after_cold_start(){
        let tmp=std::env::temp_dir().join("case_wall.stl");
        write_synthetic_test_assembly_stl(&tmp).unwrap();
        let mut st=StudioState::new();
        st.load_cad_path(&tmp).unwrap();
        st.set_fea_load_kg(20.);
        st.enter_adapt_sub_tab(AdaptSubTab::WallSizing);
        wait_for(&mut st,|s|s.engine_ready() && !s.engineering_pending("fea_size_wall_anisotropic"));
        assert!(st.wall_checked(),"{} · {}",st.engineering_error(),st.status_toast);
        let r=st.current_report("fea_size_wall_anisotropic").unwrap();
        assert!((r["load_n"].as_f64().unwrap()-196.2).abs()<0.01);
        let before=st.engineering_fingerprint();
        st.wall_sizing.options[0].eliminated=false;
        st.wall_sizing.options[0].deflection_mm=1.01;
        st.select_wall_sizing_option(0);
        st.review_engineering(true);
        assert_eq!(before,st.engineering_fingerprint());
        st.set_fea_load_kg(1.);
        assert!(!st.wall_checked());
        wait_for(&mut st, |s| !s.engineering_pending("fea_size_wall_anisotropic"));
        assert!(st.wall_checked(),"{}",st.engineering_error());
        let r=st.current_report("fea_size_wall_anisotropic").unwrap();
        assert_eq!(r["load_n"],9.81);
        let _=std::fs::remove_file(tmp);
    }

    #[test]
    fn desktop_revision_round_trip_and_refused_save() {
        let src = std::env::temp_dir().join("checkpoint-source.stl");
        write_synthetic_test_assembly_stl(&src).unwrap();
        let mut s = StudioState::new();
        let dir = s.create_new_project_from_source(Some(&src)).unwrap();
        wait_for(&mut s, |s| s.engine_ready() && !s.saving() && s.active_project_dir.is_some());
        let original = s.workspace.project_id.clone();
        assert!(!original.is_empty());
        s.set_global_batch(1000);
        s.cycle_pareto_unit_process(0);
        s.enter_adapt_sub_tab(AdaptSubTab::DatumLock);
        let pid = s.selected_part_id.clone();
        s.pin_largest_face(&pid,Some("0.08 mm"));
        s.save_snapshot("roundtrip").unwrap();
        wait_for(&mut s, |s| !s.saving());
        assert!(!s.engineering_dirty,"{}", s.last_save_error);
        assert_eq!(std::fs::read_dir(dir.join("snapshots")).unwrap().count(),1);
        let saved = s.engineering_fingerprint();
        s.set_global_batch(5000);
        s.request_close_or_switch(PendingCloseAction::CloseToHub);
        s.discard_and_proceed();
        s.open_project_dir(&dir).unwrap();
        wait_for(&mut s, |s| s.engine_ready());
        assert_eq!(s.batch_qty,1000);
        assert_eq!(s.selected_part_id,pid);
        assert_eq!(s.datum_lock.pins.len(),1);
        assert_eq!(s.engineering_fingerprint(),saved);
        assert_eq!(s.adapt_sub_tab,AdaptSubTab::DatumLock);
        s.set_global_batch(50);
        let branch = s.save_project_as().unwrap();
        wait_for(&mut s,|s| !s.saving());
        assert_ne!(original, s.workspace.project_id,"{}",s.last_save_error);
        assert_eq!(s.active_project_dir.as_ref(), Some(&branch));
        let manifest = branch.join("project.json");
        let mut value:serde_json::Value = serde_json::from_slice(&std::fs::read(&manifest).unwrap()).unwrap();
        assert_eq!(value["parent_project_id"],original);
        assert_eq!(value["workspace_revision"]["engineering"]["batch_qty"],50);
        // A second editor has replaced the active manifest. The engine must reject
        // Save and Continue instead of discarding the in-memory choice.
        value["outside_edit"] = true.into();
        std::fs::write(&manifest, value.to_string()).unwrap();
        s.set_global_batch(200);
        s.request_close_or_switch(PendingCloseAction::CloseToHub);
        s.confirm_save_and_proceed().unwrap();
        wait_for(&mut s,|s| !s.saving());
        assert!(s.engineering_dirty && s.close_guard_open && !s.last_save_error.is_empty());
        assert_eq!(s.batch_qty,200);
        assert_eq!(std::fs::read_to_string(&manifest).unwrap(),value.to_string());
    }

    #[test]
    fn missing_project_or_explicit_input_never_substitutes_any_available_cad() {
        let root = std::env::temp_dir().join("missing-model.solidproj");
        std::fs::create_dir_all(root.join("01_brief")).unwrap();
        let source = root.join("01_brief/unrelated.stl");
        write_synthetic_test_assembly_stl(&source).unwrap();
        let mut s=StudioState::new();
        s.discovered_cad_files = vec![source.clone()];
        let missing = root.join("missing.stl");
        let manifest = serde_json::json!({"source_path":missing});
        std::fs::write(root.join("project.json"),manifest.to_string()).unwrap();
        assert!(s.create_new_project_from_source(Some(&missing)).is_err());
        assert!(s.open_project_dir(&root).is_err());
        assert!(s.graph.is_none());
        assert!(!root.join("studio_ui.json").exists());
        assert!(!root.join("04_ship").exists());
    }

    #[test]
    fn p1_16_canonical_dirty_undo_redo_and_close_guard_stay_consistent() {
        let tmp = std::env::temp_dir().join("solid_studio_p116_dirty_undo.stl");
        write_synthetic_test_assembly_stl(&tmp).unwrap();
        let mut st = StudioState::new();
        st.load_cad_path(&tmp).expect("load synthetic assembly");
        assert!(!st.engineering_dirty, "freshly loaded project starts clean");

        // Batch change -> dirty! Close guard MUST open instead of silently closing!
        st.set_global_batch(1000);
        assert!(st.engineering_dirty);
        st.request_close_or_switch(PendingCloseAction::CloseToHub);
        assert!(st.close_guard_open, "dirty close MUST trigger close guard");
        assert_eq!(st.screen, ScreenMode::Workspace, "project stays open behind guard");
        st.cancel_close_guard();

        // Save -> clean; Undo -> dirty again (differs from saved 1000-unit revision)!
        wait_for(&mut st, |s| s.engine_ready());
        st.save_active_project_verified().unwrap();
        assert!(st.engineering_dirty);
        wait_for(&mut st, |s| !s.saving());
        assert!(!st.engineering_dirty, "{}",st.last_save_error);
        assert!(st.undo_engineering_change());
        assert_eq!(st.batch_qty, 200);
        assert!(st.engineering_dirty, "undo away from saved revision MUST re-dirty state!");

        // Redo back to saved 1000-unit revision -> clean again!
        assert!(st.redo_engineering_change());
        assert_eq!(st.batch_qty, 1000);
        assert!(!st.engineering_dirty, "redo back to saved fingerprint MUST clear dirty!");

        let _ = std::fs::remove_file(&tmp);
    }

    #[test]
    fn p1_16_failed_save_preserves_open_project_dirty_and_pending_action() {
        let tmp = std::env::temp_dir().join("solid_studio_p116_failed_save.stl");
        write_synthetic_test_assembly_stl(&tmp).unwrap();
        let mut st = StudioState::new();
        st.load_cad_path(&tmp).expect("load synthetic assembly");
        st.set_global_batch(500);
        assert!(st.engineering_dirty);

        st.request_close_or_switch(PendingCloseAction::CloseToHub);
        assert!(st.close_guard_open);

        // Simulate save failure: confirm_save_and_proceed MUST preserve open project, dirty=true & pending action!
        st.simulated_save_failure_for_test = true;
        let res = st.confirm_save_and_proceed();
        assert!(res.is_err());
        assert!(st.graph.is_some(), "open project MUST be preserved on save failure");
        assert_eq!(st.screen, ScreenMode::Workspace);
        assert!(st.engineering_dirty, "dirty flag MUST remain true on save failure");
        assert!(st.close_guard_open, "close guard MUST remain visible");
        assert_eq!(st.pending_close_action, PendingCloseAction::CloseToHub);
        assert!(!st.last_save_error.is_empty());

        // Clear simulated error -> retry Save & Proceed succeeds cleanly!
        st.simulated_save_failure_for_test = false;
        wait_for(&mut st, |s| s.engine_ready());
        assert!(st.confirm_save_and_proceed().is_ok());
        assert!(st.close_guard_open);
        wait_for(&mut st, |s| !s.saving());
        assert_eq!(st.screen, ScreenMode::Hub, "{}",st.last_save_error);
        assert!(st.graph.is_none());

        let _ = std::fs::remove_file(&tmp);
    }

    #[test]
    fn p1_16_release_gate_blocks_uncommitted_pack_until_signed_off() {
        let tmp = std::env::temp_dir().join("solid_studio_p116_release_gate.stl");
        write_synthetic_test_assembly_stl(&tmp).unwrap();
        let mut st = StudioState::new();
        st.load_cad_path(&tmp).expect("load synthetic assembly");

        let (ok_before, reason) = st.can_release_production_pack();
        assert!(!ok_before, "uncommitted parts MUST block full production release");
        assert!(!reason.is_empty());

        let was=st.physical_fit.compensated;
        st.commit_all_parts_for_release();
        assert_eq!(was,st.physical_fit.compensated);
        let (ok_after, _) = st.can_release_production_pack();
        assert!(!ok_after, "confirmation alone must never unlock production release");

        let _ = std::fs::remove_file(&tmp);
    }

    #[test]
    fn v3_subtabs_and_sls_stop_playback_and_preserve_selected_part() {
        let tmp = std::env::temp_dir().join("solid_studio_v30_subtabs.stl");
        write_synthetic_test_assembly_stl(&tmp).unwrap();
        let mut st = StudioState::new();
        st.load_cad_path(&tmp).expect("load synthetic assembly");
        let p1 = st.graph.as_ref().unwrap().parts[1].part_id.clone();

        st.enter_adapt_process(AdaptProcess::Sls, Some(&p1));
        assert_eq!(st.adapt_process, AdaptProcess::Sls);
        assert_eq!(st.selected_part_id, p1);
        st.sls.playing = true;

        st.enter_adapt_sub_tab(AdaptSubTab::WallSizing);
        assert!(!st.is_any_sim_playing());
        assert_eq!(st.adapt_sub_tab, AdaptSubTab::WallSizing);
        assert_eq!(st.selected_part_id, p1);
        assert_eq!(st.wall_sizing.part_id, p1);

        st.enter_adapt_sub_tab(AdaptSubTab::DatumLock);
        assert!(!st.is_any_sim_playing());
        st.pin_largest_face(&p1,Some("加厚 1mm"));
        assert_eq!(st.datum_lock.pins.len(), 1);

        st.enter_adapt_sub_tab(AdaptSubTab::PhysicalFit);
        st.trigger_try_snap();
        assert!(!st.is_any_sim_playing(), "no snap force can be claimed without a feature");
        st.physical_fit.playing=true;
        st.enter_ship_stage();
        assert!(!st.is_any_sim_playing(), "switching to Ship MUST stop PhysicalFit playback");
        assert!(!st.active_drawing.front_edges.is_empty());

        let _ = std::fs::remove_file(&tmp);
    }

    #[test]
    fn phase6_direct_cad_measure_and_specialty_undo_roundtrip() {
        let tmp = std::env::temp_dir().join("solid_studio_phase6_parity.stl");
        write_synthetic_test_assembly_stl(&tmp).unwrap();
        let mut st = StudioState::new();
        st.load_cad_path(&tmp).expect("load synthetic assembly");
        let p0 = st.graph.as_ref().unwrap().parts[0].part_id.clone();
        st.select_part(&p0);

        // 1. Measure & interference highlight
        let m0 = st.run_part_measure_summary(&p0).expect("measure part");
        assert!(m0.volume_cm3 > 0.0);
        assert!(st.last_dcad_summary.contains("📏"));

        let irep = st
            .run_assembly_interference_highlight(0.05)
            .expect("interference scan");
        assert!(irep.checked_pairs > 0);
        assert!(!st.last_dcad_summary.is_empty());

        // 2. Quick Direct CAD AddPlate + Undo restores volume!
        let edit = st.run_quick_direct_cad("add_plate_2mm").expect("add plate");
        assert!(edit.is_watertight);
        assert!(edit.after_volume_cm3 > edit.before_volume_cm3);
        assert!(st.undo_engineering_change());
        let m_after_undo = st.measure_part_geometry(&p0).expect("measure after undo");
        assert!((m_after_undo.volume_cm3 - m0.volume_cm3).abs() < 0.05);

        // 3. Specialty assignment (Sheet Metal) Undo / Redo roundtrip!
        assert!(!st.phase4.specialty_assignments.contains_key(&p0));
        let _ = st
            .run_sheet_metal_unfold(&p0, None, Some(2.0), None, false, true)
            .expect("sheet metal assign");
        assert!(st.phase4.specialty_assignments.contains_key(&p0));
        assert!(st.undo_engineering_change());
        assert!(!st.phase4.specialty_assignments.contains_key(&p0));
        assert!(st.redo_engineering_change());
        assert!(st.phase4.specialty_assignments.contains_key(&p0));

        // 4. Mold deep DFM stores real 3D parting-line segments for viewport overlay
        let _ = st
            .run_mold_dfm_audit(&p0, Some("z"), 1.0)
            .expect("mold dfm audit");
        assert_eq!(st.phase4.last_mold_parting_part_id, p0);
        assert!(!st.phase4.last_mold_parting_segments.is_empty());

        let _ = std::fs::remove_file(&tmp);
    }
