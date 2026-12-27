//! Tools 62, 63 & 64 (`ADR-23` / `v3.0.0`): 3-Layer As-Manufactured Physical Fit & Yield Verification.
//!
//! - **Layer 1 (`assembly_verify_deformed_fit`)**: Applies real per-process manufacturing deformations
//!   (Mold warpage bowing, SLS PA12 shrinkage variance, FDM inner-hole shrinkage/swell, SLA cure shrinkage,
//!   CNC envelope) onto real part meshes, audits BVH/triangle clearances across mating pairs, reports exact
//!   interferences (`-mm`), loose gaps (`+mm`), 3D hotspots, and computes minimal non-datum relief offsets.
//! - **Layer 2 (`assembly_monte_carlo_yield`)**: Deterministic 1,000-trial 3D tolerance stackup sampling
//!   exact per-process `±3σ` distributions (`CNC ±0.03`, `SLA ±0.08`, `Mold ±0.10+warp`, `SLS ±0.15`, `FDM ±0.25`),
//!   emitting `pre_fix_yield_pct`, `post_fix_yield_pct`, `cpk_pre`, `cpk_post`, histogram bins & contributors.
//! - **Layer 3** audits a specified linear extraction or a generated radial
//!   inspection path. Force claims need an identified and tested snap feature.

#[path="contact_geometry.rs"]
mod geometry;
#[path="joint_sweep.rs"]
mod joint_sweep;
pub use joint_sweep::audit_joint;
#[cfg(feature="contact-dynamics")]
#[path="snap.rs"]
mod snap;
#[path="manufactured.rs"]
mod manufactured;
#[path="fit_proposal.rs"]
mod fit_proposal;
#[path="tolerance.rs"]
mod tolerance;
pub use tolerance::yield_from_fit;
#[path="drift.rs"]
pub mod drift;
use crate::bvh_undercut::{load_part_mesh, TriMeshMm};
use solid_domain::{
    AssemblyContactFitReport, AssemblyDeformedFitReport, AssemblyGraph,
    AssemblyMonteCarloYieldReport, ContactFrameAudit,
    DeformedPairAudit, ProcessKind, ToleranceContributor,
    YieldHistogramBin,
};
use std::path::Path;

fn round2(v: f64) -> f64 {
    (v * 100.0).round() / 100.0
}

fn round3(v: f64) -> f64 {
    (v * 1000.0).round() / 1000.0
}

/// Process manufacturing `±3σ` dimensional tolerance (mm) + systematic warpage/shrinkage bias (mm).
pub fn process_tolerance_3sigma_and_warp_mm(p: ProcessKind, max_span_mm: f64) -> (f64, f64) {
    let scale = (max_span_mm / 120.0).clamp(0.45, 2.2);
    match p {
        ProcessKind::Cnc => (0.03, 0.01),
        ProcessKind::StandardHardware => (0.02, 0.005),
        ProcessKind::Sla => (0.08, 0.04 * scale),
        ProcessKind::Mold => (0.10, (0.18 * scale).clamp(0.08, 0.38)),
        ProcessKind::SlsMjf => (0.15, (0.09 * scale).clamp(0.05, 0.20)),
        ProcessKind::Fdm => (0.25, (0.14 * scale).clamp(0.08, 0.28)),
    }
}

/// Extract mating/adjacent part pairs directly from real assembly geometry (zero hardcoding).
struct MatingPairInfo {
    pair_id: String,
    idx_a: usize,
    idx_b: usize,
    nominal_clearance_mm: f64,
    nominal_hotspot_mm:[f64;3],
    deformed_clearance_mm:f64,
    hotspot_mm: [f64; 3],
    weights:[f64;3],
    approximate:bool,
    unresolved:bool,
}

