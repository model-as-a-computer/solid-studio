use super::*;

#[test]
fn fit_uses_the_initial_pose_and_independent_bodies() {
    let mut s = StudioState::new();
    for (name, x, expected) in [
        ("one", None, None),
        ("apart", Some(158.), Some(100.)),
        ("overlap", Some(48.), Some(-10.)),
    ] {
        let path = fixture(name, [58., 32., 12.], x);
        s.load_cad_path(&path).unwrap();
        s.enter_adapt_sub_tab(AdaptSubTab::PhysicalFit);
        wait_for(&mut s, |s| {
            s.engine_ready()
                && ![
                    "assembly_verify_deformed_fit",
                    "assembly_monte_carlo_yield",
                    "assembly_simulate_contact_fit",
                ]
                .iter()
                .any(|t| s.engineering_pending(t))
        });
        let f = &s.physical_fit;
        assert_eq!(f.nominal_min, expected, "{}", s.engineering_error());
        assert_eq!(f.pair_count, Some(usize::from(x.is_some())));
        assert_eq!(f.mc_runs, if x.is_some() { 1000 } else { 0 });
        assert!(f.snap_force_n.is_none());
        if let Some(gap) = expected {
            assert_eq!(f.frames, 26);
            assert_eq!(f.sweep_pass, gap >= 0.);
            assert_eq!(f.histogram.iter().map(|b| b.1).sum::<u32>(), 1000);
            let mc = s.current_report("assembly_monte_carlo_yield").unwrap();
            assert_eq!(mc["worst_contributors"][0]["variance_share_pct"], 100.);
            let static_report: solid_domain::AssemblyDeformedFitReport =
                serde_json::from_value(s.current_report("assembly_verify_deformed_fit").unwrap().clone())
                    .unwrap();
            let mut stats: solid_domain::AssemblyMonteCarloYieldReport =
                serde_json::from_value(mc.clone()).unwrap();
            assert!(stats.matches_fit(&static_report));
            assert_eq!(f.failed_samples.iter().sum::<u32>(), 1000);
            stats.worst_contributors[0].expected_mm += 0.1;
            assert!(!stats.matches_fit(&static_report));
            assert_eq!(mc["post_fix_yield_pct"], mc["pre_fix_yield_pct"]);
            let motion = s.current_report("assembly_simulate_contact_fit").unwrap();
            assert_eq!(motion["frames"][0]["min_clearance_mm"], gap);
            if gap < 0. {
                s.trigger_try_sweep();
                assert!(s.step_active_animation());
                assert!(s.physical_fit.scrubbed && !s.physical_fit.try_sweep_active);
                assert_eq!(s.physical_fit.phase_t,0.);
                assert!(s.status_toast.contains("起点检出穿透"));
                s.trigger_try_sweep();
                assert!(s.step_active_animation());
                assert!(s.physical_fit.phase_t>0.);
            }
        }
    }
}

