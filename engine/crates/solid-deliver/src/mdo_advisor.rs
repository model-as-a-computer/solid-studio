//! Six-criterion process allocation. Member strength and deflection use the
//! same static solve as the load display. The other criteria are estimates.
use crate::structural::{Study};
use solid_moldflow::mechanics::Programs;
use serde_json::Value;
use crate::process_deliverables::load_any_assembly_for_v24;
#[path="frontier.rs"]
mod frontier;
#[path="trace.rs"]
mod trace;
use solid_domain::{
    AssemblyGraph, MdoEliminatedOption, MdoPartAllocation, MdoProcessBucketSummary,
    MdoRecommendProcessMixReport, MdoScaleTcoPoint, PartNode, ProcessKind,
};
use solid_ingest::assembly::quote_part_options;
use solid_moldflow::bvh_undercut::{load_tri_mesh_mm, sample_wall_thickness_bvh, MeshBvh};
use std::collections::HashSet;
use std::path::Path;

fn round2(v: f64) -> f64 {
    (v * 100.0).round() / 100.0
}

fn round3(v: f64) -> f64 {
    (v * 1000.0).round() / 1000.0
}

/// Request parameters for `mdo_recommend_process_mix` (Tool 59).
#[derive(Debug, Clone)]
pub struct MdoRecommendRequest<'a> {
    pub project_dir: Option<&'a Path>,
    pub assembly_path: Option<&'a Path>,
    pub active_assembly: Option<&'a AssemblyGraph>,
    pub initial_batch: u32,
    pub scale_batch: u32,
    pub scenario_template: &'a str,
    pub load_kg: Option<f64>,
    pub min_fos: f64,
    pub surface_grade: &'a str,
    pub budget_cap_cny: Option<f64>,
    pub locked_part_ids: &'a [String],
}

struct MdoCandidateEval {
    process: ProcessKind,
    material_id: String,
    material_zh: String,
    unit_cost_cny: f64,
    tooling_cost_cny: f64,
    mass_g: f64,
    scores: [f64; 6], // [strength, detail, tolerance, tco, lead_time, defect_risk]
    composite: f64,
}

/// Resolve an `AssemblyGraph` from `project_dir`, `assembly_path`, or `active_assembly` (zero URDF requirement).
pub fn resolve_assembly_for_v30(
    project_dir: Option<&Path>,
    assembly_path: Option<&Path>,
    active_assembly: Option<&AssemblyGraph>,
    batch_qty: u32,
    cache_tag: &str,
) -> Result<(AssemblyGraph, String), String> {
    if let Some(p) = assembly_path {
        let cache = std::env::temp_dir().join(format!(
            "solid_v30_{}_{}",
            cache_tag,
            std::process::id()
        ));
        let asm = load_any_assembly_for_v24(p, batch_qty, &cache)?;
        return Ok((asm, p.display().to_string()));
    }
    if let Some(pdir) = project_dir {
        let ag = pdir.join("01_brief/assembly_graph.json");
        if ag.is_file() {
            let raw = std::fs::read(&ag)
                .map_err(|e| format!("Failed reading {}: {}", ag.display(), e))?;
            let asm: AssemblyGraph = serde_json::from_slice(&raw)
                .map_err(|e| format!("Failed parsing {}: {}", ag.display(), e))?;
            return Ok((asm, pdir.display().to_string()));
        }
        // Fallback: check if `project_dir` itself contains `.stl` / `.step` / `.urdf` / `.3mf`
        if pdir.is_dir() {
            let cache = std::env::temp_dir().join(format!(
                "solid_v30_{}_{}",
                cache_tag,
                std::process::id()
            ));
            let asm = load_any_assembly_for_v24(pdir, batch_qty, &cache)?;
            return Ok((asm, pdir.display().to_string()));
        }
    }
    if let Some(a) = active_assembly {
        return Ok((a.clone(), a.source_path.clone()));
    }
    Err("Provide 'assembly_path', 'project_dir', or load an assembly with cad_load_assembly first"
        .to_string())
}

