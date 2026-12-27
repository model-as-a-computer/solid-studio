use super::*;

#[test]
fn preliminary_prices_and_roles_depend_on_geometry_and_quantity_only() {
    let dir = fixture("neutral", [58., 32., 12.], None);
    let root = dir.parent().unwrap();
    for batch in [1, 199, 200, 1000, 5000] {
        let mut first = None;
        for stem in [
            "plain", "gear", "bracket", "camera", "housing", "valve", "bearing", "bolt",
        ] {
            let path = root.join(format!("{stem}.stl"));
            fs::copy(&dir, &path).unwrap();
            let graph = crate::cad_loader::load_assembly_scaled(&path, batch, 1.).unwrap();
            let eng = solid_ingest::assembly::load_universal_assembly(&path, batch, &root.join("out"), None)
                .unwrap()
                .assembly;
            let part = &graph.parts[0];
            let expected = &eng.parts[0];
            assert_eq!(
                part.assigned_process.wire_key(),
                expected.assigned_process.as_str()
            );
            assert_eq!(part.metrics.is_outer_cover, expected.metrics.is_outer_cover);
            for q in &part.options {
                let price = expected
                    .options
                    .iter()
                    .find(|r| r.process.as_str() == q.process.wire_key())
                    .unwrap();
                assert_eq!(
                    part.price_at(q.process, batch as f64, false),
                    (price.unit_cost_cny, price.tooling_cost_cny)
                );
            }
            let result = (
                part.assigned_process,
                part.metrics.clone(),
                part.peel_vector_mm,
                part.options.clone(),
            );
            assert_eq!(first.get_or_insert_with(|| result.clone()), &result);
        }
    }
}

#[test]
fn strategy_prices_at_discount_boundaries_equal_the_actual_rollup() {
    let src = fixture("quantity-tier", [76., 48., 13.], Some(104.));
    let mut s = StudioState::new();
    s.load_cad_path(&src).unwrap();
    s.toggle_exclusion();
    for batch in [50, 199, 200, 999, 1000, 3000, 3001, 4999, 5000, 8000] {
        s.set_global_batch(batch);
        for strategy in [
            GlobalStrategy::ZeroMold,
            GlobalStrategy::HybridOptimal,
            GlobalStrategy::AllSteel,
        ] {
            let t = &s.tco_cache;
            let proposed = match strategy {
                GlobalStrategy::ZeroMold => t.zero_mold_tco_at_batch,
                GlobalStrategy::HybridOptimal => t.hybrid_tco_at_batch,
                GlobalStrategy::AllSteel => t.steel_tco_at_batch,
            };
            s.apply_global_strategy(strategy);
            assert!((s.tco_cache.active_unit_tco_cny - proposed).abs() < 0.001);
            assert!(s.advisor_goal.scale_batch >= batch);
        }
    }
}