fn extract_mating_pairs(asm:&AssemblyGraph,meshes:&[TriMeshMm],finished:&[TriMeshMm],fields:&manufactured::Fields)
    ->Vec<MatingPairInfo>{
    let predicted=finished.iter().map(geometry::Body::new).collect::<Vec<_>>();
    let bodies=meshes.iter().map(geometry::Body::new).collect::<Vec<_>>();
    let mut pairs=Vec::new();
    for (i,pa) in asm.parts.iter().enumerate(){
        for (j,pb) in asm.parts.iter().enumerate().skip(i+1){
            // Remote pairs in a two-body input are reported as a gap, never
            // as an invented mating contact. For many parts audit neighbours.
            let bound=geometry::lower_bound(&bodies[i],&bodies[j],[0.;3],[0.;3]);
            let next=geometry::lower_bound(&predicted[i],&predicted[j],[0.;3],[0.;3]);
            if bound.min(next)>2.5 && asm.parts.len()>2 {continue;}
            let c=geometry::measure(&bodies[i],&bodies[j],[0.;3],[0.;3]);
            let d=geometry::measure(&predicted[i],&predicted[j],[0.;3],[0.;3]);
            let missing=fields[&pa.part_id].issue.is_some() || fields[&pb.part_id].issue.is_some();
            if c.clearance.min(d.clearance)>2.5 && asm.parts.len()>2 && !c.unresolved && !d.unresolved{continue;}
            pairs.push(MatingPairInfo{pair_id:format!("fit_{}_{}",pa.part_id,pb.part_id),idx_a:i,idx_b:j,
                nominal_clearance_mm:round3(c.clearance),nominal_hotspot_mm:c.hotspot,
                deformed_clearance_mm:d.clearance,hotspot_mm:d.hotspot,weights:d.weights,
                approximate:c.approximate || d.approximate,unresolved:c.unresolved || d.unresolved || missing});
        }
    }
    pairs
}

fn load_assembly_meshes(asm:&AssemblyGraph)->Result<Vec<TriMeshMm>,String>{
    asm.parts.iter().map(|p|load_part_mesh(p)
        .map_err(|e|format!("{}: {e}",p.part_id))).collect()
}

/// Tool 62 (`ADR-23` Layer 1): Deformed 3D Static Interference & Gap Audit + Optional Auto-Compensation.
#[allow(clippy::disallowed_types, clippy::disallowed_methods)]
pub fn assembly_verify_deformed_fit(
    asm: &AssemblyGraph,
    source_path: &str,
    auto_compensate: bool,
) -> Result<AssemblyDeformedFitReport, String> {
    fit_with_settings(asm,source_path,auto_compensate,None,"conformal")
}

pub fn fit_with_settings(asm:&AssemblyGraph,source_path:&str,auto_compensate:bool,
    programs:Option<&crate::mechanics::Programs>,cooling:&str)->Result<AssemblyDeformedFitReport,String>{
    study(asm,source_path,auto_compensate,programs,cooling,1000,2026_0300)
}

pub fn study(asm:&AssemblyGraph,source_path:&str,advise:bool,programs:Option<&crate::mechanics::Programs>,
    cooling:&str,trials:usize,seed:u64)->Result<AssemblyDeformedFitReport,String>{
    let start=std::time::Instant::now();
    let meshes=load_assembly_meshes(asm)?;
    let mut fit=measure(asm,source_path,&meshes,programs,cooling)?;
    if advise && !fit.pairs.is_empty(){
        match fit_proposal::trial(asm,&fit,meshes,programs,cooling,trials,seed){
            Ok(candidate)=>fit_proposal::attach(&mut fit,candidate),
            Err(note)=>fit.proposal_note=note,
        }
    }
    fit.solve_time_ms=start.elapsed().as_millis()as u64;
    Ok(fit)
}

