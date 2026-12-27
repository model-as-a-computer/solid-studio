//! ADR-17 & ADR-18 Universal Zero-Hardcoding Process Physics & Global Cost Allocator (`v2.1`).
//!
//! Operates purely on ANY arbitrary `.stl` or `SM3D` `.meshbin` triangle mesh and ANY universal
//! `AssemblyGraph` — ZERO product-specific string branches!
//!
//! Implements the pure-Rust physics kernels for MCP Tools 40–45:
//! - Tool 40: `analyze_mold_demold` (draft angles, area-weighted ray access, parting plane, 3 options)
//! - Tool 41: `simulate_mold_dfm_morph` (sharp dihedral edge fillet scan, draft envelope shift, 4-stage morph)
//! - Tool 42: `analyze_cnc_toolpath` (billet removal, 6-face/oblique 5-axis vs 3-axis setups, concave corners, polyline)
//! - Tool 43: `analyze_sla_orientation` (real 3D mesh tilt rotation 0°/35°/45°, closed layer count, peel area, hollowing, drain holes)
//! - Tool 44: `optimize_assembly_process_mix` (80/20 Pareto allocator, locked atomic units, strength safety redline, 3-curve crossover)
//! - Tool 45: `evaluate_assembly_dfm_delta` (before-vs-after DFM adaptation ledger & safety guardrail verification)

use solid_domain::{CncToolpathOption,CncToolpathReport,MoldDfmMorphReport};
use solid_ingest::assembly::compute_part_metrics;
#[cfg(test)]
use std::collections::HashSet;
use std::path::Path;


/// Load triangles in **millimeters (`mm`)** from ANY `SM3D` `.meshbin` (v1 meters or v2 mm) or `.stl` (binary/ASCII).
pub fn load_triangles_mm(path: &Path) -> Result<Vec<[[f64; 3]; 3]>, String> {
    solid_ingest::indexed_mesh::read_mm(path)
}

#[path="demold.rs"]
mod demold;
pub use demold::analyze_mold_demold;
pub(crate) use demold::analyze_demold_mesh;

// =============================================================================
// Tool 41: `mold_simulate_dfm_morph` (ADR-17 View B)
// =============================================================================

/// Screen a mesh without accepting a caller-provided approval as proof of export.
#[allow(clippy::too_many_arguments)]
pub fn simulate_mold_dfm_morph(
    mesh_path:&Path,batch_qty:u32,apply_fillet_mm:f64,apply_draft_deg:f64,
    remove_undercuts:bool,uniform_wall_mm:f64,committed_step_path:Option<String>,occt_verified:bool,
)->Result<MoldDfmMorphReport,String>{
    if committed_step_path.is_some() || occt_verified{
        return Err("STEP verification requires the selected mesh and a round-trip read".into());
    }
    crate::morph::preview(mesh_path,batch_qty,apply_fillet_mm,apply_draft_deg,remove_undercuts,uniform_wall_mm)
        .map(|(r,_)|r)
}

// =============================================================================
// Tool 42: `cnc_analyze_toolpath` (ADR-17 Standalone 5-Axis vs 3-Axis CNC)
// =============================================================================

