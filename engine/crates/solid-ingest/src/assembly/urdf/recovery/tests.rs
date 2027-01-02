use super::*;
use crate::assembly::make_box_triangles;
use std::path::PathBuf;

#[test]
fn only_measured_t_junctions_can_be_subdivided() {
    let full = as_mesh(&block([0.; 3]));
    let mut broken = full.clone();
    let [a, b, c] = broken.remove(0);
    assert!(repair::subdivide_seams(&broken).is_err());
    let m = std::array::from_fn(|i| (a[i] + b[i]) * 0.5);
    broken.extend([[a, m, c], [m, b, c]]);
    let fixed = repair::subdivide_seams(&broken).unwrap();
    assert_eq!(fixed.len(), broken.len() + 1);
    assert!(fixed
        .iter()
        .flatten()
        .all(|v| broken.iter().flatten().any(|p| p == v)));
    repair::verify_surface_deviation(&full, &fixed, repair::DEFAULT_PRECISION_MM).unwrap();
    assert!(repair::subdivide_seams(&full[..full.len() - 1]).is_err());
    assert!(repair::subdivide_seams(&full).is_err());
    let mut displaced = broken;
    for v in displaced.iter_mut().flatten() {
        if *v == m {
            *v = std::array::from_fn(|k| m[k] + 0.01);
        }
    }
    assert!(repair::subdivide_seams(&displaced).is_err());
}

#[test]
fn competing_seat_cannot_use_an_occupied_neighbor() {
    let f = missing_lid_fixture(
        "blocked_ties",
        r#"<visual><origin xyz="-.05 0 0"/><geometry><mesh filename="dent.stl" scale=".001 .001 .001"/></geometry></visual>
        <visual><origin xyz="0 0 .006"/><geometry><box size=".009 .011 .004"/></geometry></visual>"#,
    );
    let mut alt = make_box_triangles([10., 12., 14.]);
    let [a, b, c] = alt.remove(2);
    let d = alt.remove(2)[2];
    let m = [0., 0., 5.];
    alt.extend([[a, b, m], [b, c, m], [c, d, m], [d, a, m]]);
    write_mesh(&f, "dent.stl", &alt);
    let r = f.run().unwrap();
    let t = &r.completion.transfers[0];
    let d = t.decision.as_ref().unwrap();
    assert!(d.tied >= 2 && d.blocked.len() == d.tied);
    assert!(d
        .blocked
        .iter()
        .all(|w| w.depth_mm > 0.05 && w.neighbor != t.target));
    assert!(t.reconstruction.is_none());
}

#[test]
fn crossing_in_a_placed_large_part_produces_only_an_independent_candidate() {
    let f = Fixture::new(
        "large_crossing",
        r#"<robot name="m"><link name="frame">
        <visual><origin xyz=".11 .02 -.01" rpy="0 0 .37"/>
        <geometry><mesh filename="disk.stl" scale=".001 .001 .001"/></geometry></visual>
        </link></robot>"#,
    );
    let mut mesh = super::super::make_cylinder_triangles(30., 10., 48);
    let [a, b, c] = mesh.remove(1);
    let tip = [13., 0.8, -5.012];
    mesh.extend([[a, b, tip], [b, c, tip], [c, a, tip]]);
    write_mesh(&f, "disk.stl", &mesh);
    let digest = crate::sha256_file(&f.0.join("disk.stl")).unwrap();
    let r = f.run().unwrap();
    assert_eq!(r.structures.len(), 1);
    let row = &r.structures[0];
    let c = row.candidate.as_ref().expect("shallow local intersection");
    assert_eq!(row.target, r.parts[0].id);
    assert!(!r.parts[0].closed_candidate && r.parts[0].self_contact.is_some());
    assert!(row.joined.is_none() && row.supported.is_none() && row.failure.is_none());
    assert!(row.audit.crossings > 0 && c.changed > 0);
    assert!(c.deviation.unwrap().upper_bound_mm <= repair::DEFAULT_PRECISION_MM);
    let dir = f.0.join("result");
    assert_eq!(crate::sha256_file(&dir.join(&c.file)).unwrap().1, c.sha256);
    assert_eq!(crate::sha256_file(&f.0.join("disk.stl")).unwrap(), digest);
    assert!(!fs::read_to_string(dir.join(ROBOT))
        .unwrap()
        .contains(&c.file));
}

