use super::*;

#[test]
fn launch_part_selection_is_unambiguous_before_edits_or_export() {
    let path = fixture("cli-select", [58., 32., 12.], Some(80.));
    let mut s = StudioState::new();
    let launch = |hint: &str, suffix:&str| {
        let mut values = vec!["studio".to_owned(), "--load".into(), path.to_string_lossy().into_owned()];
        values.extend(format!("--stl-unit mm --batch 750 --part {hint} --pin Bore_22_H7 {suffix}").split_whitespace().map(str::to_owned));
        values
    };
    for hint in ["missing_id","part"] {
        s.load_cli(&launch(hint, "--stage ship --commit-all --optimize --export-units --dispatch-print"));
        assert!(s.hub_status_is_err && s.hub_status.contains("--part"), "{}",s.hub_status);
        assert_eq!(s.batch_qty, 200);
        assert!(s.graph.is_none() && !s.workspace.loading && s.deferred_cli.is_none());
        assert!(s.datum_lock.pins.is_empty() && s.last_delivery.is_none());
        assert!(!s.printer_job.active && !s.exporting_in_progress && s.optimizer_result.is_none());
    }
    s.load_cli(&launch("02","--stage adapt --process sls --subtab datum"));
    assert!(!s.hub_status_is_err,"{}",s.hub_status);
    assert_eq!(s.batch_qty,750);
    assert!(s.selected_part_id.ends_with("_02"));
    assert_eq!(s.datum_lock.pins.len(),1);
    assert_eq!(s.datum_lock.pins[0].part_id,s.selected_part_id);
    assert!(s.datum_lock.pins[0].note.contains("Bore_22_H7"));
}

#[test]
fn launch_ambiguous_scale_defers_component_confirmation_and_cancel_drops_all_edits() {
    let path=fixture("cli-scale",[3.,2.,1.],None);
    let mut s=StudioState::new();
    let args = ["studio","--load",path.to_str().unwrap(),"--part","absent","--batch","350","--pin","wrong","--export-units"].map(str::to_owned);
    s.load_cli(&args);
    assert!(s.stl_confirmation.is_some() && s.deferred_cli.is_some());
    s.confirm_stl_units(None);
    assert!(s.deferred_cli.is_none() && s.graph.is_none());
    s.load_cli(&args);
    s.confirm_stl_units(Some(10.));
    assert!(s.hub_status_is_err && s.hub_status.contains("--part"));
    assert!(s.deferred_cli.is_none() && s.graph.is_none() && !s.exporting_in_progress);
    assert!(s.datum_lock.pins.is_empty());
    s.load_cad_path(&path).unwrap();
    s.confirm_stl_units(Some(1.));
    assert!(s.graph.is_some() && s.datum_lock.pins.is_empty());
    assert_eq!(s.batch_qty,200);
}

#[test]
fn launch_lost_worker_clears_creation_and_quantity_for_wait_and_poll() {
    let path = fixture("cli-interrupted", [45., 22., 12.], None);
    let mut s = StudioState::new();
    for wait in [false, true] {
        let mut request = launch::Intent::default();
        request.batch = Some(890);
        s.deferred_cli = Some(request);
        s.creating_after_step = Some(path.with_extension("solidproj"));
        let (tx, rx) = mpsc::channel();
        s.step_rx = Some(rx);
        s.step_loading_in_progress = true;
        drop(tx);
        if wait {
            s.wait_for_pending_step_job();
        } else {
            assert!(s.poll_live_bridges());
        }
        assert!(s.hub_status_is_err && s.hub_status.contains("已中断"));
        assert!(s.step_rx.is_none() && !s.step_loading_in_progress);
        assert!(s.creating_after_step.is_none() && s.deferred_cli.is_none());
    }
    s.load_cad_path(&path).unwrap();
    assert_eq!(s.batch_qty, 200);
    assert!(s.active_project_dir.is_none() && !path.with_extension("solidproj").exists());
}

#[test]
fn launch_rejects_replaced_bytes_between_geometry_and_display() {
    let path = fixture("changed-before-display", [55., 35., 12.], Some(82.));
    let old = crate::cad_loader::load_assembly_scaled(&path, 200, 1.).unwrap();
    let old_size = fs::metadata(&path).unwrap().len();
    let mut s = StudioState::new();
    let mut request = launch::Intent::default();
    request.batch = Some(700);
    s.deferred_cli = Some(request);
    s.step_loading_in_progress = true;
    s.step_gen = 9;
    s.finish_step(StepLoadEvent { gen: 8, source_path: path.clone(), project_dir: None, result: Err("obsolete".into()) });
    assert!(s.step_loading_in_progress && s.deferred_cli.is_some());
    let revised = fixture("changed-before-display", [51., 36., 12.], Some(82.));
    assert_eq!(path, revised);
    assert_eq!(old_size, fs::metadata(&path).unwrap().len());
    s.finish_step(StepLoadEvent { gen: 9, source_path: path.clone(), project_dir: None, result: Ok(old) });
    assert!(s.hub_status_is_err && s.hub_status.contains("已更改"), "{}", s.hub_status);
    assert!(!s.hub_status.contains("解析失败"));
    assert!(s.graph.is_none() && s.deferred_cli.is_none() && !s.step_loading_in_progress);
    s.load_cad_path(&path).unwrap();
    assert_eq!(s.batch_qty, 200);
    assert_eq!(s.graph.as_ref().unwrap().loaded_source_sha256, s.workspace.source_sha256);
    for p in &mut s.graph.as_mut().unwrap().parts {
        p.display_name = "placement".into();
    }
    for p in &s.graph.as_ref().unwrap().parts {
        assert_eq!(s.member_caption(p), p.part_id);
    }
}

