//! A study is a read-only alternative for the exact member selected by the
//! operator. It cannot grant a manufacturing or delivery approval.
use super::*;
use crate::model::eligibility::{Unavailable, ROUTES};

fn compare_all(s: &mut StudioState, id: &str) -> [String; 5] {
    let before = s.engineering_fingerprint();
    let undo = s.undo_stack.len();
    let proofs = s.print_proofs.len();
    assert!(s.open_part_process(id, Some(AdaptProcess::Fdm)));
    if !s.comparing_processes() {
        s.toggle_process_comparison();
    }
    let mut costs = None;
    for route in ROUTES {
        assert!(s.select_process_tab(route));
        assert!(s.comparing_processes());
        assert_eq!(s.selected_part_id, id);
        assert_eq!(s.adapt_process, route);
        let routes = s.process_availability();
        let study = s.process_study(&routes).unwrap();
        let rows = study.rows.map(|r| r.trim_start_matches("▸ ").to_owned());
        if let Some(ref initial) = costs {
            assert_eq!(initial, &rows);
        } else {
            costs = Some(rows);
        }
        assert!(!study.guidance.is_empty());
        s.commit_active_node();
        assert!(!s.reviewing_prints() && !s.adapting());
        assert_eq!(before, s.engineering_fingerprint());
        assert_eq!(undo, s.undo_stack.len());
        assert_eq!(proofs, s.print_proofs.len());
    }
    costs.unwrap()
}

#[test]
fn study_uses_the_selected_members_geometry_batch_rates_and_assignment() {
    let path = component_boxes(
        "study-fixture",
        vec![(0., [40., 30., 9.]), (80., [65., 42., 16.])],
    );
    let mut s = StudioState::new();
    s.load_cad_path(&path).unwrap();
    let ids = s
        .graph
        .as_ref()
        .unwrap()
        .parts
        .iter()
        .map(|p| p.part_id.clone())
        .collect::<Vec<_>>();
    assert_eq!(ids.len(), 2);
    let a = compare_all(&mut s, &ids[0]);
    let b = compare_all(&mut s, &ids[1]);
    assert_ne!(a, b);
    for (row, route) in b.iter().zip(ROUTES) {
        let k = route.to_process_kind();
        let p = s.study_member().unwrap();
        let (unit, _) = p.price_at(k, s.batch_qty as f64, false);
        assert!(unit > 0. && row.contains(&format!("¥{unit:.2}")), "{row}");
        assert_eq!(row.contains("已选"), p.assigned_process == k);
    }
    s.set_global_batch(2000);
    let c = compare_all(&mut s, &ids[1]);
    assert_ne!(b[1], c[1], "tooling must be amortised at the new quantity");
    assert!(s.select_process_tab(AdaptProcess::Mold));
    let study = s.process_study(&s.process_availability()).unwrap();
    assert!(study.heading.contains("2000") && study.budget.contains("已含模费"));
    assert!(!s.open_part_process("nonexistent", None));
    assert_eq!(s.selected_part_id, ids[1]);
}

#[test]
fn study_preserves_purchases_and_pins_even_when_the_alternative_fits() {
    let path = fixture("study-grommet", [8., 8., 7.], None);
    let mut s = StudioState::new();
    s.load_cad_path(&path).unwrap();
    let id = s.active_part().unwrap().part_id.clone();
    s.choose_sourcing(Some("Spacer 8x8x7 POM")).unwrap();
    assert_eq!(s.small_part_label(), "查看最小外购件");
    let rows = compare_all(&mut s, &id);
    assert!(
        rows.iter()
            .all(|row| row.contains("外购中") && row.contains('¥')),
        "{rows:?}"
    );
    assert_eq!(s.purchase_spec(&id), "Spacer 8x8x7 POM");
    assert!(s.study_member().unwrap().is_purchased());
    assert!(s.select_process_tab(AdaptProcess::Cnc));
    assert!(s.tooling_study_only());
    s.inspect_print_source();
    assert!(s.current_section().is_some());
    s.inspect_print_source();
    assert!(s.inspecting().is_none());
    s.choose_sourcing(None).unwrap();
    assert_eq!(s.small_part_label(), "查看最小件");
    s.advisor_goal.locked_part_ids.push(id.clone());
    let locked = compare_all(&mut s, &id);
    assert_eq!(
        locked.iter().filter(|row| row.contains("已锁定")).count(),
        4
    );
    assert!(s.select_process_tab(AdaptProcess::Cnc));
    assert_eq!(
        s.process_availability().reason(AdaptProcess::Cnc),
        Some(Unavailable::Pinned)
    );
    assert!(s
        .study_warning(&s.process_availability())
        .unwrap()
        .contains("工艺锁"));
}

#[test]
fn study_prices_open_surfaces_only_as_separate_stock_and_refuses_flat_stock() {
    let path = fixture("study-visor", [40., 30., 10.], None);
    let mut bytes = fs::read(&path).unwrap();
    bytes[80..84].copy_from_slice(&11_u32.to_le_bytes());
    bytes.truncate(bytes.len() - 50);
    fs::write(&path, bytes).unwrap();
    let mut s = StudioState::new();
    s.load_cad_path(&path).unwrap();
    let id = s.active_part().unwrap().part_id.clone();
    let rows = compare_all(&mut s, &id);
    assert!(rows
        .iter()
        .all(|row| row.contains("需修复") && row.contains('¥')));
    assert!(!s.study_member().unwrap().metrics.printable_solid());
    assert_eq!(s.study_member().unwrap().active_unit_cost(), 0.);
    assert_eq!(s.graph.as_ref().unwrap().rollup.total_unit_cost_cny, 0.);
    let context = s.live_context_summary();
    assert!(context.contains("单台TCO=待估") && context.contains("模费=待估"));
    assert!(!context.contains('¥') && !context.contains("cm³"));
    let t = s.process_study(&s.process_availability()).unwrap();
    assert!(t.basis.contains("12.00 cm³") && t.budget.contains("方坯参考"));
    assert!(!s.current_fdm_slice() && s.active_sla_stack.is_none() && s.sls.preview.is_none());
    s.graph.as_mut().unwrap().parts[0].metrics.bbox_size_mm[2] = 0.;
    let t = s.process_study(&s.process_availability()).unwrap();
    assert!(t
        .rows
        .iter()
        .all(|r| r.contains("待估") && !r.contains('¥')));
    assert!(t.basis.contains("厚度"));
}