#[test]
fn pre_decision_manifest_can_still_be_opened() {
    let f = missing_lid_fixture("old_completion", "");
    let r = f.run().unwrap();
    let mut old = serde_json::to_value(&r).unwrap();
    old.as_object_mut().unwrap().remove("structures");
    let item = &mut old["completion"]["transfers"][0];
    item.as_object_mut().unwrap().remove("decision");
    item["reconstruction"]
        .as_object_mut()
        .unwrap()
        .remove("replaced_faces");
    let old: Report = serde_json::from_value(old).unwrap();
    assert!(old.structures.is_empty());
    assert!(old.completion.transfers[0].decision.is_none());
    assert_eq!(
        old.completion.transfers[0]
            .reconstruction
            .as_ref()
            .unwrap()
            .replaced_faces,
        0
    );
}

#[test]
fn masked_evaluation_cannot_retrieve_the_hidden_body_itself() {
    let f = Fixture::new(
        "masked_unique",
        r#"<robot name="m"><link name="frame">
        <visual><geometry><mesh filename="unique.stl" scale=".001 .001 .001"/></geometry></visual>
    </link></robot>"#,
    );
    let mesh = super::super::make_cylinder_triangles(10., 15., 160);
    write_mesh(&f, "unique.stl", &mesh);
    let r = f.run().unwrap();
    let (_, _, bodies) =
        read_cad_geometry(&f.0.join("result").join(ROBOT), &f.0.join("cache")).unwrap();
    let check = evaluate_masked(&r, &bodies).unwrap();
    assert_eq!(check["eligible"], 1);
    assert_eq!(check["retrieved"], 0);
    assert_eq!(check["reconstructed"], 0);
    assert_eq!(check["verified"], 0);
    assert_eq!(check["rows"][0]["input_faces"], mesh.len() - 2);
}

#[test]
fn a_distant_or_invalid_reference_cannot_support_a_cap() {
    let full = as_mesh(&block([0.; 3]));
    let mut patch = full.clone();
    patch.drain(2..4);
    assert!(repair::infer_caps(&patch, &full, f64::NAN).is_err());
    assert!(repair::infer_caps(&patch, &as_mesh(&block([50.; 3])), 0.25).is_err());
    assert!(repair::infer_caps(&full, &full, 0.25).is_err());
    let mut broken = patch.clone();
    broken.push(patch[0]);
    assert!(repair::infer_caps(&broken, &full, 0.25).is_err());
}

fn missing_lid_fixture(name: &str, extra: &str) -> Fixture {
    let f = Fixture::new(
        name,
        &format!(
            r#"<robot name="m"><link name="frame">
        <visual><origin xyz=".05 0 0"/><geometry><box size=".01 .012 .014"/></geometry></visual>
        <visual><geometry><mesh filename="open.stl" scale=".001 .001 .001"/></geometry></visual>
        {extra}</link></robot>"#
        ),
    );
    let mut lidless = make_box_triangles([10., 12., 14.]);
    lidless.drain(2..4);
    write_mesh(&f, "open.stl", &lidless);
    f
}
fn write_mesh(f: &Fixture, file: &str, mesh: &Faces) {
    fs::write(
        f.0.join(file),
        interop::export_stl_binary(&as_mesh(mesh), "fixture", 1.).unwrap(),
    )
    .unwrap();
}

