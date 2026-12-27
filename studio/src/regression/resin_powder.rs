use super::*;

#[test]
fn sla_job_tracks_physical_layer_and_selected_architecture() {
    let mut s = StudioState::new();
    s.load_cad_path(&fixture("sla-profile", [30., 24., 20.], None))
        .unwrap();
    wait_for(&mut s, |s| s.engine_ready());
    s.enter_adapt_process(AdaptProcess::Sla, None);
    for (variant, arch) in [
        (SlaVariant::Tilt35Hollow, SlaPrinterArch::BottomUpMsla),
        (SlaVariant::Tilt45Cosmetic, SlaPrinterArch::BottomUpMsla),
        (SlaVariant::Flat0Solid, SlaPrinterArch::BottomUpMsla),
        (SlaVariant::Flat0Solid, SlaPrinterArch::TopDownLaser),
    ] {
        if s.sla.variant != variant {
            s.set_sla_variant(variant);
        }
        if s.sla.printer_arch != arch {
            s.set_sla_printer_arch(arch);
        }
        wait_for(&mut s, |s| !s.sla_slicing_in_progress);
        let current = s
            .active_sla_stack
            .clone()
            .unwrap_or_else(|| panic!("{}", s.status_toast));
        assert_eq!(s.process_review_enabled(), current.suction_cups_active == 0);
        assert!(s.process_availability().allows_sla(variant));
        s.jump_sla_to_peak_peel_layer();
        let peak = s.sla.compute_metrics(s.active_sla_stack.as_ref());
        assert_eq!(peak.current_layer, current.peak_layer_idx as u32 + 1);
        assert_eq!(peak.active_area_cm2, peak.peak_area_cm2);
        assert_eq!(
            peak.peel_force_n,
            current.layers[current.peak_layer_idx].peel_force_n
        );
        assert!(current.layers.iter().all(|l| l.area_cm2 <= peak.active_area_cm2));
        let laser = arch == SlaPrinterArch::TopDownLaser;
        if variant == SlaVariant::Flat0Solid {
            assert_eq!(peak.current_layer, 1);
            assert_eq!(peak.total_layers, if laser { 200 } else { 400 });
            assert!((peak.active_area_cm2 - 7.2).abs() < 0.02);
            let revision = s.engineering_fingerprint();
            s.set_sla_sub_mode(SlaSubMode::HollowSection);
            assert_eq!(s.engineering_fingerprint(), revision);
            wait_for(&mut s, |s| !s.sla_slicing_in_progress);
        }
        s.commit_active_node();
        assert_eq!(s.active_part().unwrap().assigned_process, ProcessKind::Sla);
        s.export_atomic_units();
        wait_for(&mut s, |s| !s.exporting_in_progress);
        let d = s
            .last_delivery
            .as_ref()
            .unwrap_or_else(|| panic!("{}", s.status_toast));
        let dir = d.out_dir.join("05_sla");
        let json = |name: &str| serde_json::from_slice::<Value>(&fs::read(dir.join(name)).unwrap()).unwrap();
        let audit = json("sla_dfm_audit.json");
        let spec = json("sla_exposure_spec.json");
        let a = &audit["parts"][0];
        let p = &spec["parts"][0];
        assert_eq!(a["peak_area_layer_1_based"], peak.current_layer);
        assert_eq!(p["total_layers"], peak.total_layers);
        assert_eq!(p["tilt_deg"].as_f64(), Some(peak.tilt_deg as f64));
        assert_eq!(p["ctb_slice_file"].is_null(), laser);
        if !laser {
            assert_eq!(p["exposure_profile"]["layer_count"], peak.total_layers);
        }
        let masks =
            solid_moldflow::sla_slicer::read_sld1(&d.out_dir.join(a["sld_file"].as_str().unwrap())).unwrap();
        let manifest: Value = serde_json::from_slice(&fs::read(&d.manifest_path).unwrap()).unwrap();
        let proof =
            &manifest["inputs"]["settings"]["sla_previews"][&s.workspace.part_map[&s.selected_part_id]];
        assert_eq!(proof["sha256"], current.stream_sha256);
        assert_eq!(proof["sha256"], a["sld_sha256"]);
        assert_eq!(proof["layers"], peak.total_layers);
        assert_eq!(masks.rects.as_slice(), current.rects.as_slice());
        assert_eq!(masks.layers.len(), current.layers.len());
        for (expected, actual) in current.layers.iter().zip(&masks.layers) {
            assert_eq!(actual.area_cm2, expected.area_cm2);
            assert_eq!(actual.peel_force_n, expected.peel_force_n);
        }
        assert!(!s.can_release_production_pack().0);
        s.enter_adapt_process(AdaptProcess::Sla, None);
    }
}