#[test]
fn finished_fit_surfaces_remeasure_then_apply_as_one_protected_change() {
    let path = fixture("trial", [40., 21., 12.], Some(40.1));
    let mut s = StudioState::new();
    let dir = s.create_new_project_from_source(Some(&path)).unwrap();
    wait_for(&mut s, |s| {
        s.engine_ready() && s.active_project_dir.is_some() && !s.saving()
    });
    let ids = s
        .graph
        .as_ref()
        .unwrap()
        .parts
        .iter()
        .map(|p| p.part_id.clone())
        .collect::<Vec<_>>();
    for id in &ids {
        s.assign(id, ProcessKind::Fdm, DecisionState::Exploring, false)
            .unwrap();
    }
    let ready = |s: &StudioState| {
        s.engine_ready()
            && ![
                "assembly_verify_deformed_fit",
                "assembly_monte_carlo_yield",
                "assembly_simulate_contact_fit",
            ]
            .iter()
            .any(|t| s.engineering_pending(t))
    };
    s.enter_adapt_sub_tab(AdaptSubTab::PhysicalFit);
    let revision = s.engineering_fingerprint();
    wait_for(&mut s, ready);
    let f = &s.physical_fit;
    assert_eq!(f.nominal_min, Some(0.1), "{}", s.engineering_error());
    let predicted = f.measured_min.unwrap();
    assert!((0.16..0.18).contains(&predicted));
    assert!(f.predicted() && f.hotspot.is_some());
    assert_eq!(f.fields.len(), 2);
    assert_eq!(f.nominal_ok, Some(true));
    assert_eq!(f.predicted_ok, Some(true));
    assert!(s.fit_offer().1, "{:?} {}", s.fit_offer(), s.engineering_error());
    let before = s.physical_fit.active_yield_pct;
    let fit: solid_domain::AssemblyDeformedFitReport =
        serde_json::from_value(s.current_report("assembly_verify_deformed_fit").unwrap().clone()).unwrap();
    let samples: solid_domain::AssemblyMonteCarloYieldReport =
        serde_json::from_value(s.current_report("assembly_monte_carlo_yield").unwrap().clone()).unwrap();
    let mut proposal = fit.proposal.clone().unwrap();
    assert!(proposal.improves(&fit, &samples));
    let after = proposal.sampling.pre_fix_yield_pct as f32;
    let (target, plan) = proposal.plans.first_key_value().unwrap();
    let id = s
        .workspace
        .part_map
        .iter()
        .find(|(_, v)| *v == target)
        .unwrap()
        .0
        .clone();
    let expected = plan.output_sha256.clone();
    proposal.sampling.seed += 1;
    assert!(!proposal.improves(&fit, &samples));
    s.set_fit_display(FitDisplay::Magnified);
    assert_eq!(s.physical_fit.scale(), 5.);
    s.scrub_fit(0.48);
    assert_eq!(s.physical_fit.scale(), 1.);
    let gap = s.physical_fit.current_pose().unwrap().min_clearance_mm;
    s.set_fit_display(FitDisplay::Nominal);
    assert_eq!(s.physical_fit.frame_index(), 12);
    assert!(gap > s.physical_fit.current_pose().unwrap().min_clearance_mm);
    assert_eq!(s.engineering_fingerprint(), revision);
    s.apply_fit_plan().unwrap();
    wait_for(&mut s, ready);
    assert_eq!(
        s.physical_fit.active_yield_pct,
        after,
        "{}",
        s.engineering_error()
    );
    assert!(after > before);
    assert!(s.fit_offer().0.contains("复测符合试算"), "{:?}", s.fit_offer());
    assert!(!s.fit_offer().1 && s.apply_fit_plan().is_err());
    let digest = |s: &StudioState| {
        solid_geometry::dfm::digest(
            &spatial::triangles(s.graph.as_ref().unwrap().part_by_id(&id).unwrap()).unwrap(),
        )
    };
    assert_eq!(digest(&s), expected);
    let changed = s.engineering_fingerprint();
    assert_ne!(revision, changed);
    assert!(s.undo_engineering_change());
    assert_eq!(s.engineering_fingerprint(), revision);
    assert_ne!(digest(&s), expected);
    assert!(s.redo_engineering_change());
    assert_eq!(s.engineering_fingerprint(), changed);
    s.save_snapshot("fit").unwrap();
    wait_for(&mut s, |s| !s.saving());
    s.request_close_or_switch(PendingCloseAction::CloseToHub);
    s.open_project_dir(&dir).unwrap();
    wait_for(&mut s, |s| s.engine_ready());
    assert_eq!(s.engineering_fingerprint(), changed);
    assert_eq!(digest(&s), expected);
    s.selected_part_id = id.clone();
    s.toggle_allowance().unwrap();
    s.request_fit();
    wait_for(&mut s, ready);
    assert!(s.fit_offer().1);
    s.assign(&id, ProcessKind::Fdm, DecisionState::Committed, false)
        .unwrap();
    assert!(s.apply_fit_plan().is_err());
    s.request_fit();
    wait_for(&mut s, ready);
    assert!(!s.fit_offer().1 && s.fit_offer().0.contains("定型"));
    s.assign(&id, ProcessKind::Fdm, DecisionState::Pending, false)
        .unwrap();
    s.select_brush(Region::Interface);
    s.drop_spatial_comment_pin(&id, [plan.rules[0].before_mm, 7., 6.], None);
    assert_eq!(s.datum_lock.pins.len(), 1);
    let locked = s.engineering_fingerprint();
    s.request_fit();
    wait_for(&mut s, ready);
    assert!(
        !s.fit_offer().1 && s.fit_offer().0.contains("冻结"),
        "{:?}",
        s.fit_offer()
    );
    assert!(s.apply_fit_plan().is_err());
    assert_ne!(digest(&s), expected);
    assert_eq!(s.engineering_fingerprint(), locked);
}