#[test]
fn repeated_body_preserves_open_faces_and_never_silently_substitutes() {
    let f = missing_lid_fixture("repeat", "");
    let report = f.run().unwrap();
    assert_eq!(report.closed_candidates, 1);
    let root = f.0.join("result");
    let report = Report::read_for(
        &root.join(ROBOT),
        &report.recovered_sha256,
        report.parts.iter().map(|p| p.id.as_str()),
    )
    .unwrap();
    assert_eq!(report.completion.transfers.len(), 1);
    let t = &report.completion.transfers[0];
    let r = t.reconstruction.as_ref().expect("missing review file");
    assert_eq!(t.method(), "重复件");
    assert_eq!(t.input_faces, 10);
    assert_eq!(r.added_faces, 2);
    assert!(r.original_delta.is_none() && r.original_failure.is_some());
    let read =
        |p: &str| crate::assembly::parse_stl_triangles(&fs::read(root.join(p)).unwrap()).unwrap();
    let recovered = read(&r.file);
    let unchanged = read(&report.parts[1].file);
    assert_eq!(unchanged.len(), 10);
    assert!(recovered.starts_with(&unchanged));
    assert_eq!(crate::sha256_file(&root.join(&r.file)).unwrap().1, r.sha256);
    repair::verify_surface_deviation(
        &as_mesh(&make_box_triangles([10., 12., 14.])),
        &as_mesh(&recovered),
        0.05,
    )
    .unwrap();
}

#[test]
fn incompatible_alternatives_are_reported_without_choosing_a_lid() {
    let f = missing_lid_fixture(
        "ambiguous",
        r#"<visual><origin xyz="-.05 0 0"/><geometry><mesh filename="dent.stl" scale=".001 .001 .001"/></geometry></visual>"#,
    );
    let mut alt = make_box_triangles([10., 12., 14.]);
    let [a, b, c] = alt.remove(2);
    let d = alt.remove(2)[2];
    let m = [0., 0., 5.];
    alt.extend([[a, b, m], [b, c, m], [c, d, m], [d, a, m]]);
    write_mesh(&f, "dent.stl", &alt);
    let report = f.run().unwrap();
    assert_eq!(report.closed_candidates, 2);
    let t = &report.completion.transfers[0];
    assert!(t.reconstruction.is_none());
    assert!(t.reason.as_ref().unwrap().contains("不一致"));
    assert!(!f.0.join("result/hypotheses").exists());
}

#[test]
fn inferred_face_is_blocked_by_an_occupied_mating_space() {
    let f = missing_lid_fixture(
        "interference",
        r#"<visual><origin xyz="0 0 .007"/><geometry><box size=".009 .011 .002"/></geometry></visual>"#,
    );
    let report = f.run().unwrap();
    let t = &report.completion.transfers[0];
    assert!(t.reconstruction.is_none());
    assert!(t.reason.as_ref().unwrap().contains("深入"));
}

#[test]
fn off_center_mirror_uses_joint_frame_and_keeps_target_local_coordinates() {
    let f = Fixture::new(
        "offcenter",
        r#"<robot name="r"><link name="root"/>
        <link name="a"><visual><origin xyz="0 .001 0"/><geometry><mesh filename="full.stl" scale=".001 .001 .001"/></geometry></visual></link>
        <link name="b"><visual><origin xyz="0 -.001 0"/><geometry><mesh filename="broken.stl" scale=".001 -.001 .001"/></geometry></visual></link>
        <joint name="x" type="fixed"><parent link="root"/><child link="a"/><origin xyz=".12 .065 0"/></joint>
        <joint name="y" type="fixed"><parent link="root"/><child link="b"/><origin xyz=".12 -.037 0"/></joint>
        </robot>"#,
    );
    let mut full = make_box_triangles([10., 12., 14.]);
    for p in full.iter_mut().flatten() {
        if *p == [-5., -6., -7.] {
            *p = [-4., -4., -4.];
        }
    }
    write_mesh(&f, "full.stl", &full);
    full.remove(2);
    write_mesh(&f, "broken.stl", &full);
    let report = f.run().unwrap();
    let t = &report.completion.transfers[0];
    assert!(t.placement.reflected && t.placement.joint_mirror);
    assert!((t.placement.offset_mm[1] - 28.).abs() < 1e-5);
    let result = t.reconstruction.as_ref().unwrap();
    assert_eq!(result.added_faces, 1);
    let mut stored = crate::assembly::parse_stl_triangles(
        &fs::read(f.0.join("result").join(&result.file)).unwrap(),
    )
    .unwrap();
    assert!(stored.iter().flatten().any(|p| *p == [-4., 4., -4.]));
    report.place_local_mm(&t.target, &mut stored).unwrap();
    assert!(stored.iter().flatten().any(|p| p
        .iter()
        .zip([116., -34., -4.])
        .all(|(x, y)| (x - y).abs() < 1e-6)));
    assert_eq!(as_mesh(&stored)[t.input_faces..], result.preview_world_mm);
    assert!(report.place_local_mm("unknown", &mut stored).is_err());
}