/// Tool 59 (`ADR-20`): Compute real 6-dimension MDO process+material allocation across all 6 buckets
/// (`Mold`, `Cnc`, `SlsMjf`, `Fdm`, `Sla`, `StandardHardware`) with automatic physics elimination.
#[allow(clippy::disallowed_types, clippy::disallowed_methods)]
pub fn mdo_recommend_process_mix(
    req: &MdoRecommendRequest<'_>,
) -> Result<MdoRecommendProcessMixReport, String> {
    mdo_with_conditions(req,None,&Value::Null)
}

pub fn mdo_with_conditions(req: &MdoRecommendRequest<'_>, inputs:Option<&Programs>, rates:&Value)
    ->Result<MdoRecommendProcessMixReport,String>{
    recommend_with_pool(req,inputs,rates,&Value::Null)
}

pub fn recommend_with_pool(req:&MdoRecommendRequest<'_>, inputs:Option<&Programs>, rates:&Value, pool:&Value)
    ->Result<MdoRecommendProcessMixReport,String>{
    let allowed=crate::structural::process_pool(pool)?;
    let t0 = std::time::Instant::now();
    let initial_batch = req.initial_batch.clamp(1, 1_000_000);
    let scale_batch = req.scale_batch.max(initial_batch).clamp(1, 1_000_000);
    let scenario = normalize_mdo_scenario(req.scenario_template);
    let surface_grade = normalize_surface_grade(req.surface_grade);
    let min_fos = req.min_fos;
    let load_kg = req.load_kg.unwrap_or(match scenario {
        "cantilever_load" | "torque_drive" => 1.0,
        "drop_enclosure" => 0.6,
        "precision_optical" => 0.25,
        _ => 0.8,
    });

    let (asm, source_path) = resolve_assembly_for_v30(
        req.project_dir,
        req.assembly_path,
        req.active_assembly,
        initial_batch,
        "mdo",
    )?;

    let study=Study::run(&asm,inputs,load_kg*9.81,min_fos,true)?;
    if let Some((part,reason))=study.errors.iter().next() {
        let rejected=study.errors.len();
        let examples=study.errors.keys().take(4).cloned().collect::<Vec<_>>().join("、");
        return Err(format!("{rejected} 件未完成静载校核 · {part} · {reason}。请复核 {examples}"));
    }
    let locked_set: HashSet<String> = req
        .locked_part_ids
        .iter()
        .map(|s| s.trim().to_ascii_lowercase())
        .filter(|s| !s.is_empty())
        .collect();

    // Weights across the 6 dimensions: [strength, detail, tolerance, tco, lead_time, defect_risk]
    let weights: [f64; 6] = match scenario {
        "cantilever_load" => [0.28, 0.10, 0.15, 0.24, 0.08, 0.15],
        "torque_drive" => [0.26, 0.10, 0.24, 0.20, 0.08, 0.12],
        "precision_optical" => [0.12, 0.28, 0.28, 0.14, 0.06, 0.12],
        "drop_enclosure" => [0.22, 0.18, 0.12, 0.26, 0.08, 0.14],
        _ => [0.22, 0.15, 0.16, 0.25, 0.10, 0.12],
    };

    if locked_set.iter().any(|id|!asm.parts.iter().any(|p|p.part_id.eq_ignore_ascii_case(id))) {
        return Err("Unknown locked part".into());
    }
    if req.budget_cap_cny.is_some_and(|cap|!cap.is_finite() || cap<=0. || cap>1e10_f64) {
        return Err("Budget must be a positive amount per unit".into());
    }
    let mut dim_sum=[0.0_f64;6];
    let locked_count=locked_set.len();
    let mut candidates=Vec::new();
    for p in &asm.parts {
        let pinned=locked_set.contains(&p.part_id.to_ascii_lowercase());
        let (wall,feature)=extract_part_wall_and_feature_mm(p);
        let mut alternatives=Vec::new();
        let procs=if p.metrics.is_tiny_hardware {vec![ProcessKind::StandardHardware]}
            else if pinned {
                if !allowed.contains(&p.assigned_process){return Err(format!("{} 的锁定工艺不在求解池内",p.part_id));}
                vec![p.assigned_process]
            }else{allowed.clone()};
        for process in procs {
            let row=evaluate_part_mdo(p,pinned,process,wall,feature,initial_batch,scale_batch,
                scenario,&study,rates,min_fos,surface_grade,&weights);
            alternatives.push(row);
        }
        candidates.push(alternatives);
    }
    let solution=frontier::solve(&asm,&study,candidates,req.budget_cap_cny)?;
    let part_allocs=solution.parts;
    for alloc in &part_allocs {
        dim_sum[0] += alloc.score_strength;
        dim_sum[1] += alloc.score_detail;
        dim_sum[2] += alloc.score_tolerance;
        dim_sum[3] += alloc.score_tco;
        dim_sum[4] += alloc.score_lead_time;
        dim_sum[5] += alloc.score_defect_risk;
    }

    // Closed-sum 6-color process buckets
    let order = [
        ProcessKind::Mold,
        ProcessKind::Cnc,
        ProcessKind::SlsMjf,
        ProcessKind::Fdm,
        ProcessKind::Sla,
        ProcessKind::StandardHardware,
    ];
    let total_unit_cost: f64 = round2(part_allocs.iter().map(|p| p.unit_cost_cny).sum());
    let total_capex: f64 = round2(part_allocs.iter().map(|p| p.tooling_cost_cny).sum());

    let mut buckets: Vec<MdoProcessBucketSummary> = Vec::with_capacity(6);
    for pk in order {
        let p_in: Vec<&MdoPartAllocation> = part_allocs
            .iter()
            .filter(|a| a.chosen_process == pk)
            .collect();
        let u_cost = round2(p_in.iter().map(|a| a.unit_cost_cny).sum());
        let t_cost = round2(p_in.iter().map(|a| a.tooling_cost_cny).sum());
        let share = if total_unit_cost > 1e-6 {
            round2((u_cost / total_unit_cost) * 100.0)
        } else {
            0.0
        };
        buckets.push(MdoProcessBucketSummary {
            process: pk,
            label_zh: pk.display_zh().to_string(),
            color_hex: pk.color_hex().to_string(),
            rgba: pk.rgba(),
            part_count: p_in.len(),
            unit_cost_cny: u_cost,
            cost_share_pct: share,
            tooling_cost_cny: t_cost,
        });
    }

    // Volume ramp scale TCO curve from initial_batch -> scale_batch
    let mut curve_batches = vec![50u32, initial_batch, ((initial_batch + scale_batch) / 2).max(1), scale_batch, 5000u32];
    curve_batches.sort_unstable();
    curve_batches.dedup();
    let mut scale_tco_curve = Vec::with_capacity(curve_batches.len());
    for bq in curve_batches {
        let mut sum_u = 0.0_f64;
        let mut sum_cap = 0.0_f64;
        for (p, alloc) in asm.parts.iter().zip(part_allocs.iter()) {
            let (_, opts) = quote_part_options(&p.metrics, bq);
            if let Some((piece,tool))=crate::release::quoted_price(rates,&p.part_id,alloc.chosen_process,bq) {
                sum_u+=piece;
                sum_cap+=tool;
            }else if let Some(q) = opts.iter().find(|o| o.process == alloc.chosen_process) {
                sum_u += q.unit_cost_cny;
                sum_cap += q.tooling_cost_cny;
            }
        }
        scale_tco_curve.push(MdoScaleTcoPoint {
            batch_qty: bq,
            unit_cost_cny: round2(sum_u),
            total_capex_cny: round2(sum_cap),
        });
    }

    let n_parts = part_allocs.len().max(1) as f64;
    let dim_averages_6 = [
        round2(dim_sum[0] / n_parts),
        round2(dim_sum[1] / n_parts),
        round2(dim_sum[2] / n_parts),
        round2(dim_sum[3] / n_parts),
        round2(dim_sum[4] / n_parts),
        round2(dim_sum[5] / n_parts),
    ];
    let overall_composite_score = round2(
        part_allocs.iter().map(|p| p.composite_score).sum::<f64>() / n_parts,
    );
    let budget_pass = req
        .budget_cap_cny
        .map(|cap| total_unit_cost <= cap)
        .unwrap_or(true);

    let active_bucket_str = buckets
        .iter()
        .filter(|b| b.part_count > 0)
        .map(|b| format!("{} {}件(¥{:.0})", b.label_zh, b.part_count, b.unit_cost_cny))
        .collect::<Vec<_>>()
        .join(" + ");
    let summary_zh = format!(
        "「{}」（共 {} 件，锁定 {} 件）在 {} 工况（{:.2} kg / FoS≥{:.1}× / {} 外观，首批 {} → 放量 {} 台）完成 6 维 MDO 选型：{} = **¥{:.2}/台**（前置模费 ¥{:.0}，6 维综合分 {:.1}/100{}）。",
        asm.assembly_name,
        part_allocs.len(),
        locked_count,
        scenario,
        load_kg,
        min_fos,
        surface_grade,
        initial_batch,
        scale_batch,
        active_bucket_str,
        total_unit_cost,
        total_capex,
        overall_composite_score,
        if budget_pass { " ✓" } else { " ⚠ 超预算" }
    );

    Ok(MdoRecommendProcessMixReport {
        feasible:budget_pass,
        infeasible_reason:(!budget_pass).then(||format!("预算不足 · 最低可行单价 ¥{total_unit_cost:.2}")),
        frontier:solution.quality.iter().map(|p|[p.unit_cost_cny,p.composite_score]).collect(),
        critical_member_trace:if budget_pass {trace::capture(&asm,&study,inputs)}else{None},
        quality_frontier:solution.quality,
        stiffness_frontier:solution.stiffness,
        feasible_options:solution.feasible_options,
        sampled:solution.sampled,
        assembly_name: asm.assembly_name,
        source_path,
        initial_batch,
        scale_batch,
        scenario_template: scenario.to_string(),
        load_kg,
        min_fos,
        surface_grade: surface_grade.to_string(),
        budget_cap_cny: req.budget_cap_cny,
        total_parts: part_allocs.len(),
        locked_part_count: locked_count,
        unit_cost_cny: total_unit_cost,
        tooling_capex_cny: total_capex,
        budget_pass,
        overall_composite_score,
        dim_averages_6,
        dim_labels: vec![
            "力学强度 (含各向异性/蠕变)".to_string(),
            "几何精细度".to_string(),
            "公差兼容性".to_string(),
            "全生命周期 TCO".to_string(),
            "交付周期".to_string(),
            "缺陷可控度".to_string(),
        ],
        buckets,
        scale_tco_curve,
        parts: part_allocs,
        summary_zh,
        solve_time_ms: t0.elapsed().as_millis() as u64,
    })
}

fn extract_part_wall_and_feature_mm(p: &PartNode) -> (f64, f64) {
    let m = &p.metrics;
    let min_dim = (m.bbox_size_mm[0]
        .min(m.bbox_size_mm[1])
        .min(m.bbox_size_mm[2]) as f64)
        .max(0.0);
    // A thin part can be smaller than the nominal process minimum. Preserve its
    // measured upper bound so feasibility is evaluated on the real thickness.
    let minimum = min_dim.min(0.6);
    // Estimate wall thickness from real volume-to-surface ratio (`2 * V / A`) or BVH sampling when compact
    let vol_mm3 = (m.volume_cm3 * 1000.0).max(1.0);
    let area_mm2 = (m.surface_area_cm2 * 100.0).max(10.0);
    let geom_wall = ((2.0 * vol_mm3) / area_mm2).clamp(minimum, min_dim);

    let mp = if Path::new(&p.meshbin_path).is_file() {
        Some(Path::new(&p.meshbin_path))
    } else if Path::new(&p.source_mesh_path).is_file() {
        Some(Path::new(&p.source_mesh_path))
    } else {
        None
    };
    let (wall_mm, min_feat_mm) = if let Some(path) = mp {
        if m.tri_count <= 25_000 {
            if let Ok(mesh) = load_tri_mesh_mm(path) {
                let bvh = MeshBvh::build(&mesh);
                let (w_min, w_mean, _, _) = sample_wall_thickness_bvh(&mesh, &bvh);
                (
                    w_mean.clamp(minimum, min_dim),
                    w_min.min(min_dim * 0.25).clamp(0.25, 10.0),
                )
            } else {
                (geom_wall, (geom_wall * 0.45).clamp(0.3, 8.0))
            }
        } else {
            (geom_wall, (geom_wall * 0.45).clamp(0.3, 8.0))
        }
    } else {
        (geom_wall, (geom_wall * 0.45).clamp(0.3, 8.0))
    };
    (round2(wall_mm), round3(min_feat_mm))
}

#[allow(clippy::too_many_arguments)]
fn evaluate_part_mdo(
    p: &PartNode,
    locked: bool,
    process:ProcessKind,
    est_wall_mm: f64,
    min_feature_mm: f64,
    initial_batch: u32,
    scale_batch: u32,
    scenario: &str,
    study:&Study,
    rates:&Value,
    min_fos: f64,
    surface_grade: &str,
    weights: &[f64; 6],
) -> MdoPartAllocation {
    let m = &p.metrics;
    let offers=|batch|{
        let (_,mut options)=quote_part_options(m,batch);
        for q in &mut options{
            if let Some((price,tool))=crate::release::quoted_price(rates,&p.part_id,q.process,batch) {
                q.unit_cost_cny=price;
                q.tooling_cost_cny=tool;
            }
        }
        options
    };
    let opts_init=offers(initial_batch);
    let opts_scale=offers(scale_batch);

    // Tiny standard hardware fast-path (pure geometric detection, zero name hardcoding!)
    if m.is_tiny_hardware {
        let q = opts_init
            .iter()
            .find(|o| o.process == ProcessKind::StandardHardware);
        let u_cost = q.map(|x| x.unit_cost_cny).unwrap_or(1.5);
        let mass_g = q.map(|x| x.mass_g).unwrap_or(2.0);
        return MdoPartAllocation {
            part_id: p.part_id.clone(),
            display_name: p.display_name.clone(),
            locked,
            chosen_process: ProcessKind::StandardHardware,
            chosen_material_id: "standard_cots".to_string(),
            chosen_material_zh: "外购标准紧固件 / 五金".to_string(),
            unit_cost_cny: u_cost,
            tooling_cost_cny: 0.0,
            mass_g,
            volume_cm3: round3(m.volume_cm3),
            est_wall_mm,
            min_feature_mm,
            score_strength: 95.0,
            score_detail: 92.0,
            score_tolerance: 96.0,
            score_tco: 98.0,
            score_lead_time: 98.0,
            score_defect_risk: 96.0,
            composite_score: 95.8,
            rationale_zh: format!(
                "几何体积 {:.2} cm³ 识别为标准五金/紧固件，免定制直接标准采购（¥{:.2}/件）",
                m.volume_cm3, u_cost
            ),
            eliminated: Vec::new(),
        };
    }

    let max_dim = m.bbox_size_mm[0]
        .max(m.bbox_size_mm[1])
        .max(m.bbox_size_mm[2]) as f64;
    let overhang=m.overhang_ratio as f64;
    let candidate_specs: [(ProcessKind,f64,f64);5]=[
        (ProcessKind::Mold, 0.10,56.0),
        (ProcessKind::Cnc, 0.03,74.0),
        (ProcessKind::SlsMjf, 0.15,84.0),
        (ProcessKind::Fdm, 0.25,95.0),
        (ProcessKind::Sla, 0.08,88.0),
    ];

    let mut min_blended_cost = f64::INFINITY;
    for &(pk, _, _) in &candidate_specs {
        let c0 = opts_init
            .iter()
            .find(|o| o.process == pk)
            .map(|o| o.unit_cost_cny)
            .unwrap_or(500.0);
        let c1 = opts_scale
            .iter()
            .find(|o| o.process == pk)
            .map(|o| o.unit_cost_cny)
            .unwrap_or(c0);
        let blended = 0.65 * c0 + 0.35 * c1;
        if blended < min_blended_cost {
            min_blended_cost = blended;
        }
    }
    min_blended_cost = min_blended_cost.max(1.0);

    let mut evals: Vec<MdoCandidateEval> = Vec::with_capacity(5);
    let mut eliminated: Vec<MdoEliminatedOption> = Vec::new();

    for &(pk, proc_tol_mm, lead_score) in &candidate_specs {
        let q_init = opts_init.iter().find(|o| o.process == pk);
        let q_scale = opts_scale.iter().find(|o| o.process == pk);
        let unit_cost = q_init.map(|q| q.unit_cost_cny).unwrap_or(100.0);
        let tooling = q_init.map(|q| q.tooling_cost_cny).unwrap_or(0.0);
        let solved=study.get(p,pk);
        let mat_id=solved.map_or("",|r|r.material_id.as_str());
        let mat_zh=solved.map_or("",|r|r.material_name_zh.as_str());
        let mass_g=solved.map_or(0.,|r|r.mass_g);
        let blended_cost = 0.65 * unit_cost + 0.35 * q_scale.map(|q| q.unit_cost_cny).unwrap_or(unit_cost);

        let margin=solved.map_or(0.,|r|(r.min_fos/min_fos)
            .min(r.deflection_limit_mm.unwrap_or(0.)/r.max_disp_mm.max(1e-9)));
        let s_strength=(margin*78.).clamp(0.,100.);

        // 2. Detail & surface grade score
        let fine_need = min_feature_mm < 0.85 || surface_grade == "optical";
        let s_detail = match pk {
            ProcessKind::Sla => if surface_grade == "optical" { 98.0 } else { 94.0 },
            ProcessKind::Mold => if surface_grade == "consumer" { 94.0 } else { 88.0 },
            ProcessKind::Cnc => if surface_grade == "optical" { 90.0 } else { 88.0 },
            ProcessKind::SlsMjf => if fine_need { 74.0 } else { 84.0 },
            ProcessKind::Fdm => {
                if surface_grade == "optical" {
                    28.0
                } else if surface_grade == "consumer" {
                    52.0
                } else {
                    68.0
                }
            }
            ProcessKind::StandardHardware => 90.0,
        };

        // 3. Tolerance compatibility score
        let target_tol = match scenario {
            "precision_optical" => 0.05,
            "torque_drive" => 0.06,
            "cantilever_load" => 0.12,
            _ => 0.18,
        };
        let s_tol = (100.0 - ((proc_tol_mm - target_tol).max(0.0) / 0.25) * 65.0).clamp(30.0, 100.0);

        // 4. Lifecycle TCO score (relative to best blended cost)
        let cost_ratio = (blended_cost / min_blended_cost).max(1.0);
        let s_tco = (100.0 / cost_ratio.powf(0.68)).clamp(12.0, 100.0);

        // 5. Lead time score
        let s_lead = lead_score;

        // 6. Defect risk score
        let mut s_defect: f64 = match pk {
            ProcessKind::SlsMjf => 92.0, // Powder-bed self-supporting, zero support scars
            ProcessKind::Cnc => if m.is_thin_shell { 58.0 } else { 91.0 },
            ProcessKind::Mold => if m.is_thin_shell { 86.0 } else { 80.0 },
            ProcessKind::Fdm => {
                let mut d = 76.0 - overhang * 35.0;
                if max_dim > 256.0 {
                    d -= 45.0;
                }
                d
            }
            ProcessKind::Sla => {
                let mut d = 74.0 - overhang * 18.0;
                if margin<1.5 {
                    d -= 32.0; // Long-term creep risk
                }
                if max_dim > 240.0 {
                    d -= 35.0;
                }
                d
            }
            ProcessKind::StandardHardware => 95.0,
        };
        s_defect = s_defect.clamp(15.0, 98.0);

        // Hard auto-elimination rules with crisp plain-Chinese reasons
        let mut elim: Option<String> = None;
        if let Some(problem)=study.process_limit(p,pk){
            elim=Some(problem.into());
        }else if q_init.is_none() || (!rates.is_null() &&
            crate::release::quoted_price(rates,&p.part_id,pk,initial_batch).is_none()){
            elim=Some("当前批次缺少报价".into());
        }else if let Some(r)=solved.filter(|r|r.verdict!="PASS"){
            elim=Some(format!("静载 {:.2}× / 目标 {:.2}× · 变形 {:.3} / 上限 {:.3} mm",
                  r.min_fos,min_fos,r.max_disp_mm,r.deflection_limit_mm.unwrap_or(0.)));
        }else if solved.is_none(){
            elim=Some("缺少受力校核或材料数据".into());
        } else if pk == ProcessKind::Fdm && surface_grade == "optical" {
            elim = Some("FDM 挤丝层纹粗糙，无法满足光学级表面精细度 → 淘汰".to_string());
        } else if pk == ProcessKind::Mold && initial_batch < 40 && scale_batch < 150 && blended_cost > min_blended_cost * 3.0 {
            elim = Some(format!(
                "小批量（{}/{} 台）下开模摊销过高（模费 ¥{:.0}，单价 ¥{:.1}）→ 淘汰",
                initial_batch, scale_batch, tooling, unit_cost
            ));
        } else if pk == ProcessKind::Sla && max_dim > 240.0 {
            elim = Some(format!(
                "最大尺寸 {:.0} mm 超出常规桌面光固化料槽范围且翘曲风险高 → 淘汰",
                max_dim
            ));
        }

        let scores = [
            round2(s_strength),
            round2(s_detail),
            round2(s_tol),
            round2(s_tco),
            round2(s_lead),
            round2(s_defect),
        ];
        let mut composite = 0.0;
        for i in 0..6 {
            composite += scores[i] * weights[i];
        }
        // Small geometry-alignment bonus for SLS/MJF sweet spot (50-500 units, structural/complex)
        if pk == ProcessKind::SlsMjf
            && (40..=600).contains(&initial_batch)
            && !m.is_thin_shell
            && max_dim <= 340.0
        {
            composite += 4.5;
        }
        if pk == ProcessKind::Mold && (m.is_thin_shell || max_dim > 210.0) && scale_batch >= 500 {
            composite += 6.0;
        }
        if pk == ProcessKind::Cnc && scenario == "torque_drive" && !m.is_thin_shell {
            composite += 5.0;
        }
        composite = round2(composite.clamp(0.0, 100.0));

        if let Some(ref reason) = elim {
            eliminated.push(MdoEliminatedOption {
                process: pk,
                material_id: mat_id.to_string(),
                reason_zh: reason.clone(),
            });
        }
        evals.push(MdoCandidateEval {
            process: pk,
            material_id: mat_id.to_string(),
            material_zh: mat_zh.to_string(),
            unit_cost_cny: unit_cost,
            tooling_cost_cny: tooling,
            mass_g,
            scores,
            composite,
        });
    }

    let chosen=evals.iter().find(|e|e.process==process).expect("enumerated manufacturing process");
    let rationale_zh = if locked {
        format!(
            "已锁定沿用原工艺「{}」（{}），单件 ¥{:.2}",
            chosen.process.display_zh(),
            chosen.material_zh,
            chosen.unit_cost_cny
        )
    } else {
        format!(
            "6 维评分 {:.1}/100 胜出：选定「{}」（{}），单件 ¥{:.2}（淘汰 {} 项不达标工艺）",
            chosen.composite,
            chosen.process.display_zh(),
            chosen.material_zh,
            chosen.unit_cost_cny,
            eliminated.len()
        )
    };

    MdoPartAllocation {
        part_id: p.part_id.clone(),
        display_name: p.display_name.clone(),
        locked,
        chosen_process: chosen.process,
        chosen_material_id: chosen.material_id.to_string(),
        chosen_material_zh: chosen.material_zh.to_string(),
        unit_cost_cny: chosen.unit_cost_cny,
        tooling_cost_cny: chosen.tooling_cost_cny,
        mass_g: chosen.mass_g,
        volume_cm3: round3(m.volume_cm3),
        est_wall_mm,
        min_feature_mm,
        score_strength: chosen.scores[0],
        score_detail: chosen.scores[1],
        score_tolerance: chosen.scores[2],
        score_tco: chosen.scores[3],
        score_lead_time: chosen.scores[4],
        score_defect_risk: chosen.scores[5],
        composite_score: chosen.composite,
        rationale_zh:if let Some(r)=study.get(p,process){
            format!("{rationale_zh} · 静载 {:.2}× · {:.3} mm",r.min_fos,r.max_disp_mm)
        }else{rationale_zh},
        eliminated,
    }
}

fn normalize_mdo_scenario(raw: &str) -> &'static str {
    match raw.trim().to_ascii_lowercase().as_str() {
        "drop_enclosure" | "enclosure" | "drop" => "drop_enclosure",
        "torque_drive" | "torque" | "gearbox" => "torque_drive",
        "precision_optical" | "optical" | "precision" => "precision_optical",
        "custom" => "custom",
        _ => "cantilever_load",
    }
}

fn normalize_surface_grade(raw: &str) -> &'static str {
    match raw.trim().to_ascii_lowercase().as_str() {
        "optical" | "mirror" => "optical",
        "consumer" | "cosmetic" | "cosmetic_a_class" => "consumer",
        _ => "functional",
    }
}