fn measure(asm:&AssemblyGraph,source_path:&str,meshes:&[TriMeshMm],
    programs:Option<&crate::mechanics::Programs>,cooling:&str)->Result<AssemblyDeformedFitReport,String>{
    let t0 = std::time::Instant::now();
    let (mating_pairs,fields)=if meshes.len()<2{(Vec::new(),Default::default())}else{
        let (finished,fields)=manufactured::solve(asm,&meshes,programs,cooling)?;
        (extract_mating_pairs(asm,&meshes,&finished,&fields),fields)
    };

    let mut pairs: Vec<DeformedPairAudit> = Vec::with_capacity(mating_pairs.len());

    let mut clash_pre = 0usize;
    let mut loose_pre = 0usize;
    let mut worst_interference = 0.0_f64;
    let mut worst_loose = 0.0_f64;

    for mp in &mating_pairs {
        let pa = &asm.parts[mp.idx_a];
        let pb = &asm.parts[mp.idx_b];
        let def_a=fields[&pa.part_id].max_motion_mm;
        let def_b=fields[&pb.part_id].max_motion_mm;
        let deformed_clear=mp.deformed_clearance_mm;
        let hotspot=mp.hotspot_mm;
        let status = if mp.unresolved {"unresolved"} else if deformed_clear < 0.0 {
            clash_pre += 1;
            worst_interference = worst_interference.min(deformed_clear);
            "interference"
        } else if deformed_clear > 0.50 {
            loose_pre += 1;
            worst_loose = worst_loose.max(deformed_clear);
            "loose_gap"
        } else {
            "ok"
        };

        let rationale_zh=format!("{} / {} · 名义 {:+.3} mm · 预计成品 {:+.3} mm · {status}",
            pa.part_id,pb.part_id,mp.nominal_clearance_mm,deformed_clear);

        pairs.push(DeformedPairAudit {
            nominal_hotspot_mm:mp.nominal_hotspot_mm,axis_weights:mp.weights,
            approximate:mp.approximate,unresolved:mp.unresolved,
            pair_id: mp.pair_id.clone(),
            part_a: pa.part_id.clone(),
            process_a: pa.assigned_process,
            part_b: pb.part_id.clone(),
            process_b: pb.assigned_process,
            nominal_clearance_mm: round3(mp.nominal_clearance_mm),
            deformed_clearance_mm: deformed_clear,
            status: status.to_string(),
            hotspot_mm:hotspot,
            deformation_a_mm: def_a,
            deformation_b_mm: def_b,
            compensated_clearance_mm: deformed_clear,
            rationale_zh,
        });
    }

    let summary_zh=format!("{} 对 · 预计过盈 {clash_pre} · 松旷 {loose_pre} · 待复核 {} · 未修改模型",
        pairs.len(),pairs.iter().filter(|p|p.unresolved).count());

    Ok(AssemblyDeformedFitReport {
        proposal:None,proposal_note:String::new(),fields,
        assembly_name: asm.assembly_name.clone(),
        source_path: source_path.to_string(),
        pair_count: pairs.len(),
        clash_count_pre: clash_pre,
        loose_gap_count_pre: loose_pre,
        clash_count_post: clash_pre,
        loose_gap_count_post: loose_pre,
        worst_interference_mm: round3(worst_interference),
        worst_loose_gap_mm: round3(worst_loose),
        auto_compensated: false,
        pairs,
        compensations:Vec::new(),
        summary_zh,
        solve_time_ms: t0.elapsed().as_millis() as u64,
    })
}

/// Deterministic SplitMix64 PRNG for 100% reproducible Monte Carlo tolerance stackup trials.
struct SplitMix64(u64);

impl SplitMix64 {
    fn next_u64(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ (z >> 31)
    }

    fn next_f64_open(&mut self) -> f64 {
        let u = (self.next_u64() >> 11) as f64 / ((1u64 << 53) as f64);
        u.clamp(1e-12, 1.0 - 1e-12)
    }

    fn next_normal(&mut self) -> f64 {
        let u1 = self.next_f64_open();
        let u2 = self.next_f64_open();
        (-2.0 * u1.ln()).sqrt() * (2.0 * std::f64::consts::PI * u2).cos()
    }
}