#[test]
fn brief_targets_atomic_pool_advice_and_form() {
    let path = fixture("intent", [53., 18., 11.], None);
    let mut s = StudioState::new();
    let dir = s.create_new_project_from_source(Some(&path)).unwrap();
    wait_for(&mut s, |s| {
        s.engine_ready() && s.active_project_dir.is_some() && !s.saving()
    });
    let before = s.engineering_fingerprint();
    s.brief.draft_pool = Some(vec![]);
    assert!(s
        .confirm_intent("arm", "0.6", "2.0", "180", "1000", "900")
        .is_err());
    s.brief.draft_pool = Some(vec![ProcessKind::Cnc]);
    assert!(s
        .confirm_intent("arm", "0.6", "2.0", "180", "100", "900")
        .is_err());
    assert!(s
        .confirm_intent("arm", "NaN", "2.0", "180", "1000", "900")
        .is_err());
    assert_eq!(s.engineering_fingerprint(), before);
    s.confirm_intent("arm", "0.6", "2.0", "180", "1000", "900")
        .unwrap();
    assert_eq!(s.batch_qty, 180);
    assert!(s.undo_engineering_change());
    assert_eq!(s.engineering_fingerprint(), before);
    assert!(s.redo_engineering_change());
    s.request_advisor_mix();
    wait_for(&mut s, |s| !s.engineering_pending("mdo_recommend_process_mix"));
    assert!(s.engineering_error().is_empty(), "{}", s.engineering_error());
    assert!(s.engineering.explorer.preview.is_some());
    s.resolve_plan(true);
    assert_eq!(s.active_part().unwrap().assigned_process, ProcessKind::Cnc);
    s.toggle_form();
    assert!(s.form_locked());
    let id = s.selected_part_id.clone();
    s.select_brush(Region::Note);
    s.drop_spatial_comment_pin(&id, [53., 9., 5.], None);
    assert!(s.apply_pin_offset("0.1").is_err());
    s.save_active_project_verified().unwrap();
    wait_for(&mut s, |s| !s.saving());
    let saved = s.engineering_fingerprint();
    s.close_active_project();
    s.open_project_dir(&dir).unwrap();
    wait_for(&mut s, |s| s.engine_ready());
    assert!(s.form_locked());
    assert_eq!(s.brief.intent.purpose, "arm");
    assert_eq!(s.brief.intent.pool, vec![ProcessKind::Cnc]);
    assert_eq!(s.engineering_fingerprint(), saved);
    s.toggle_form();
    assert!(!s.form_locked());
    s.apply_pin_offset("0.1").unwrap();
}

#[test]
fn engineering_buttons_follow_the_active_tab_across_all_processes() {
    let path = fixture("matrix", [58., 32., 12.], None);
    let mut s = StudioState::new();
    for process in [
        AdaptProcess::Fdm,
        AdaptProcess::Mold,
        AdaptProcess::Cnc,
        AdaptProcess::Sla,
        AdaptProcess::Sls,
    ] {
        s.load_cad_path(&path).unwrap();
        let id = s.selected_part_id.clone();
        s.enter_adapt_process(process, Some(&id));
        s.enter_adapt_sub_tab(AdaptSubTab::WallSizing);
        wait_for(&mut s, |s| {
            s.engine_ready() && !s.engineering_pending("fea_size_wall_anisotropic")
        });
        assert!(s.wall_checked(), "{process:?} {}", s.engineering_error());
        let shortcuts = s.stage_shortcuts();
        assert_eq!(shortcuts[0].1, "反算壁厚与加强筋");
        let before = s.engineering_fingerprint();
        s.review_engineering(true);
        let revised = s.engineering_fingerprint();
        assert_ne!(revised, before, "{process:?} {:?}", s.receipts);
        assert_eq!(s.adapt_sub_tab, AdaptSubTab::WallSizing);
        s.review_engineering(false);
        assert_eq!(s.adapt_sub_tab, AdaptSubTab::DatumLock);
        assert_eq!(s.stage_shortcuts(), shortcuts);
        s.review_engineering(true);
        wait_for(&mut s, |s| !s.engineering_pending("datum_lock_and_offset"));
        assert!(
            s.current_report("datum_lock_and_offset").is_some(),
            "{}",
            s.engineering_error()
        );
        s.review_engineering(false);
        assert_eq!(s.adapt_sub_tab, AdaptSubTab::PhysicalFit);
        assert_eq!(s.stage_shortcuts(), shortcuts);
        s.review_engineering(true);
        wait_for(&mut s, |s| {
            ![
                "assembly_verify_deformed_fit",
                "assembly_monte_carlo_yield",
                "assembly_simulate_contact_fit",
            ]
            .iter()
            .any(|t| s.engineering_pending(t))
        });
        assert_eq!(s.physical_fit.pair_count, Some(0));
        s.review_engineering(false);
        assert_eq!(s.top_stage, TopStage::Ship);
        assert_eq!(s.adapt_process, process);
        assert_eq!(s.engineering_fingerprint(), revised);
        assert!(s.undo_engineering_change());
        assert_eq!(s.engineering_fingerprint(), before);
    }
}