#[test]
fn powder_grades_pack_by_member_and_reopen() {
    let src = fixture("powder", [58., 32., 12.], Some(87.));
    let mut s = StudioState::new();
    let dir = s.create_new_project_from_source(Some(&src)).unwrap();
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
    assert_eq!(ids.len(), 2);
    s.enter_adapt_process(AdaptProcess::Sls, Some(&ids[0]));
    s.set_adapt_scope(AdaptScopeMode::SinglePart);
    let locked = |s: &StudioState| s.graph.as_ref().unwrap().units[0].locked_indivisible;
    if !locked(&s) {
        s.toggle_active_unit_lock();
    }
    wait_for(&mut s, |s| s.powder_ready());
    assert_eq!(s.sls.preview.as_ref().unwrap().triangles.len(), 24);
    s.commit_active_node();
    let original = s.engineering_fingerprint();
    let before = s.tco_cache.active_unit_tco_cny;
    s.set_sls_material_gf(false);
    assert!(!s.powder_ready());
    assert!(s.tco_cache.active_unit_tco_cny < before);
    assert!(s
        .graph
        .as_ref()
        .unwrap()
        .parts
        .iter()
        .all(|p| s.sls.grade(&p.part_id) == "PA12" && p.decision_state != DecisionState::Committed));
    assert!(s.undo_engineering_change());
    assert_eq!(s.engineering_fingerprint(), original);
    s.toggle_active_unit_lock();
    assert!(!locked(&s));
    s.set_sls_material_gf(false);
    wait_for(&mut s, |s| s.powder_ready());
    assert_eq!(s.sls.preview.as_ref().unwrap().triangles.len(), 12);
    assert_eq!(s.sls.grade(&ids[1]), "PA12-GF");
    s.commit_active_node();
    let rev = s.engineering_fingerprint();
    s.select_part(&ids[1]);
    assert!(s.sls.material_pa12_gf);
    assert_eq!(s.engineering_fingerprint(), rev);
    s.save_snapshot("materials").unwrap();
    wait_for(&mut s, |s| !s.saving());
    s.request_close_or_switch(PendingCloseAction::CloseToHub);
    s.open_project_dir(&dir).unwrap();
    wait_for(&mut s, |s| s.engine_ready());
    assert_eq!(s.engineering_fingerprint(), rev);
    assert_eq!(s.sls.grade(&ids[0]), "PA12");
    assert_eq!(s.sls.grade(&ids[1]), "PA12-GF");
    s.export_atomic_units();
    wait_for(&mut s, |s| !s.exporting_in_progress);
    let d = s
        .last_delivery
        .as_ref()
        .unwrap_or_else(|| panic!("{}", s.status_toast));
    let m: Value = serde_json::from_slice(&fs::read(&d.manifest_path).unwrap()).unwrap();
    assert_eq!(
        m["release_gates"][4]["passed"], true,
        "{:?}",
        m["release_gates"][4]
    );
    let archives = fs::read_dir(d.out_dir.join("06_sls_mjf"))
        .unwrap()
        .flatten()
        .filter(|x| x.path().extension().is_some_and(|e| e == "3mf"))
        .count();
    assert_eq!(archives, 2);
    let bom = fs::read_to_string(d.out_dir.join("01_bom/procurement_bom.csv")).unwrap();
    assert!(
        bom.contains(",\"PA12\",") && bom.contains(",\"PA12-GF\","),
        "{bom}"
    );
}

#[test]
fn sealed_stl_is_one_powder_body_and_cannot_be_issued() {
    use solid_moldflow::bvh_undercut::append_box_tris;
    let mut mesh = vec![];
    append_box_tris(&mut mesh, [0.; 3], [32., 24., 18.]);
    append_box_tris(&mut mesh, [5.; 3], [27., 19., 13.]);
    for t in &mut mesh[12..] {
        t.swap(1, 2);
    }
    let src = std::env::temp_dir().join(format!("powder-sealed-{}.stl", std::process::id()));
    let tris = mesh
        .iter()
        .map(|t| t.map(|p| p.map(|x| x as f32)))
        .collect::<Vec<_>>();
    crate::cad_loader::write_checked_stl(&src, &tris).unwrap();
    let mut s = StudioState::new();
    s.load_cad_path(&src).unwrap();
    wait_for(&mut s, |s| s.engine_ready());
    assert_eq!(s.graph.as_ref().unwrap().parts.len(), 1);
    assert!((s.active_part().unwrap().metrics.volume_cm3 - 11.36).abs() < 0.001);
    s.enter_adapt_process(AdaptProcess::Sls, None);
    s.select_node_option(ProcessKind::SlsMjf);
    wait_for(&mut s, |s| s.sls.preview.is_some());
    assert!(s.preview_notice().is_none(), "a measured tray must remain visible for inspection");
    assert!(
        !s.powder_ready() && s.sls.status.contains("封闭积粉"),
        "{}",
        s.sls.status
    );
    s.commit_active_node();
    assert_ne!(s.active_part().unwrap().decision_state, DecisionState::Committed);
    s.export_atomic_units();
    wait_for(&mut s, |s| !s.exporting_in_progress);
    let d = s
        .last_delivery
        .as_ref()
        .unwrap_or_else(|| panic!("{}", s.status_toast));
    let m: Value = serde_json::from_slice(&fs::read(&d.manifest_path).unwrap()).unwrap();
    assert_eq!(m["release_gates"][4]["passed"], false);
    assert_eq!(
        m["release_gates"][4]["powder_review"][0]["escape"]["status"],
        "sealed"
    );
    assert!(!s.can_release_production_pack().0);
}