#[test]
fn uneven_bevels_use_only_the_uninterrupted_mid_section() {
    let mut shape = ring(6.);
    for p in shape.iter_mut().flatten() {
        let angle = p[1].atan2(p[0]);
        p[2] += 0.09 * (angle * 4.).cos();
    }
    let mesh = as_mesh(&shape);
    assert!(interfaces::bands(&mesh).is_empty());
    let measured = interfaces::measure_walls(&mesh, true);
    assert_eq!(measured.len(), 2);
    for w in &measured {
        assert!(w.trimmed && (w.length_mm - 5.82).abs() < 1e-4);
        assert!((w.diameter_mm - if w.bore { 5.2 } else { 10. }).abs() < 1e-4);
    }
    let mut partial = mesh.clone();
    partial.truncate(mesh.len() - 8);
    assert!(interfaces::measure_walls(&partial, true).is_empty());
    assert!(interfaces::measure_walls(&mesh, false).is_empty());
}

#[test]
fn offset_is_a_separate_diagnostic_never_a_fit() {
    let shaft = interfaces::bands(&as_mesh(&super::super::make_cylinder_triangles(
        2.5, 15., 32,
    )))
    .remove(0);
    let mut bore = interfaces::bands(&as_mesh(&ring(6.)))
        .into_iter()
        .find(|w| w.bore)
        .unwrap();
    assert!(interfaces::misalignment(&shaft, &bore).is_none());
    bore.center_mm[0] += 0.14;
    assert!(interfaces::axial_fit(&shaft, &bore).is_none());
    let w = interfaces::misalignment(&shaft, &bore).unwrap();
    assert!((w.end_offset_mm - 0.14).abs() < 1e-5);
    bore.center_mm[0] += 2.;
    assert!(interfaces::misalignment(&shaft, &bore).is_none());
}

#[test]
fn incomplete_host_never_counts_as_closed_or_as_hardware() {
    let f = Fixture::new(
        "partial-host",
        r#"<robot name="m">
        <link name="shaft"><visual><geometry><cylinder radius=".0025" length=".015"/></geometry></visual></link>
        <link name="host"><visual><geometry><mesh filename="ring.stl" scale=".001 .001 .001"/></geometry></visual></link>
        <joint name="fixture" type="fixed"><parent link="shaft"/><child link="host"/></joint>
        </robot>"#,
    );
    let mut ring = ring(6.);
    ring.remove(2);
    fs::write(
        f.0.join("ring.stl"),
        interop::export_stl_binary(&as_mesh(&ring), "partial-ring", 1.).unwrap(),
    )
    .unwrap();
    let r = f.run().unwrap();
    assert_eq!(r.closed_candidates, 1);
    assert!(!r.parts[1].closed_candidate && r.parts[1].hardware.is_none());
    assert_eq!(r.axial_pairs.len(), 1);
    assert!(!r.axial_pairs[0].both_closed);
    assert!(r.misaligned.is_empty());
}