/// Tool 42: `cnc_analyze_toolpath` — Real billet removal, 6-face/oblique setup count,
/// concave sharp internal corner scan, 3 closed CNC options, and 3D contour toolpath polyline.
pub fn analyze_cnc_toolpath(
    mesh_path: &Path,
    batch_qty: u32,
    material: &str,
    cutter_diameter_mm: f64,
    enlarge_fillet_mm: f64,
) -> Result<CncToolpathReport, String> {
    let tris = load_triangles_mm(mesh_path)?;
    let stem = mesh_path
        .file_stem()
        .map(|s| s.to_string_lossy().to_string())
        .unwrap_or_else(|| "part".to_string());
    let metrics = compute_part_metrics(&tris, &stem, &mesh_path.display().to_string());

    if !(1..=1_000_000).contains(&batch_qty) || !(1.0..=20.).contains(&cutter_diameter_mm)
        || !(0.0..=10.).contains(&enlarge_fillet_mm) {
        return Err("Invalid quantity, cutter diameter or corner radius".into());
    }
    let batch=batch_qty;
    let cutter_d=cutter_diameter_mm;
    let target_r=enlarge_fillet_mm;
    let mat_norm = match material.trim().to_ascii_lowercase().as_str() {
        "al7075" | "7075" => "al7075",
        "sus304" | "304" | "steel" | "stainless" => "sus304",
        "al6061"|"6061" => "al6061",
        _ => return Err("Unknown CNC material".into()),
    };
    use solid_domain::pricing::{Part,quote};
    use solid_geometry::dfm::{self,Method,Recipe};
    let part=Part::from(&metrics);
    let base=part.cnc(Method::FiveAxis,0,mat_norm)?;
    let billet_size_mm=base.stock_mm;
    let billet_vol_cm3=base.stock_cm3;
    let part_vol_cm3=metrics.volume_cm3;
    let removal_pct=round1(base.removed_percent);

    // Report the surface-area share oblique to the three principal axes.
    // A/C angles come from the measured approach, never an area average.
    let mut area=0.;
    let mut oblique=0.;
    for &[a,b,c] in &tris{
        let cr=cross3([b[0]-a[0],b[1]-a[1],b[2]-a[2]],[c[0]-a[0],c[1]-a[1],c[2]-a[2]]);
        let size=norm3(cr);
        area+=size;
        if cr.iter().all(|v|v.abs()<size*15_f64.to_radians().cos()){oblique+=size;}
    }
    let oblique_area_pct=round1(100.*oblique/area.max(1e-9));
    let setups_3axis=2;
    let cutter_r = cutter_d * 0.5;
    let mesh=tris.iter().map(|t|t.map(|p|p.map(|x|x as f32))).collect::<Vec<_>>();
    let features=dfm::corners(&mesh)?;
    let sharp_corner_count=features.sharp.len();
    let smallest=features.fillets.iter().chain(&features.holes)
        .min_by(|a,b|a.radius_mm.total_cmp(&b.radius_mm));
    let min_corner_radius_mm=if sharp_corner_count>0{0.}else{smallest.map_or(0.,|r|r.radius_mm as f64)};
    let worst_xyz=features.sharp.first().map(|e|e[0])
        .or_else(||smallest.map(|r|r.center_mm)).unwrap_or([0.;3]);
    let radius_measurement_available=sharp_corner_count>0 || smallest.is_some();
    let mut options=Vec::new();
    for (method,id,label) in [
        (Method::FiveAxis,"C-A","五轴联动 · 保留原角"),
        (Method::ThreeAxisR3,"C-B","三轴翻面 · 扩至 R3"),
        (Method::ThreeAxisPreserve,"C-C","三轴翻面 · 保留原角")
    ]{
        let recipe=Recipe::cnc(method);
        let run=if method==Method::ThreeAxisR3 && (target_r-3.).abs()>0.001{
            Err("未请求 R3，保留原角".into())
        }else{ dfm::manufacture(&mesh,recipe) };
        let mut rate=part.cnc(method,features.undersize(cutter_r as f32),mat_norm)?;
        let mut pass=false;
        let mut radii_mm=Vec::new();
        let mut inaccessible_faces=Vec::new();
        let mut clearance=None;
        let rationale=match run{
            Err(e)=>format!("待核实 · {e} · 仅按原件预估"),
            Ok((out,m))=>{
                let s=m.cnc_features.as_ref().ok_or("Missing CNC geometry report")?;
                let small=s.undersize(cutter_r as f32);
                if recipe.changes_mesh(){
                    let measured=out.iter().map(|t|t.map(|p|p.map(f64::from))).collect::<Vec<_>>();
                    let q=compute_part_metrics(&measured,&stem,"");
                    rate=Part::from(&q).cnc(method,small,mat_norm)?;
                }
                let reach=solid_geometry::mill_access::survey(&out,method,cutter_d as f32)?;
                pass=m.accessible() && small==0 && reach.passed();
                radii_mm=s.fillets.iter().map(|r|r.radius_mm).collect();
                inaccessible_faces=m.inaccessible_faces;
                let mut message=reach.description();
                if small>0 {message+=&format!(" · {small} 处需小刀或清根");}
                if !inaccessible_faces.is_empty(){message+=&format!(" · {} 面不可达",inaccessible_faces.len());}
                clearance=Some(reach);
                format!("{message} · 夹具待核")
            }
        };
        options.push(CncToolpathOption{
            option_id:id.into(),label:label.into(),recommended:false,geometry_screen_passed:pass,
            clearance,inaccessible_faces,radii_mm,axes:if method==Method::FiveAxis{5}else{3},setups:recipe.setup_count(),
            cycle_time_min:round1(rate.minute_cycle),unit_cost_cny:quote(false,rate.single_piece_cny,0.,0,batch as f64).0,
            savings_vs_5axis_cny:0.,savings_vs_keep_corner_cny:0.,batch_savings_cny:0.,rationale
        });
    }
    let winner=options.iter().filter(|o|o.geometry_screen_passed).min_by(|a,b|a.unit_cost_cny.total_cmp(&b.unit_cost_cny))
        .map(|o|o.option_id.clone());
    let reference=|i:usize|options[i].geometry_screen_passed.then_some(options[i].unit_cost_cny);
    let (five,preserve)=(reference(0),reference(2));
    for o in &mut options {
        o.recommended=winner.as_ref()==Some(&o.option_id);
        if o.geometry_screen_passed{
            o.savings_vs_5axis_cny=five.map_or(0.,|v|round2(v-o.unit_cost_cny));
            o.savings_vs_keep_corner_cny=preserve.map_or(0.,|v|round2(v-o.unit_cost_cny));
            o.batch_savings_cny=round2(o.savings_vs_5axis_cny*batch as f64);
        }
    }

    // Backwards-compatible point array for C-A. Each point is one sampled
    // ball centre. Approach strokes and collision status live on the option.
    let contacts=options[0].clearance.as_ref().map_or(&[][..],|q|q.preview.as_slice());
    let toolpath_pts_mm=contacts.iter().map(|q|q.ball_center_mm).collect();
    let (a_deg,c_deg)=contacts.first().map_or((0.,0.),|q|(q.a_deg as f64,q.c_deg as f64));

    Ok(CncToolpathReport {
        mesh_path: mesh_path.display().to_string(),
        material: mat_norm.to_string(),
        batch_qty: batch,
        bbox_size_mm: metrics.bbox_size_mm,
        billet_size_mm,
        part_vol_cm3,
        billet_vol_cm3,
        removal_pct,
        oblique_area_pct,
        setups_3axis,
        setups_5axis: 1,
        a_deg,
        c_deg,
        coaxiality_mm:None,
        toolpath_preview_only:true,
        radius_measurement_available,
        cutter_diameter_mm: cutter_d,
        enlarge_fillet_mm: target_r,
        sharp_corner_count,
        min_corner_radius_mm,
        sharp_corner_xyz_mm: worst_xyz,
        spindle_spec: format!("HSK-63A · φ{:.1} 球头刀", cutter_d),
        options,
        toolpath_pts_mm,
    })
}