#[test]
fn launch_stress_callout_names_the_governing_limit_on_the_highlighted_part() {
    let mut summary = FeaAssemblySummary {complete:true, target:2.5, weakest_part_id:"selected".into(), weakest_fos:3.,..Default::default()};
    summary.parts.insert("selected".into(),crate::model::FeaPartStress{ min_fos:11.9,tip_deflection_mm:1.206,deflection_limit_mm:1.,at_risk:true,..Default::default() });
    assert_eq!(summary.critical_check().as_deref(),Some("挠度超限 · 1.206/1.00 mm"));
    summary.parts.get_mut("selected").unwrap().min_fos=1.5;
    assert_eq!(summary.critical_check().as_deref(),Some("强度不足 · 1.50/2.50×"));
    summary.complete=false;
    assert!(summary.critical_check().is_none());
}

#[test]
fn on_cold_start_the_loaded_quantity_is_the_requested_quantity() {
    let path = fixture("cli-qty", [55., 22., 11.], None);
    let mut s = StudioState::new();
    s.load_cli(&[
        "studio".into(),
        "--batch".into(),
        "5000".into(),
        "--load".into(),
        path.to_string_lossy().into_owned(),
    ]);
    wait_for(&mut s, |s| s.engine_ready());
    assert_eq!(s.graph.as_ref().unwrap().batch_qty, 5000);
    assert!(s.chat.iter().any(|m| m.text.contains("5000")));
    assert!(!s.chat.iter().any(|m| m.text.contains("200 台")));
}

#[test]
fn composer_previews_commands_in_two_languages_and_rejects_stale_or_ambiguous_text() {
    let path = fixture("bilingual", [58., 32., 12.], Some(90.));
    let mut s = StudioState::new();
    s.load_cad_path(&path).unwrap();
    let rev = s.engineering_fingerprint();
    for raw in [
        "不允许改成5000台",
        "请问可以改为5000台吗",
        "拒绝下发打印",
        "我在想5000台",
        "不要把批量改为5000",
        "5000 units",
        "should we change batch to 5000",
        "without changing the batch to 5000",
        "can you set batch to 5000?",
        "no, set batch to 5000",
        "reslice at 30% gyroid and export",
        "Don't print now",
        "set batch to -1",
        "set batch to 1,2",
        "set batch to 250 and submit",
        "procurement commitments",
        "What happens if I commit current part",
        "打印队列",
        "not now",
    ] {
        s.run_ai_prompt(raw);
        assert!(s.proposal_text().is_none(), "unexpected action for {raw}");
        assert_eq!(rev, s.engineering_fingerprint());
        assert!(!s.exporting_in_progress && !s.printer_job.active);
    }
    for raw in ["请把批量改为5,000台", "please set batch to 5,000 units"] {
        s.run_ai_prompt(raw);
        assert!(s.proposal_text().unwrap().contains("200 → 5000"));
        assert_eq!(s.batch_qty, 200);
        s.resolve_prompt(true);
        assert_eq!(s.batch_qty, 5000);
        s.run_ai_prompt("undo");
        assert_eq!(s.batch_qty, 200);
        s.run_ai_prompt("redo");
        assert_eq!(s.batch_qty, 5000);
        s.run_ai_prompt("撤销");
        assert_eq!(s.batch_qty, 200);
    }
    s.run_ai_prompt("改成123台");
    s.set_global_batch(333);
    s.resolve_prompt(true);
    assert_eq!(s.batch_qty, 333);
    s.run_ai_prompt("改成499台");
    s.run_ai_prompt("取消");
    s.resolve_prompt(true);
    assert_eq!(s.batch_qty, 333);
    let target = s
        .graph
        .as_ref()
        .unwrap()
        .parts
        .iter()
        .find(|p| p.part_id != s.selected_part_id)
        .unwrap()
        .part_id
        .clone();
    s.ai_follow = false;
    let stage = s.top_stage;
    s.run_ai_prompt(&format!("highlight @{target}"));
    assert_ne!(s.selected_part_id, target);
    assert_eq!(stage, s.top_stage);
    s.resolve_prompt(true);
    assert_eq!(s.selected_part_id, target);
    assert_eq!(stage, s.top_stage);
    s.run_ai_prompt("export package");
    assert!(s.proposal_text().is_some() && !s.exporting_in_progress);
    s.clear_chat();
    assert!(s.proposal_text().is_none());
}