// Revolve a counterclockwise (radius, z) profile, closing the last edge.
fn turned(profile: &[(f64, f64)]) -> Faces {
    let point = |i: usize, (r, z): (f64, f64)| {
        let a = std::f64::consts::TAU * (i % 32) as f64 / 32.;
        [r * a.cos(), r * a.sin(), z]
    };
    let mut mesh = Vec::new();
    for i in 0..32 {
        for j in 0..profile.len() {
            let a = profile[j];
            let b = profile[(j + 1) % profile.len()];
            if a.0 > 0. {
                mesh.push([point(i, a), point(i + 1, a), point(i + 1, b)]);
            }
            if b.0 > 0. {
                mesh.push([point(i, a), point(i + 1, b), point(i, b)]);
            }
        }
    }
    mesh
}
fn ring(h: f64) -> Faces {
    turned(&[(5., 0.), (5., h), (2.6, h), (2.6, 0.)])
}

#[test]
fn rotated_hardware_requires_whole_body_evidence() {
    use interfaces::Kind::*;
    for (mut mesh, expected) in [
        (ring(1.), Washer),
        (ring(6.), Sleeve),
        (turned(&[(2., 0.), (2., 15.), (0., 15.), (0., 0.)]), Pin),
        (
            turned(&[
                (2., 0.),
                (2., 15.),
                (3.5, 15.),
                (3.5, 19.),
                (0., 19.),
                (0., 0.),
            ]),
            Headed,
        ),
    ] {
        for p in mesh.iter_mut().flatten() {
            let [x, y, z] = *p;
            *p = [x + 180., 0.8 * y + 0.6 * z - 310., 0.8 * z - 0.6 * y + 413.];
        }
        let mesh = as_mesh(&mesh);
        let vol = dfm::volume_mm3(&mesh).unwrap();
        let walls = interfaces::bands(&mesh);
        let hw = interfaces::hardware(&mesh, vol, &walls)
            .unwrap_or_else(|| panic!("{expected:?} {walls:?}"));
        assert_eq!(hw.kind, expected);
        assert!(interfaces::hardware(&mesh, vol * 0.55, &walls).is_none());
    }
    let mut boss = as_mesh(&ring(1.));
    boss.extend(as_mesh(&block([10., 0., 0.])));
    assert!(interfaces::hardware(&boss, 50., &interfaces::bands(&boss)).is_none());
}

#[test]
fn incomplete_bands_and_nonmanifold_edges_are_not_fits() {
    let mut mesh = as_mesh(&super::super::make_cylinder_triangles(2.5, 15., 32));
    assert_eq!(interfaces::bands(&mesh).len(), 1);
    mesh.push(mesh[2]);
    assert!(interfaces::bands(&mesh).is_empty());
    mesh.truncate(120);
    assert!(interfaces::bands(&mesh).is_empty());
}

#[test]
fn axial_pairs_require_overlap_alignment_and_complementary_walls() {
    let shaft = interfaces::bands(&as_mesh(&super::super::make_cylinder_triangles(
        2.5, 15., 32,
    )))
    .remove(0);
    let mut bore = interfaces::bands(&as_mesh(&ring(6.)))
        .into_iter()
        .find(|w| w.bore)
        .unwrap();
    assert!(interfaces::axial_fit(&shaft, &shaft).is_none());
    bore.axis = bore.axis.map(|x| -x);
    let m = interfaces::axial_fit(&shaft, &bore).unwrap();
    assert!((m.diameter_gap_mm - 0.2).abs() < 1e-5 && (m.overlap_mm - 6.).abs() < 1e-5);
    for delta in [[0.1, 0., 0.], [0., 0., 10.]] {
        let mut shifted = bore.clone();
        for i in 0..3 {
            shifted.center_mm[i] += delta[i]
        }
        assert!(interfaces::axial_fit(&shaft, &shifted).is_none());
    }
    bore.axis = [1., 0., 0.];
    assert!(interfaces::axial_fit(&shaft, &bore).is_none());
}

#[test]
fn a_seat_needs_opposed_area_not_a_shared_edge() {
    let a = as_mesh(&block([0.; 3]));
    let tree = solid_geometry::measure::SurfaceIndex::new(&a).unwrap();
    for p in [
        [10., 10., 0.],
        [10., 10., 10.],
        [10.01, 0., 0.],
        [0., 0., 0.],
    ] {
        assert!(tree.opposed_seat(&as_mesh(&block(p))).is_none());
    }
    let hit = tree.opposed_seat(&as_mesh(&block([10., 0., 0.]))).unwrap();
    assert!(hit.projected_area_mm2 > 24.99 && hit.max_plane_distance_mm < 1e-6);
}