// =============================================================================
// Tool 43: `sla_analyze_orientation` (ADR-17 Standalone SLA Vat Orientation)
// =============================================================================

#[path = "orientation.rs"]
mod orientation;
pub use orientation::analyze_sla_orientation;

// =============================================================================
// Tool 44: `assembly_optimize_process_mix` & Tool 45: `assembly_evaluate_dfm_delta` (ADR-18)
// =============================================================================

pub use crate::allocation::optimize_assembly_process_mix;
pub use crate::ledger::evaluate_assembly_dfm_delta;

// =============================================================================
// Geometry & Rounding Helpers
// =============================================================================

fn cross3(a: [f64; 3], b: [f64; 3]) -> [f64; 3] {
    [
        a[1] * b[2] - a[2] * b[1],
        a[2] * b[0] - a[0] * b[2],
        a[0] * b[1] - a[1] * b[0],
    ]
}

fn norm3(v: [f64; 3]) -> f64 {
    (v[0] * v[0] + v[1] * v[1] + v[2] * v[2]).sqrt()
}

fn round1(v: f64) -> f64 {
    (v * 10.0).round() / 10.0
}

fn round2(v: f64) -> f64 {
    (v * 100.0).round() / 100.0
}

#[cfg(test)]
mod tests {
    use super::*;
    use solid_ingest::assembly::{export_sm3d_v2_mm, load_universal_assembly, make_box_triangles, make_cylinder_triangles};

    #[test]
    fn demold_and_ejection_share_pull_access_including_flat_overhangs() {
        use solid_moldflow::bvh_undercut::{append_box_tris,analyze_undercut_and_ejector_mesh,TriMeshMm};
        let mut tris=vec![];
        append_box_tris(&mut tris,[0.;3],[120.,90.,2.]);
        append_box_tris(&mut tris,[0.,0.,10.],[30.,30.,12.]);
        let path=Path::new("bracket.stl");
        let d=analyze_demold_mesh(path,&tris,Some("z"),100,"al7075",1).unwrap();
        let mesh=TriMeshMm::from_tris(tris).unwrap();
        let eject=analyze_undercut_and_ejector_mesh(&mesh,"bracket.stl","bracket","z",None,None,0).unwrap();
        assert_eq!(eject.projected_undercut_area_mm2,1800.);
        assert_eq!(d.undercut_pct,round1(1800./mesh.surface_area_mm2()*100.));
        assert!(d.slider_count>0);
        assert_eq!(analyze_demold_mesh(path,&mesh.tris,Some("x"),100,"al7075",1).unwrap().slider_count,0);
    }