/// Tool 63 (`ADR-23` Layer 2): 1,000-Run Deterministic 3D Tolerance Stackup Monte Carlo Batch Yield.
#[allow(clippy::disallowed_types, clippy::disallowed_methods)]
pub fn assembly_monte_carlo_yield(
    asm: &AssemblyGraph,
    source_path: &str,
    trials: usize,
    seed: u64,
) -> Result<AssemblyMonteCarloYieldReport, String> {
    let t0 = std::time::Instant::now();
    let fit=assembly_verify_deformed_fit(asm,source_path,false)?;
    let mut report=yield_from_fit(asm,&fit,trials,seed)?;
    report.solve_time_ms=t0.elapsed().as_millis() as u64;
    Ok(report)
}

/// Tool 64 (`ADR-23` Layer 3): Compliant Snap-Fit Force + Assembled / Exploded / `N = 24` Intermediate
/// Assembly-Insertion Path Zero-Penetration Audit + Coupled Multi-Joint Tolerance/Load Tip Drift.
#[allow(clippy::disallowed_types, clippy::disallowed_methods)]
pub fn assembly_simulate_contact_fit(
    asm: &AssemblyGraph,
    source_path: &str,
    load_kg: f64,
    intermediate_frames: usize,
) -> Result<AssemblyContactFitReport, String> {
    audit_translations(asm,source_path,load_kg,intermediate_frames,None)
}

pub fn audit_translations(
    asm:&AssemblyGraph,source_path:&str,load_kg:f64,intermediate_frames:usize,
    prescribed:Option<&std::collections::BTreeMap<String,[f64;3]>>,
)->Result<AssemblyContactFitReport,String>{
    let measured=drift::solve(asm,None,load_kg)?;
    audit_assembly(asm,source_path,load_kg,intermediate_frames,prescribed,&measured,None,None,"conformal",None)
}

/// Keep the as-imported control path alongside the prediction. A
/// contraction that removes a CAD clash can never turn that clash green.
#[allow(clippy::too_many_arguments)]
pub fn audit_assembly(
    asm:&AssemblyGraph,source:&str,load:f64,n:usize,
    prescribed:Option<&std::collections::BTreeMap<String,[f64;3]>>,measured:&drift::Measures,
    programs:Option<&crate::mechanics::Programs>,joint:Option<&str>,cooling:&str,
    static_fit:Option<&AssemblyDeformedFitReport>
)->Result<AssemblyContactFitReport,String>{
    let start=std::time::Instant::now();
    if prescribed.is_some() && joint.is_some(){return Err("Specify one motion path".into())}
    let meshes=load_assembly_meshes(asm)?;
    let run=|m:&[TriMeshMm],nominal|match joint{
        Some(name)=>joint_sweep::run(asm,source,load,n,name,measured,m),
        None=>linear_audit(asm,source,load,n,prescribed,measured,programs,m,nominal)
    };
    let mut original=run(&meshes,true)?;
    if meshes.len()<2{return Ok(original)}
    original.snap_windows = crate::snap_windows::identify(asm.parts.iter().zip(&meshes)
        .filter(|(p,_)| p.metrics.is_watertight)
        .map(|(p,m)| (p.part_id.as_str(), m)));
    if let Some(reason) = solid_domain::SnapWindow::review(&original.snap_windows) {
        original.snap_issues.push(reason);
        original.snap_comfort_pass=false;
    }
    let predicted=if let Some(fit)=static_fit{
        let mut out=Vec::new();
        for (p,m) in asm.parts.iter().zip(&meshes){
            let f=fit.fields.get(&p.part_id).ok_or("Missing manufacturing study")?;
            if f.process!=p.assigned_process || !f.valid(){original.unmodeled_members.push(p.part_id.clone());continue}
            if f.max_motion_mm>0. {
                let (triangles,_)=f.surface(&m.tris,1.)?;
                out.push(TriMeshMm::from_tris(triangles)?);
            }else{out.push(m.clone())}
        }
        out
    }else{
        let (models,fields)=manufactured::solve(asm,&meshes,programs,cooling)?;
        original.unmodeled_members=fields.into_iter().filter_map(|(id,f)|(!f.valid()).then_some(id)).collect();
        models
    };
    if original.unmodeled_members.is_empty(){
        let predicted=run(&predicted,false)?;
        original.summary_zh=format!("名义 · {} · 预计成品最小 {:+.3} mm · {}",original.summary_zh,
            predicted.min_clearance_mm,if predicted.motion_pass(){"路径通过"}else{"碰撞或需核对"});
        original.manufactured=Some(Box::new(predicted));
    }else{
        original.summary_zh.push_str(&format!(" · {} 件成品表面待核",original.unmodeled_members.len()));
    }
    original.solve_time_ms=start.elapsed().as_millis()as u64;
    Ok(original)
}