#[test]
fn mixed_patch_repair_has_face_ranges_and_never_substitutes() {
    let f = Fixture::new(
        "patches",
        r#"<robot name="m"><link name="a"><visual><geometry><mesh filename="parts.stl" scale=".001 .001 .001"/></geometry></visual></link></robot>"#,
    );
    let mut mesh = make_box_triangles([0.06, 0.06, 2.]);
    mesh.drain(2..4);
    mesh.extend(block([20.; 3]).into_iter().take(11));
    fs::write(
        f.0.join("parts.stl"),
        interop::export_stl_binary(&as_mesh(&mesh), "partial", 1.).unwrap(),
    )
    .unwrap();
    let r = f.run().unwrap();
    assert_eq!(
        (r.closed_candidates, r.input_triangles, r.parts.len()),
        (0, 21, 1)
    );
    let p = &r.parts[0];
    assert_eq!(p.unresolved_patches, 2);
    assert_eq!(p.patch_trials.len(), 2);
    assert_eq!(p.proposals(), 1);
    assert!(p.repair_proposal.is_none());
    let a = p.patch_trials[0].proposal.as_ref().unwrap();
    assert!(a.deviation.upper_bound_mm <= 0.05 && f.0.join("result").join(&a.file).is_file());
    assert_eq!(p.patch_trials[1].first_face_zero_based, 10);
    assert!(p.patch_trials[1].rejection.is_some());
}

#[test]
fn clearance_without_contact_survives_review_reload() {
    let f = Fixture::new(
        "axial",
        r#"<robot name="m">
        <link name="p"><visual><geometry><cylinder radius=".0025" length=".015"/></geometry></visual></link>
        <link name="q"><visual><geometry><mesh filename="ring.stl" scale=".001 .001 .001"/></geometry></visual></link>
        <joint name="spin" type="continuous"><parent link="p"/><child link="q"/><axis xyz="0 0 1"/></joint>
        </robot>"#,
    );
    fs::write(
        f.0.join("ring.stl"),
        interop::export_stl_binary(&as_mesh(&ring(6.)), "ring", 1.).unwrap(),
    )
    .unwrap();
    let r = f.run().unwrap();
    assert_eq!(r.closed_candidates, 2);
    assert!(r.contacts.is_empty());
    let r = Report::read_for(
        &f.0.join("result").join(ROBOT),
        &r.recovered_sha256,
        r.parts.iter().map(|p| p.id.as_str()),
    )
    .unwrap();
    assert_eq!(r.axial_pairs.len(), 1);
    let pair = &r.axial_pairs[0];
    assert!(pair.both_closed && !pair.same_link);
    assert_eq!(pair.joint.as_deref(), Some("spin"));
    assert_eq!(
        r.parts[0].hardware.as_ref().unwrap().kind,
        interfaces::Kind::Pin
    );
    assert_eq!(
        r.parts[1].hardware.as_ref().unwrap().kind,
        interfaces::Kind::Sleeve
    );
}

struct Fixture(PathBuf);
impl Fixture {
    fn new(name: &str, xml: &str) -> Self {
        let dir = std::env::temp_dir().join(format!("recovery-{name}-{}", std::process::id()));
        fs::create_dir(&dir).unwrap();
        fs::write(dir.join("in.urdf"), xml).unwrap();
        Self(dir)
    }
    fn run(&self) -> Result<Report, String> {
        recover(&self.0.join("in.urdf"), &self.0.join("result"))
    }
}
impl Drop for Fixture {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}
fn block(center: [f64; 3]) -> Faces {
    let mut g = make_box_triangles([10.; 3]);
    for p in g.iter_mut().flatten() {
        for i in 0..3 {
            p[i] += center[i];
        }
    }
    g
}