    #[test]
    fn v21_all_six_universal_tools_pass_closed_math_on_synthetic_stl() {
        let tmp = std::env::temp_dir().join(format!("solid_v21_stages_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&tmp);
        std::fs::create_dir_all(&tmp).unwrap();

        // Create a recessed housing meshbin with an overhang step so demold/CNC/SLA exercise real geometry
        let mut tris = make_box_triangles([90.0, 64.0, 28.0]);
        for mut t in make_box_triangles([30.0, 22.0, 12.0]) {
            for p in &mut t {
                p[0] += 28.0;
                p[2] += 18.0;
            }
            tris.push(t);
        }
        let mb = tmp.join("recessed_housing.meshbin");
        export_sm3d_v2_mm(&tris, &mb).unwrap();

        // Tool 40: mold_analyze_demold
        let dm = analyze_mold_demold(&mb, Some("z"), 1000, "al7075", 1).unwrap();
        assert!((dm.safe_draft_pct + dm.risk_draft_pct + dm.undercut_pct - 100.0).abs() <= 0.2);
        assert_eq!(dm.options.len(), 3);
        for opt in &dm.options {
            let expected = round2(opt.piece_cost_cny + opt.mold_cost_cny / 1000.0);
            assert!((opt.unit_tco_cny - expected).abs() <= 0.02);
        }
        assert_eq!(dm.ejector_pins_xy_mm.len(), 8);
        assert_eq!(dm.steel_comparison.len(), 3);
        assert_eq!(dm.cavities_comparison.len(), 2);

        // Tool 41: mold_simulate_dfm_morph
        let morph = simulate_mold_dfm_morph(&mb, 1000, 2.5, 1.5, true, 2.2, None, false).unwrap();
        assert!(!morph.geometry_verified && morph.blocked_reason.is_some());
        assert!(morph.finished_mesh_sha256.is_none());
        assert_eq!(morph.before_unit_cny,morph.after_unit_cny);
        assert!(!morph.strength_pass && !morph.strength_evaluated);
        assert!(morph.safety_factor_after.is_none() && morph.cooling_speedup_pct.is_none());
        let plate=tmp.join("plate.meshbin");
        export_sm3d_v2_mm(&make_box_triangles([58.,32.,12.]),&plate).unwrap();
        let (valid,changed)=crate::morph::preview(&plate,1000,2.5,1.5,true,2.2).unwrap();
        assert!(valid.geometry_verified,"{:?}",valid.blocked_reason);
        assert_eq!(valid.measured_floor_mm,Some(2.2));
        assert!(valid.through_open && valid.fillet_edge_count>=4);
        assert!(valid.material_savings_pct>0. && valid.max_exterior_delta_mm>0.);
        assert!(!valid.strength_pass && valid.safety_factor_after.is_none());
        assert_eq!(valid.morph_preview.iter().map(|s|s.mesh_sha256.as_ref().unwrap()).collect::<HashSet<_>>().len(),4);
        let reread=tmp.join("changed.meshbin");
        export_sm3d_v2_mm(&changed.unwrap(),&reread).unwrap();
        let price=analyze_mold_demold(&reread,Some("z"),1000,"al7075",1).unwrap();
        assert_eq!(price.options[0].unit_tco_cny,valid.after_unit_cny);
        assert_eq!(price.slider_count,valid.sliders_after);
        let noop=crate::morph::preview(&plate,1000,0.,0.,false,0.).unwrap().0;
        assert!(noop.geometry_verified);
        assert_eq!(noop.finished_mesh_sha256,Some(noop.source_mesh_sha256));
        assert_eq!(noop.material_savings_pct,0.);
        assert_eq!(noop.unit_savings_cny,0.);
        assert_eq!(morph.morph_preview.len(), 4);
        assert!((morph.mold_savings_cny - round2(morph.before_mold_cny - morph.after_mold_cny)).abs() <= 0.02);

        // Tool 42: cnc_analyze_toolpath
        let cnc = analyze_cnc_toolpath(&mb, 200, "al6061", 6.0, 3.0).unwrap();
        assert!(cnc.removal_pct > 5.0 && cnc.removal_pct < 98.0);
        assert_eq!(cnc.options.len(), 3);
        assert!(cnc.toolpath_pts_mm.len() >= 32);

        // Tool 43: sla_analyze_orientation
        let sla = analyze_sla_orientation(&mb, 200, 0.05, 2.0, "tough_engineering").unwrap();
        assert_eq!(sla.options.len(), 3);
        // The overlapping shells above leave trapped sections on all
        // three poses. Unsafe options remain available for inspection.
        assert!(sla.options.iter().all(|o|o.trapped_sections>0 && !o.recommended));
        assert!(sla.drain_holes_mm.is_empty() && sla.recommended_option_id.is_empty());
        let plain=analyze_sla_orientation(&plate,200,0.05,2.0,"tough_engineering").unwrap();
        let selected=plain.options.iter().find(|o|o.recommended).unwrap();
        assert_eq!(plain.drain_holes_mm,selected.drain_holes_mm);
        assert_eq!(selected.trapped_sections,0);
        assert!(plain.options.iter().any(|o|o.hollowed && !o.drain_holes_mm.is_empty()));
        let long=tmp.join("oversize.meshbin");
        export_sm3d_v2_mm(&make_box_triangles([230.,42.,20.]),&long).unwrap();
        assert!(analyze_sla_orientation(&long,200,0.05,2.0,"").unwrap_err().contains("No sliceable"));
        for opt in &sla.options {
            let expected_layers = (opt.tilted_height_mm / 0.05 - 1e-7).ceil().max(1.0) as u32;
            assert_eq!(opt.total_layers, expected_layers);
            assert_eq!(opt.unit_cost_cny,solid_geometry::printing::Usage::Sla{resin_cm3:opt.resin_ml}
                .unit_cny(sla.surface_area_cm2,200));
            assert!(opt.drain_holes_mm.len()<=2);
            assert!(opt.hollowed || (opt.hollow_savings_pct==0. && opt.drain_holes_mm.is_empty()));
        }

        // Tools 44 & 45 on a 3-part synthetic STL assembly
        let synth_stl = tmp.join("synth_3part.stl");
        let mut ascii = String::new();
        for (name, tlist, shift) in [
            ("cover_shell", make_box_triangles([130.0, 85.0, 40.0]), [0.0, 0.0, 20.0]),
            ("arm_mount", make_box_triangles([60.0, 24.0, 14.0]), [0.0, 0.0, 52.0]),
            ("m3_washer", make_cylinder_triangles(5.0, 1.5, 16), [12.0, 0.0, 62.0]),
        ] {
            ascii.push_str(&format!("solid {}\n", name));
            for &[a, b, c] in &tlist {
                ascii.push_str("  facet normal 0 0 1\n    outer loop\n");
                for p in [a, b, c] {
                    ascii.push_str(&format!(
                        "      vertex {:.4} {:.4} {:.4}\n",
                        p[0] + shift[0],
                        p[1] + shift[1],
                        p[2] + shift[2]
                    ));
                }
                ascii.push_str("    endloop\n  endfacet\n");
            }
            ascii.push_str(&format!("endsolid {}\n", name));
        }
        std::fs::write(&synth_stl, ascii).unwrap();

        let mut loaded = load_universal_assembly(&synth_stl, 200, &tmp.join("asm"), None).unwrap();
        let alloc = optimize_assembly_process_mix(
            &mut loaded.assembly,
            200,
            "balanced_optimal",
            Some(5000.0),
            1.8,
        ).unwrap();
        let share_sum: f64 = alloc.pareto_units.iter().map(|u| u.cost_share_pct).sum();
        assert!((share_sum - 100.0).abs() <= 0.05, "share_sum={}", share_sum);
        let unit_sum: f64 = alloc.pareto_units.iter().map(|u| u.unit_cost_cny).sum();
        assert!((unit_sum - alloc.total_unit_tco_cny).abs() <= 0.05);
        assert_eq!(alloc.tco_curves.points.len(), 8);
        assert!(alloc.safety_guardrail_pass);

        let delta = evaluate_assembly_dfm_delta(&loaded.assembly, 200, &HashSet::new()).unwrap();
        assert!((delta.pending_batch_savings_cny - round2(delta.pending_unit_savings_cny * 200.0)).abs() <= 0.05);
        assert!(delta.strength_guardrail_pass);

        let _ = std::fs::remove_dir_all(&tmp);
    }
}