#[test]
fn custom_unit_partition_survives_quantity_change_undo_reopen_and_bom() {
    let src = component_boxes(
        "product-groups",
        (0..3).map(|i| (36. * i as f32, [30., 18., 4.])).collect(),
    );
    let mut s = StudioState::new();
    let dir = s.create_new_project_from_source(Some(&src)).unwrap();
    wait_for(&mut s, |s| {
        s.active_project_dir.is_some() && s.engine_ready() && !s.saving()
    });
    let ids = s
        .graph
        .as_ref()
        .unwrap()
        .parts
        .iter()
        .map(|p| p.part_id.clone())
        .collect::<Vec<_>>();
    let selected = [ids[0].clone(), ids[2].clone()].into_iter().collect();
    let before = s.engineering_fingerprint();
    assert!(s.regroup(&selected, "=invalid", true, false).is_err());
    assert_eq!(s.engineering_fingerprint(), before);
    s.regroup(&selected, "内架", true, false).unwrap();
    let expected = s.engineering_fingerprint();
    assert_ne!(expected, before);
    assert!(s.regroup(&selected, "", false, true).is_err());
    assert_eq!(s.engineering_fingerprint(), expected);
    assert!(s.undo_engineering_change());
    assert_eq!(s.engineering_fingerprint(), before);
    assert!(s.redo_engineering_change());
    assert_eq!(s.engineering_fingerprint(), expected);
    s.set_global_batch(5000);
    assert_eq!(
        s.assign(&ids[2], ProcessKind::SlsMjf, DecisionState::Exploring, false),
        Some(2)
    );
    let receipt = s.engineering_fingerprint();
    s.save_active_project_verified().unwrap();
    wait_for(&mut s, |s| !s.saving());
    s.close_active_project();
    s.open_project_dir(&dir).unwrap();
    wait_for(&mut s, |s| s.engine_ready());
    assert_eq!(s.engineering_fingerprint(), receipt);
    let g = s.graph.as_ref().unwrap();
    let u = g.units.iter().find(|u| u.display_name == "内架").unwrap();
    assert!(u.locked_indivisible);
    assert_eq!(u.part_ids, vec![ids[0].clone(), ids[2].clone()]);
    assert_ne!(g.parts[1].unit_id, u.unit_id);
    assert_eq!(g.parts[1].assigned_process, ProcessKind::Fdm);
    assert_eq!(g.units.len(), 2);
    let mut layout = groups::membership(g);
    layout[0].parts.push(ids[0].clone());
    assert!(groups::restore(g, &layout).is_err());
    s.export_atomic_units();
    wait_for(&mut s, |s| !s.exporting_in_progress);
    let d = s
        .last_delivery
        .as_ref()
        .unwrap_or_else(|| panic!("{}", s.status_toast));
    let m: Value = serde_json::from_slice(&fs::read(&d.manifest_path).unwrap()).unwrap();
    assert_eq!(m["batch_qty"], 5000);
    let issued = m["units"]
        .as_array()
        .unwrap()
        .iter()
        .find(|v| v["display_name"] == "内架")
        .unwrap();
    assert_eq!(issued["locked_indivisible"], true);
    assert_eq!(issued["part_ids"], serde_json::json!([ids[0], ids[2]]));
    assert_eq!(m["part_processes"][&ids[1]], "fdm");
    assert_eq!(m["part_processes"][&ids[2]], "sls_mjf");
    s.select_unit(issued["unit_id"].as_str().unwrap());
    s.toggle_active_unit_lock();
    s.regroup(&selected, "", false, true).unwrap();
    assert_eq!(s.graph.as_ref().unwrap().units.len(), 3);
    assert!(s.delivery_stale);
}