#[test]
fn separation_and_contact_are_independent() {
    for (pos, touches) in [
        ([10.; 3], true),
        ([10., 10., 0.], true),
        ([10., 0., 0.], true),
        ([10.001, 0., 0.], false),
    ] {
        let mut all = block([0.; 3]);
        all.extend(block(pos));
        let parts = split::split(all);
        assert_eq!(parts.len(), 2, "{pos:?}");
        assert!(parts
            .iter()
            .all(|p| p.faces.len() == 12 && p.patch_sizes.is_empty()));
        let a = as_mesh(&parts[0].faces);
        let b = as_mesh(&parts[1].faces);
        let index = solid_geometry::measure::SurfaceIndex::new(&a).unwrap();
        assert_eq!(index.contact(&b).is_some(), touches);
        assert!(index.non_incident_contact().is_none());
    }
}

#[test]
fn preserve_inward_void_and_open_flakes() {
    let mut all = block([0.; 3]);
    all.extend(
        make_box_triangles([4.; 3])
            .into_iter()
            .map(|[a, b, c]| [a, c, b]),
    );
    all.extend(block([30.; 3]).into_iter().take(9));
    all.push([[50., 0., 0.], [51., 0., 0.], [50., 1., 0.]]);
    let parts = split::split(all);
    assert_eq!(parts.len(), 2);
    assert_eq!(parts[0].faces.len(), 24);
    assert!((dfm::volume_mm3(&as_mesh(&parts[0].faces)).unwrap() - 936.).abs() < 1e-6);
    assert_eq!(parts[1].patch_sizes.len(), 2);
    assert_eq!(parts[1].faces.len(), 10);
}

#[test]
fn interleaved_facets_never_merge_across_a_shared_vertex() {
    let a = block([0.; 3]);
    let b = block([10.; 3]);
    let c = split::split(a.into_iter().zip(b).flat_map(|(a, b)| [a, b]).collect());
    assert_eq!(c.len(), 2);
    assert_eq!(c[0].faces.len(), 12);
    assert_eq!(c[1].faces.len(), 12);
}

#[test]
fn round_trip_visual_offsets_mirrors_kinematics_and_proxy_assets() {
    let f = Fixture::new(
        "frames",
        r#"<robot name="frame">
        <link name="base"/><link name="adapter"/>
        <link name="tool_v2">
          <inertial><mass value="1.5"/></inertial>
          <visual name="two"><origin xyz=".012 -.03 0" rpy="0 .6 0"/>
            <geometry><mesh filename="pair.stl" scale="-.001 .002 .001"/></geometry>
            <material name="red"><color rgba="1 0 0 1"/></material></visual>
          <visual><origin xyz=".06 0 0"/><geometry><box size=".01 .01 .01"/></geometry></visual>
          <collision><geometry><mesh filename="pair.stl" scale=".001 .001 .001"/></geometry></collision>
        </link>
        <link name="jaw"><visual><geometry><box size=".01 .02 .01"/></geometry></visual></link>
        <joint name="mount" type="fixed"><parent link="base"/><child link="adapter"/><origin rpy="0 0 1.57"/></joint>
        <joint name="turn" type="revolute"><parent link="adapter"/><child link="tool_v2"/><origin xyz="0 .07 0"/><limit lower="-1" upper="1"/></joint>
        <joint name="follow" type="revolute"><parent link="tool_v2"/><child link="jaw"/><limit lower="-2" upper="2"/><mimic joint="turn" multiplier=".5" offset="-.01"/></joint>
    </robot>"#,
    );
    let mut all = block([0.; 3]);
    all.extend(block([24., 0., 0.]));
    fs::write(
        f.0.join("pair.stl"),
        interop::export_stl_binary(&as_mesh(&all), "pair", 1.).unwrap(),
    )
    .unwrap();
    let r = f.run().unwrap();
    assert_eq!(
        (
            r.input_visuals,
            r.input_triangles,
            r.parts.len(),
            r.closed_candidates
        ),
        (3, 48, 4, 4)
    );
    assert_eq!(
        r.links[2].rigid_members,
        ["tool_v2_v1", "tool_v2_v2", "tool_v2_v3"]
    );
    assert_eq!(r.links[1].rigid_root, "base");
    assert_eq!(r.links[2].rigid_root, "tool_v2");
    assert_eq!(r.assembly_guide.ordered_members().count(), 4);
    assert_eq!(
        r.motion.available[0].members,
        ["tool_v2_v1", "tool_v2_v2", "tool_v2_v3", "jaw"]
    );
    assert_eq!(r.motion.unresolved, ["follow"]);
    assert_eq!(r.joints[2].mimic.as_ref().unwrap().multiplier, Some(0.5));
    assert_eq!(r.parts[1].source_visual, "tool_v2_v1");
    assert!((r.parts[0].volume_mm3.unwrap() - 2000.).abs() < 0.001);
    assert!(r.max_coordinate_error_mm < 0.0001);
    assert!(f.run().is_err(), "must never overwrite a package");
    fs::remove_file(f.0.join("pair.stl")).unwrap();
    let path = f.0.join("result").join(ROBOT);
    assert_eq!(source_sha256(&path).unwrap(), r.recovered_sha256);
    let ids = || r.parts.iter().map(|p| p.id.as_str());
    assert!(Report::read_for(&path, &r.recovered_sha256, ids().rev()).is_some());
    assert!(Report::read_for(&path, "stale", ids()).is_none());
    assert!(Report::read_for(&path, &r.recovered_sha256, ids().skip(1)).is_none());
    let xml = fs::read_to_string(&path).unwrap();
    assert!(xml.contains("<inertial>") && xml.contains("<collision>") && xml.contains("<mimic "));
    let (_, _, parts) = read_cad_geometry(&path, &f.0).unwrap();
    assert_eq!(parts[1].rgba_material, [1., 0., 0., 1.]);
}

