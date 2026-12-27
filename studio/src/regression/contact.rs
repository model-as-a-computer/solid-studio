use super::*;

#[test]
fn playback_stops_on_a_penetration_between_the_requested_frames() {
    let dir = std::env::temp_dir().join(format!("studio-hinge-{}", std::process::id()));
    fs::create_dir_all(&dir).unwrap();
    let path = dir.join("travel.urdf");
    fs::write(&path,r#"<robot name="hinge">
        <link name="pin"><visual><origin xyz="0.06363961 0.06363961 0"/><geometry><box size="0.0004 0.0004 0.012"/></geometry></visual></link>
        <link name="arm"><visual><origin xyz="0.05 0 0"/><geometry><box size="0.1 0.001 0.012"/></geometry></visual></link>
        <joint name="J1" type="revolute"><parent link="pin"/><child link="arm"/>
        <axis xyz="0 0 1"/><limit lower="0" upper="1.5707963267948966"/></joint></robot>"#).unwrap();
    let mut s = StudioState::new();
    s.load_cad_path(&path).unwrap();
    s.enter_adapt_sub_tab(AdaptSubTab::PhysicalFit);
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
    wait_for(&mut s, ready);
    let revision = s.engineering_fingerprint();
    assert_eq!(
        s.physical_fit.joints.available.len(),
        1,
        "{}",
        s.engineering_error()
    );
    s.change_joint(1);
    wait_for(&mut s, ready);
    let f = &s.physical_fit;
    assert_eq!(f.selected_joint.as_ref().unwrap().name, "J1");
    assert_eq!(f.trace.len(), 26);
    assert!(f.trace.iter().all(|p| p.min_clearance_mm > 0.));
    assert!(f.critical_pose().is_some() && !f.sweep_pass);
    assert!(!f.drift_pass);
    s.scrub_fit(0.4);
    assert!((s.physical_fit.joint_value().unwrap().to_degrees() - 36.).abs() < 1e-6);
    s.trigger_try_sweep();
    for _ in 0..140 {
        if !s.physical_fit.try_sweep_active {
            break;
        }
        s.step_active_animation();
    }
    assert!(s.physical_fit.scrubbed && !s.physical_fit.try_sweep_active);
    let contact = s.physical_fit.current_pose().unwrap();
    assert_eq!(contact.phase, "refined");
    assert!(contact.min_clearance_mm < 0. && contact.penetration_count > 0 && contact.hotspot_mm.is_some());
    s.trigger_try_sweep();
    for _ in 0..140 {
        if !s.physical_fit.try_sweep_active {
            break;
        }
        s.step_active_animation();
    }
    assert_eq!(s.physical_fit.phase_t, 1.);
    s.change_joint(-1);
    wait_for(&mut s, ready);
    assert!(s.physical_fit.selected_joint.is_none() && s.physical_fit.refined.is_empty());
    assert_eq!(revision, s.engineering_fingerprint());
    assert!(!s.can_release_production_pack().0);
    fs::remove_dir_all(dir).unwrap();
}

// Unlabelled, watertight hook and striker. All units mm. Change just one
// dimension between controls to isolate the contact or stiffness effect.
fn clip_fixture(t: f32, offset: f32) -> PathBuf {
    let mut path = fixture(&format!("spring-{t}-{offset}"), [3.7, 4., 21.], None);
    let mut data = fs::read(&path).unwrap();
    for tri in data[84..].chunks_exact_mut(50) {
        for p in tri[12..48].chunks_exact_mut(12) {
            for (k, x) in [14., t + 0.25, offset - 1.].into_iter().enumerate() {
                let bytes = &mut p[k * 4..k * 4 + 4];
                let position = f32::from_le_bytes(bytes[..].try_into().unwrap());
                bytes.copy_from_slice(&(position + x).to_le_bytes());
            }
        }
    }
    let profile = [
        [-4., -4.],
        [0., -4.],
        [0., 0.],
        [24., 0.],
        [24., t],
        [23.5, t],
        [20.5, t + 1.5],
        [19.5, t + 1.5],
        [18., t],
        [-4., t],
    ];
    let mut tri = |pts: [usize; 3]| {
        data.extend([0; 12]);
        for i in pts {
            let [x, y] = profile[i % 10];
            for v in [x, y, if i < 10 { 0. } else { 19. }] {
                data.extend(v.to_le_bytes());
            }
        }
        data.extend([0, 0]);
    };
    for i in 0..10 {
        let j = (i + 1) % 10;
        tri([i, j, 10 + j]);
        tri([i, 10 + j, 10 + i]);
    }
    for [i, j, k] in [
        [0, 1, 2],
        [0, 2, 9],
        [9, 2, 8],
        [2, 3, 8],
        [8, 3, 5],
        [3, 4, 5],
        [8, 5, 6],
        [8, 6, 7],
    ] {
        tri([i + 10, j + 10, k + 10]);
        tri([k, j, i]);
    }
    data[80..84].copy_from_slice(&48u32.to_le_bytes());
    path.set_file_name("assy.stl");
    fs::write(&path, data).unwrap();
    path
}

#[test]
fn measured_clip_handles_retriangulation_multiple_pairs_and_an_obstructed_stroke(){
    let path=clip_fixture(2.5,0.);
    let original=fs::read(&path).unwrap();
    let mut data=vec![0u8;84];
    fn push(data:&mut Vec<u8>,points:[[f32;3];3]){
        data.extend([0u8;12]);
        for p in points.into_iter().flatten(){data.extend(p.to_le_bytes());}
        data.extend([0u8;2]);
    }
    let midpoint=|a:[f32;3],b:[f32;3]|std::array::from_fn(|i|(a[i]+b[i])*0.5);
    let shifted=|tri:&[u8],offset:[f32;3]|->[[f32;3];3]{
        std::array::from_fn(|i|std::array::from_fn(|j|{
            let k=12+i*12+j*4;
            f32::from_le_bytes(tri[k..k+4].try_into().unwrap())+offset[j]
        }))
    };
    for dx in [0.,60.]{
        for tri in original[84..].chunks_exact(50){
            let [a,b,c]=shifted(tri,[dx,0.,0.]);
            let (d,e,f)=(midpoint(a,b),midpoint(b,c),midpoint(c,a));
            for points in [[a,d,f],[d,b,e],[f,e,c],[d,e,f]] {push(&mut data,points);}
        }
    }
    for blocked in [false,true]{
        if blocked {
            let obstacle=fs::read(fixture("blocker",[1.;3],None)).unwrap();
            for t in obstacle[84..].chunks_exact(50){push(&mut data,shifted(t,[22.,5.,7.]));}
        }
        let count=((data.len()-84)/50)as u32;
        data[80..84].copy_from_slice(&count.to_le_bytes());
        let input=path.with_file_name(format!("two-{blocked}.stl"));
        fs::write(&input,&data).unwrap();
        let mut s=StudioState::new();
        s.load_cad_path(&input).unwrap();
        s.enter_adapt_sub_tab(AdaptSubTab::PhysicalFit);
        wait_for(&mut s,|s|s.engine_ready() && !s.engineering_pending("assembly_simulate_contact_fit"));
        let mut report:solid_domain::AssemblyContactFitReport=serde_json::from_value(
            s.current_report("assembly_simulate_contact_fit").expect("contact report").clone()).unwrap();
        assert!(report.snap_matches() && report.frames_match());
        let early=crate::v3_engine::fit_reports(None,None,s.current_report("assembly_simulate_contact_fit"),
            &s.workspace.part_map,crate::v3_engine::FitDisplay::Predicted,&s.selected_part_id);
        assert!(early.snap.is_some() && early.pair_count.is_none() && early.measured_min.is_none());
        wait_for(&mut s,|s| !s.engineering_pending("assembly_verify_deformed_fit")
            && !s.engineering_pending("assembly_monte_carlo_yield"));
        assert_eq!(report.snap_fits.len(),if blocked{1}else{2},"{:?}",report.snap_issues);
        assert_eq!(!report.snap_issues.is_empty(),blocked);
        assert_eq!(report.snap_comfort_pass,!blocked);
        for curve in &report.snap_fits{
            assert!((curve.insertion_force_n-22.15).abs()<0.1);
            let id=s.workspace.part_map.iter().find(|(_,id)|**id==curve.part_id).unwrap().0.clone();
            let before=s.engineering_fingerprint();
            s.select_part_in_adapt(&id);
            assert_eq!(before,s.engineering_fingerprint());
            assert!(report.frames_match());
            assert_eq!(s.physical_fit.snap.as_ref().map(|c|c.part_id.clone()),Some(id),
                "blocked={blocked}, count={}, pair_count={:?}, fit={}, motion={}, reason={}",s.physical_fit.snap_count,
                s.physical_fit.pair_count,s.current_report("assembly_verify_deformed_fit").is_some(),
                s.current_report("assembly_simulate_contact_fit").is_some(),s.engineering_error());
        }
        report.snap_fits.push(report.snap_fits[0].clone());
        assert!(!report.snap_matches());
    }
}

#[test]
fn measured_clip_curve_uses_actual_geometry_and_pause_does_not_edit() {
    let mut s = StudioState::new();
    let mut force = 0.;
    for (t, z) in [(2.5, 0.), (1.25, 0.), (2.5, 42.)] {
        s.load_cad_path(&clip_fixture(t, z)).unwrap();
        s.enter_adapt_sub_tab(AdaptSubTab::PhysicalFit);
        wait_for(&mut s, |s| {
            s.engine_ready()
                && ![
                    "assembly_verify_deformed_fit",
                    "assembly_monte_carlo_yield",
                    "assembly_simulate_contact_fit",
                ]
                .iter()
                .any(|p| s.engineering_pending(p))
        });
        let revision = s.engineering_fingerprint();
        let mut report: solid_domain::AssemblyContactFitReport =
            serde_json::from_value(s.current_report("assembly_simulate_contact_fit").unwrap().clone())
                .unwrap();
        assert!(report.snap_matches());
        if z > 0. {
            assert!(s.physical_fit.snap.is_none() && report.snap_fits.is_empty());
            s.trigger_try_snap();
            assert!(!s.is_any_sim_playing());
            break;
        }
        let p = s.physical_fit.snap.as_ref().unwrap();
        assert!(p.trace_ok() && !s.physical_fit.sweep_pass);
        assert_eq!(p.thickness_mm, t as f64);
        assert!((p.lift_mm - 1.25).abs() < 1e-5 && p.max_flex_error_mm < 0.003);
        assert!((p.retention_force_n / p.insertion_force_n - 2.).abs() < 0.04);
        if t > 2. {
            force = p.insertion_force_n;
            assert!(p.in_comfort_band && report.snap_comfort_pass);
            assert!((force - 22.15).abs() < 0.1);
        } else {
            assert!(!p.in_comfort_band && !report.snap_comfort_pass);
            assert!((force / p.insertion_force_n - 8.).abs() < 0.01);
        }
        report.snap_fits[0].trace[1].force_n = 999.;
        assert!(!report.snap_matches());
        s.trigger_try_snap();
        assert!(s.physical_fit.try_snap_active);
        for _ in 0..21 {
            s.step_active_animation();
        }
        s.trigger_try_snap();
        let p = s.physical_fit.snap_pose().unwrap();
        assert!(p.withdrawing && p.contact && p.flex_mm > 1.);
        assert!(!s.is_any_sim_playing());
        s.scrub_snap(0.75);
        assert!(!s.physical_fit.snap_pose().unwrap().withdrawing);
        s.trigger_try_sweep();
        assert!(s.physical_fit.snap_pose().is_none() && s.physical_fit.try_sweep_active);
        assert_eq!(s.engineering_fingerprint(), revision);
    }
}