#[allow(clippy::too_many_arguments)]
fn linear_audit(
    asm:&AssemblyGraph,source_path:&str,load_kg:f64,intermediate_frames:usize,
    prescribed:Option<&std::collections::BTreeMap<String,[f64;3]>>,measured:&drift::Measures,programs:Option<&crate::mechanics::Programs>,meshes:&[TriMeshMm],nominal:bool,
)->Result<AssemblyContactFitReport,String>{
    let t0 = std::time::Instant::now();
    if let Some(shifts)=prescribed {
        if shifts.len()!=asm.parts.len() || asm.parts.iter().any(|p|
            shifts.get(&p.part_id).is_none_or(|q|q.iter().any(|v|!v.is_finite()))){
            return Err("A linear path requires exactly one translation in mm per part".into());
        }
    }
    let n_inter = intermediate_frames.clamp(8, 48);
    if !load_kg.is_finite() || load_kg<0. {return Err("Expected a nonnegative motion load".into());}
    let load=load_kg;

    let bodies=meshes.iter().map(geometry::Body::new).collect::<Vec<_>>();
    #[cfg(not(feature="contact-dynamics"))]
    let (snap_fits,snap_issues)={let _=(programs,nominal); (Vec::<solid_domain::SnapFitForceResult>::new(),Vec::<String>::new())};
    #[cfg(feature="contact-dynamics")]
    let (snap_fits,snap_issues)=if nominal{snap::measure(asm,meshes,&bodies,programs)}else{Default::default()};
    let mean_insertion_force_n=snap_fits.iter().map(|s|s.insertion_force_n).sum::<f64>()/snap_fits.len().max(1)as f64;
    let snap_comfort_pass=snap_issues.is_empty() && !snap_fits.is_empty() &&
        snap_fits.iter().all(|s|s.in_comfort_band && s.max_strain_pct<s.elastic_limit_pct);
    let asm_c = [
        0.5 * (asm.bbox_min_mm[0] + asm.bbox_max_mm[0]) as f64,
        0.5 * (asm.bbox_min_mm[1] + asm.bbox_max_mm[1]) as f64,
        0.5 * (asm.bbox_min_mm[2] + asm.bbox_max_mm[2]) as f64,
    ];
    let asm_span = ((asm.bbox_max_mm[0] - asm.bbox_min_mm[0]).max(10.0) as f64)
        .max((asm.bbox_max_mm[1] - asm.bbox_min_mm[1]) as f64)
        .max((asm.bbox_max_mm[2] - asm.bbox_min_mm[2]) as f64);

    // Without a prescribed stroke this is a radial inspection path, not an
    // inferred kinematic joint or a validated assembly sequence.
    let mut extract_vecs: Vec<([f64; 3], f64)> = Vec::with_capacity(asm.parts.len());
    for (idx, p) in asm.parts.iter().enumerate() {
        if let Some(shifts)=prescribed {
            extract_vecs.push((shifts[&p.part_id],1.));
            continue;
        }
        let mut dir = [
            p.metrics.centroid_mm[0] as f64 - asm_c[0],
            p.metrics.centroid_mm[1] as f64 - asm_c[1],
            p.metrics.centroid_mm[2] as f64 - asm_c[2],
        ];
        let len = (dir[0] * dir[0] + dir[1] * dir[1] + dir[2] * dir[2]).sqrt();
        if len > 1e-3 {
            dir[0] /= len;
            dir[1] /= len;
            dir[2] /= len;
        } else {
            // Deterministic orthogonal fallback for concentric parts
            dir = match idx % 3 {
                0 => [0.0, 0.0, 1.0],
                1 => [1.0, 0.0, 0.0],
                _ => [0.0, 1.0, 0.0],
            };
        }
        // Stagger the strokes. Continuous checks below still test for crossings.
        let dist = (asm_span * (0.28 + 0.14 * (idx as f64 % 4.0))).clamp(22.0, 160.0);
        extract_vecs.push((dir, dist));
    }

    let translations=extract_vecs.iter().map(|(dir,dist)|dir.map(|v|v*dist)).collect::<Vec<_>>();
    let mut first_contact_ratio=None;
    let mut first_contact_pair=None;
    let total_frames = n_inter + 2; // Frame 0 = assembled, 1..=N = intermediate sweep, N+1 = exploded
    let mut frames: Vec<ContactFrameAudit> = Vec::with_capacity(total_frames);
    let mut global_min_clearance = f64::INFINITY;
    let mut every_frame_zero_penetration = true;

    for f in 0..total_frames {
        let ratio = (f as f64) / ((total_frames - 1) as f64);
        let phase = if f == 0 {
            "assembled"
        } else if f + 1 == total_frames {
            if prescribed.is_some(){"end"}else{"exploded"}
        } else {
            "insertion_sweep"
        };

        let shifts=extract_vecs.iter().map(|(dir,dist)|dir.map(|v|v*dist*ratio)).collect::<Vec<_>>();
        let mut unresolved_pairs=0;
        let mut frame_min_clear = f64::INFINITY;
        let mut frame_pens = 0usize;
        let mut worst_pair = "none".to_string();
        let mut pair=None;
        let mut hotspot_mm=None;
        let mut approximate=false;

        let mut checks=Vec::new();
        for i in 0..asm.parts.len(){
            for j in i+1..asm.parts.len(){
                let bound=geometry::lower_bound(&bodies[i],&bodies[j],shifts[i],shifts[j]);
                checks.push((bound,i,j));
            }
        }
        checks.sort_unstable_by(|a,b|a.0.total_cmp(&b.0).then(a.1.cmp(&b.1)).then(a.2.cmp(&b.2)));
        for (bound,i,j) in checks{
                if bound>0. && bound>=frame_min_clear{break;}
                let c=geometry::measure(&bodies[i],&bodies[j],shifts[i],shifts[j]);
                if f==0 && (c.unresolved || c.clearance<0.) && first_contact_ratio.is_none(){
                    first_contact_ratio=Some(0.);
                    first_contact_pair=Some([asm.parts[i].part_id.clone(),asm.parts[j].part_id.clone()]);
                }
                let eff_clear=c.clearance;
                if c.unresolved {unresolved_pairs+=1;every_frame_zero_penetration=false;}
                if eff_clear < -0.00001 {
                    frame_pens+=1;
                    every_frame_zero_penetration=false;
                }
                if eff_clear < frame_min_clear {
                    frame_min_clear = eff_clear;
                    pair=Some([asm.parts[i].part_id.clone(),asm.parts[j].part_id.clone()]);
                    hotspot_mm=Some(c.hotspot);
                    approximate=c.approximate;
                    worst_pair = format!("{} ↔ {}", asm.parts[i].part_id, asm.parts[j].part_id);
                }
        }
        if !frame_min_clear.is_finite() {
            frame_min_clear = 0.;
        }
        global_min_clearance = global_min_clearance.min(frame_min_clear);

        frames.push(ContactFrameAudit {
            joint_coordinate:None,hotspot_mm,pair,approximate,
            unresolved_pairs,
            frame_index: f,
            phase: phase.to_string(),
            progress_ratio: ratio,
            min_clearance_mm: round3(frame_min_clear),
            penetration_count: frame_pens,
            worst_pair,
        });
    }
    if !global_min_clearance.is_finite() {
        global_min_clearance = 0.;
    }

    if first_contact_ratio!=Some(0.){
        for i in 0..bodies.len(){
            for j in i+1..bodies.len(){
                if let Some(t)=geometry::first_contact(&bodies[i],&bodies[j],translations[i],translations[j]){
                    if first_contact_ratio.is_none_or(|previous|t<previous){
                        first_contact_ratio=Some(t);
                        first_contact_pair=Some([asm.parts[i].part_id.clone(),asm.parts[j].part_id.clone()]);
                    }
                }
            }
        }
    }

    let movement=drift::screen(asm,measured);
    let coupled_tip_drift_mm=movement.value;
    let tip_drift_limit_mm=0.50;
    let tip_drift_pass=coupled_tip_drift_mm.is_some_and(|v|v<=tip_drift_limit_mm);
    let drift_note=coupled_tip_drift_mm.map(|v|format!("估算漂移 {v:.3} mm"))
        .unwrap_or_else(||format!("漂移未验证 · 缺 {} 件静载结果",movement.missing.len()));

    every_frame_zero_penetration &= asm.parts.len()>=2;
    let continuous_path_clear=every_frame_zero_penetration && first_contact_ratio.is_none();
    let summary_zh=if asm.parts.len()<2 {"无装配运动对，路径检查不适用".into()} else {
        let path=first_contact_ratio.map(|t|format!("路径 {:.2}% 处接触或未解",100.*t))
            .unwrap_or_else(||if continuous_path_clear{"连续路径无穿透".into()}else{"路径未解".into()});
        format!("{total_frames} 帧 · {path} · 帧间隙 {global_min_clearance:.3} mm · {drift_note}")
    };

    let joints=solid_ingest::assembly::motion_joints(Path::new(&asm.source_path)).map_err(|e|e.to_string())?;
    Ok(AssemblyContactFitReport {
        manufactured:None,unmodeled_members:Vec::new(),
        joints,joint:None,intermediate_checks:0,intermediate_poses:Vec::new(),path_unresolved:frames.iter().any(|q|q.unresolved_pairs>0),
        continuous_path_clear,first_contact_ratio,first_contact_pair,
        motion_model:if prescribed.is_some(){"specified_linear_translation"}else{"radial_linear_translation"}.into(),
        translations_mm: asm.parts.iter().zip(extract_vecs.iter())
            .map(|(p, (axis, length))| (p.part_id.clone(), axis.map(|n| n * length))).collect(),
        assembly_name: asm.assembly_name.clone(),
        source_path: source_path.to_string(),
        frame_count: total_frames,
        min_clearance_mm: round3(global_min_clearance),
        every_frame_zero_penetration,
        snap_fits,snap_issues, snap_windows: Vec::new(),
        mean_insertion_force_n,
        snap_comfort_pass,
        load_kg: load,
        coupled_tip_drift_mm,
        drift_model:movement.scope.into(),
        drift_members:movement.path,
        missing_member_studies:movement.missing,
        member_displacements_mm:measured.clone(),
        tip_drift_limit_mm,
        tip_drift_pass,
        frames,
        summary_zh,
        solve_time_ms: t0.elapsed().as_millis() as u64,
    })
}