#[test]
fn rejects_invalid_mimic_and_missing_mesh_before_publish() {
    let a = Fixture::new(
        "cycle",
        r#"<robot name="x"><link name="a"/><link name="b"><visual><geometry><box size="1 1 1"/></geometry></visual></link>
        <joint name="x" type="revolute"><parent link="a"/><child link="b"/><mimic joint="x"/></joint></robot>"#,
    );
    let b = Fixture::new(
        "missing",
        r#"<robot name="x"><link name="a"><visual><geometry><mesh filename="absent.stl"/></geometry></visual></link></robot>"#,
    );
    for f in [a, b] {
        assert!(f.run().is_err());
        assert!(!f.0.join("result").exists());
    }
}

#[test]
fn winding_is_not_translation_and_a_shifted_vertex_fails() {
    let a = block([0.; 3]);
    let mut b = a.clone();
    b[0].swap(1, 2);
    assert_eq!(round_trip_error(&a, &b).unwrap(), 0.);
    b[0][1][2] += 0.01;
    assert!(round_trip_error(&a, &b).is_err());
}

#[test]
fn partially_open_box_is_not_a_recovered_solid() {
    let f = Fixture::new(
        "incomplete",
        r#"<robot name="x"><link name="a"><visual><geometry><mesh filename="hole.stl" scale=".001 .001 .001"/></geometry></visual></link></robot>"#,
    );
    let mut mesh = as_mesh(&block([0.; 3]));
    mesh.pop();
    fs::write(
        f.0.join("hole.stl"),
        interop::export_stl_binary(&mesh, "open", 1.).unwrap(),
    )
    .unwrap();
    let r = f.run().unwrap();
    assert_eq!(r.closed_candidates, 0);
    assert_eq!(r.input_triangles, 11);
    assert!(r.parts[0].repair_proposal.is_none());
    assert!(r.parts[0].repair_rejection.is_some());
}

#[test]
fn self_crossings_are_detected_on_disjoint_vertices() {
    let mut mesh = as_mesh(&block([0.; 3]));
    mesh.extend(as_mesh(&block([4., 3., 1.])));
    assert!(solid_geometry::measure::SurfaceIndex::new(&mesh)
        .unwrap()
        .non_incident_contact()
        .is_some());
}
