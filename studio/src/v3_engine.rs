//! Universal Pure-Rust v3.0 Multi-Process Physics, Datum Lock, Monte Carlo Fit & ISO 2D Blueprint Engine.
//!
//! Zero product hardcoding & zero URDF assumptions:
//! Every calculation derives directly from loaded `AssemblyGraph` geometry (`.meshbin` / `TriMesh`)
//! and material physics so arbitrary `.stl`, `.stp`, `.urdf`, or `.solidproj` hardware models work identically.

use crate::cad_loader::TriMesh;
use crate::model::{AssemblyGraph, PartNode, ProcessKind};
use std::path::Path;

// =========================================================================
// ADR-20 / LD-20: 4 Universal Business Inputs -> 6-Dim Coupled Process Advisor
// =========================================================================

#[derive(serde::Serialize, serde::Deserialize, Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum LoadScenario {
    #[default]
    CantileverLoad,
    DropEnclosure,
    RotaryTorque,
    PrecisionMount,
}

impl LoadScenario {
    pub fn label(self) -> &'static str {
        match self {
            Self::CantileverLoad => "承重悬臂",
            Self::DropEnclosure => "防摔外壳",
            Self::RotaryTorque => "旋转扭矩",
            Self::PrecisionMount => "精密固定",
        }
    }

    pub fn next_cycle(self) -> Self {
        match self {
            Self::CantileverLoad => Self::DropEnclosure,
            Self::DropEnclosure => Self::RotaryTorque,
            Self::RotaryTorque => Self::PrecisionMount,
            Self::PrecisionMount => Self::CantileverLoad,
        }
    }

    pub fn default_load_kg(self) -> f32 {
        match self {
            Self::CantileverLoad => 1.0,
            Self::DropEnclosure => 1.5,
            Self::RotaryTorque => 1.2,
            Self::PrecisionMount => 0.6,
        }
    }
}

#[derive(serde::Serialize, serde::Deserialize, Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum SurfaceGrade {
    Functional,
    #[default]
    Consumer,
    OpticalFine,
}

impl SurfaceGrade {
    pub fn label(self) -> &'static str {
        match self {
            Self::Functional => "功能件",
            Self::Consumer => "消费级",
            Self::OpticalFine => "光学精面",
        }
    }

    pub fn next_cycle(self) -> Self {
        match self {
            Self::Functional => Self::Consumer,
            Self::Consumer => Self::OpticalFine,
            Self::OpticalFine => Self::Functional,
        }
    }
}

#[derive(serde::Serialize, serde::Deserialize, Clone, Debug)]
pub struct AdvisorGoalInput {
    pub first_batch: u32,
    pub scale_batch: u32,
    pub scenario: LoadScenario,
    pub load_kg: f32,
    pub target_safety: f32,
    pub surface_grade: SurfaceGrade,
    pub budget_cap_cny: f64,
    pub locked_part_ids: Vec<String>,
}

impl Default for AdvisorGoalInput {
    fn default() -> Self {
        Self {
            first_batch: 200,
            scale_batch: 2000,
            scenario: LoadScenario::CantileverLoad,
            load_kg: 1.0,
            target_safety: 2.5,
            surface_grade: SurfaceGrade::Consumer,
            budget_cap_cny: 0.0, // 0 => auto-calibrated from loaded assembly
            locked_part_ids: Vec::new(), // Greenfield default: 0 locked parts!
        }
    }
}

#[derive(Clone, Debug, Default)]
pub struct ProcessLedgerBucket {
    pub process: ProcessKind,
    pub label: String,
    pub part_count: usize,
    pub share_pct: u8,
    pub unit_cost_cny: f64,
    pub tooling_cost_cny: f64,
    pub file_format_hint: String,
}

#[derive(Clone, Debug, Default)]
pub struct ProcessAdvisorResult {
    pub dim_scores: [u8; 6], // 力学强度, 细节精度, 装配兼容, 全期成本, 交付速度, 防废品率
    pub composite_score: u8,
    pub total_parts: usize,
    pub first_batch_unit_cny: f64,
    pub scale_batch_unit_cny: f64,
    pub budget_cap_cny: f64,
    pub under_budget_cny: f64,
    pub total_tooling_cny: f64,
    pub eliminated_count: usize,
    pub elimination_lines: Vec<String>,
    pub buckets: Vec<ProcessLedgerBucket>,
    pub recommended_assignments: Vec<(String, ProcessKind)>,
}

/// Sum the actual design. The engine supplies recommendations, rejection
/// reasons and engineering scores only after a successful solve.
pub fn compute_process_advisor(graph:&AssemblyGraph,goal:&AdvisorGoalInput)->ProcessAdvisorResult {
    let batch=graph.batch_qty.max(1) as f64;
    let scale=goal.scale_batch.max(graph.batch_qty).max(1) as f64;
    let mut bucket_counts=[0usize;6];
    let mut bucket_unit=[0f64;6];
    let mut bucket_tool=[0f64;6];
    let mut scale_total_unit=0.;
    let meta: [(ProcessKind, &str, &str); 6] = [
        (ProcessKind::Mold, "注塑", "模具 STEP、STL 与工程报告"),
        (ProcessKind::Cnc, "CNC 6061 铝", "STEP 与尺寸检查图 PDF"),
        (ProcessKind::SlsMjf, "SLS 尼龙烧结", "按粉材分箱 .3mf · 抽粉检查"),
        (ProcessKind::Fdm, "FDM 熔丝", "刀路与切片 .gcode.3mf"),
        (ProcessKind::Sla, "SLA 光固化", "分层 SLD 与支撑参考 STL"),
        (ProcessKind::StandardHardware, "外购标准件", "采购 BOM 表 + A4 装配图册"),
    ];
    for p in &graph.parts {
        let Some(i)=meta.iter().position(|(proc,_,_)|*proc==p.assigned_process) else {continue;};
        let combined=graph.units.iter().any(|u|u.unit_id==p.unit_id && u.locked_indivisible && u.part_ids.len()>1);
        let (cost,tooling)=p.price_at(p.assigned_process,batch,combined);
        scale_total_unit+=p.price_at(p.assigned_process,scale,combined).0;
        bucket_counts[i]+=1;
        bucket_unit[i]+=cost;
        bucket_tool[i]+=tooling;
    }
    let mut buckets = Vec::with_capacity(6);
    for (i, (proc, lbl, fmt)) in meta.iter().enumerate() {
        let share = ((bucket_unit[i] / graph.rollup.total_unit_cost_cny.max(0.01)) * 100.0).round().clamp(0.0, 100.0) as u8;
        buckets.push(ProcessLedgerBucket {
            process: *proc,
            label: (*lbl).to_string(),
            part_count: bucket_counts[i],
            share_pct: share,
            unit_cost_cny: (bucket_unit[i] * 100.0).round() / 100.0,
            tooling_cost_cny: (bucket_tool[i]*100.).round()/100.,
            file_format_hint: (*fmt).to_string(),
        });
    }

    let first=graph.rollup.total_unit_cost_cny;
    ProcessAdvisorResult{
        total_parts:graph.parts.len(), first_batch_unit_cny:first,
        scale_batch_unit_cny:(scale_total_unit*100.).round()/100.,
        budget_cap_cny:goal.budget_cap_cny,
        under_budget_cny:if goal.budget_cap_cny>0.{goal.budget_cap_cny-first}else{0.},
        total_tooling_cny:graph.rollup.total_tooling_cny,
        buckets,
        ..Default::default()
    }
}

// =========================================================================
// ADR-21 / LD-21: Anisotropic & Creep-Aware Reverse Wall & Rib Sizing
// =========================================================================

#[derive(Clone, Debug, Default)]
pub struct WallSizingOption {
    pub modeled:Option<std::sync::Arc<WallPreview>>,
    pub process: ProcessKind,
    pub material_label: String,
    pub badge_text: String,
    pub wall_mm: f32,
    pub rib_count: u8,
    pub rib_thick_mm: f32,
    pub mass_g: f32,
    pub safety_factor: f32,
    pub deflection_mm: f32,
    pub unit_cost_cny: f64,
    pub eliminated: bool,
    pub recommended: bool,
    pub note: String,
}

#[derive(Debug)]
pub struct WallPreview {
    pub mesh:Vec<solid_geometry::Triangle>,
    pub verified:solid_domain::WallVerification,
    pub boundary:solid_moldflow::mechanics::Case,
}
#[derive(Clone, Debug, Default)]
pub struct WallSizingResult {
    pub fixed:String,
    pub loaded:String,
    pub axis:String,
    pub revision:String,
    pub part_id: String,
    pub part_name: String,
    pub load_kg: f32,
    pub target_safety: f32,
    pub max_deflection_mm: f32,
    pub orig_wall_mm: f32,
    pub orig_safety: f32,
    pub orig_deflection_mm: f32,
    pub fdm_original_fos: [f32;2],
    pub fdm_original_deflection: [f32;2],
    pub fdm_flat_strength_pct: u8,
    pub fdm_flat_safety: f32,
    pub fdm_vertical_strength_pct: u8,
    pub fdm_vertical_safety: f32,
    pub selected_idx: usize,
    pub applied: bool,
    pub options: Vec<WallSizingOption>,
}

impl WallSizingResult {
    pub fn active_option(&self) -> Option<&WallSizingOption> {
        self.options.get(self.selected_idx).or_else(|| self.options.first())
    }
}

/// Empty rows until the engine has built and solved a candidate solid.
/// Defaults deliberately carry no valid result or recommendation.
pub fn wall_options_pending(part:&PartNode,load_kg:f32,target_safety:f32,max_deflection_mm:f32)->WallSizingResult{
    let options=[ProcessKind::SlsMjf,ProcessKind::Cnc,ProcessKind::Fdm,ProcessKind::Sla,ProcessKind::Mold]
        .into_iter().map(|process|WallSizingOption{
            process,material_label:process.short_tag().into(),eliminated:true,badge_text:"待求解".into(),
            ..Default::default()
        }).collect();
    WallSizingResult{part_id:part.part_id.clone(),part_name:part.display_name.clone(),load_kg,target_safety,
        max_deflection_mm,options,..Default::default()}
}

// =========================================================================
// ADR-22 / LD-22: Pure-Geometry Datum Lock + Bilateral Clearance + 3D Pins
// =========================================================================

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DatumKind {
    Shaft,
    CylindricalBore,
    MatingFlange,
    HeatSetInsertCluster,
}

#[derive(Clone, Debug)]
pub struct DetectedDatum {
    pub code: String,          // "D1", "D2", "D3"
    pub title_zh: String,      // "主配合轴承/轴孔", "壳体定位止口", "M3 热熔铜螺母柱"
    pub tolerance_spec: String,
    pub badge_zh: String,      // "已锁死" | "防滑丝"
    pub part_id: String,
    pub world_center_mm: [f32; 3],
    pub radius_mm: f32,
    pub axis: [f32; 3],
    pub kind: DatumKind,
    pub locked: bool,
}

#[derive(Clone, Debug)]
pub struct BilateralClearanceRow {
    pub pair_label: String,
    pub offset_label: String,
    pub is_brass_insert: bool,
}

#[derive(serde::Serialize, serde::Deserialize, Clone, Debug)]
pub struct SpatialCommentPin {
    pub pin_num: u32,
    pub part_id: String,
    pub part_name: String,
    /// Original hit in un-exploded assembly coordinates (millimetres).
    pub world_pos: [f32; 3],
    #[serde(default,skip_serializing_if="Option::is_none")]
    pub face_id: Option<usize>,
    #[serde(default,skip_serializing_if="Option::is_none")]
    pub region: Option<solid_geometry::Zone>,
    #[serde(default,skip_serializing_if="Option::is_none")]
    pub offset: Option<solid_geometry::Offset>,
    #[serde(default,skip_serializing_if="Option::is_none")]
    pub surface_digest:Option<String>,
    pub note: String,
    pub applied: bool,
}

#[derive(Clone, Debug, Default)]
pub struct DatumLockState {
    pub brush:solid_geometry::Region,
    pub datums: Vec<DetectedDatum>,
    pub clearance_rows: Vec<BilateralClearanceRow>,
    pub pins: Vec<SpatialCommentPin>,
    pub pin_mode_active: bool,
    pub explode_check: bool,
    pub all_locked: bool,
    pub insert_count: usize,
}

type PartMap = std::collections::HashMap<String, String>;
use serde_json::Value;

fn local_part(map: &PartMap, id: &Value) -> Option<String> {
    let id = id.as_str()?;
    map.iter().find(|(_, engine)|engine.as_str()==id).map(|(p,_)|p.clone())
}

pub fn datums_from_report(report: Option<&Value>, map: &PartMap) -> DatumLockState {
    let mut state=DatumLockState::default();
    let Some(r)=report else {return state;};
    for d in r["locked_datums"].as_array().into_iter().flatten() {
        let Some(part_id)=local_part(map,&d["part_id"]) else {continue;};
        let (Ok(center),Ok(axis))=(serde_json::from_value(d["center_mm"].clone()),
            serde_json::from_value(d["axis_dir"].clone())) else{continue;};
        let (Some(id),Some(feature))=(d["datum_id"].as_str(),d["feature_kind"].as_str()) else{continue;};
        let (kind,label)=match feature {
            "cylindrical_bearing_bore"=>(DatumKind::CylindricalBore,"轴孔"),
            "cylindrical_shaft_or_boss"=>(DatumKind::Shaft,"轴或凸台"),
            "fastener_boss_bore"=>(DatumKind::HeatSetInsertCluster,"紧固孔"),
            "planar_mating_flange_spigot"=>(DatumKind::MatingFlange,"接触面"),
            "snap_fit_engagement_ledge"=>(DatumKind::MatingFlange,"卡扣候选"),
            "coaxial_bore_shaft_mate"=>(DatumKind::MatingFlange,"同轴配合"),
            _=>continue,
        };
        let radius=d["nominal_diameter_mm"].as_f64().unwrap_or(0.) as f32 * 0.5;
        if kind==DatumKind::HeatSetInsertCluster && !d["heat_set_insert_spec"].is_null(){state.insert_count+=1;}
        state.datums.push(DetectedDatum{code:id.into(),title_zh:format!("{id} · {label}"),
            badge_zh:"候选".into(),tolerance_spec:d["iso_fit_class"].as_str().unwrap_or("").to_string(),
            part_id,world_center_mm:center,radius_mm:radius,axis,kind,locked:false});
    }
    for d in r["cross_process_offsets"].as_array().into_iter().flatten() {
        let (Some(a),Some(b),Some(delta))=(local_part(map,&d["part_a"]),local_part(map,&d["part_b"]),
            d["unilateral_offset_mm"].as_f64()) else{continue;};
        state.clearance_rows.push(BilateralClearanceRow{
            pair_label: if a==b {a} else {format!("{a} / {b}")},
            offset_label:format!("建议 {delta:+.3} mm"),
            is_brass_insert:!d["heat_set_conversion"].is_null()});
    }
    state
}

#[derive(Clone, Debug)]
pub struct FitClashPoint {
    pub hotspot_mm:Option<[f32;3]>,
    pub part_id: String,
    pub other_id: String,
    pub depth_mm: f32,
    pub desc_zh: String,
}

#[derive(Clone,Copy,Debug,Default,PartialEq,Eq)]
pub enum FitDisplay{
    Nominal,
    #[default]
    Predicted,
    Magnified,
}
#[derive(Clone, Debug, Default)]
pub struct PhysicalFitState {
    pub display:FitDisplay,
    pub fields:std::sync::Arc<std::collections::BTreeMap<String,solid_domain::fit_field::ManufacturingField>>,
    pub revision:String,
    pub nominal_ok:Option<bool>,
    pub predicted_ok:Option<bool>,
    pub measured_min:Option<f32>,
    pub hotspot:Option<[f32;3]>,
    pub unavailable:Vec<String>,
    pub loose_pairs:Vec<(String,String)>,
    pub distant:bool,
    pub joints:solid_domain::MotionCatalog,
    pub selected_joint:Option<solid_domain::MotionJoint>,
    pub trace:Vec<solid_domain::ContactFrameAudit>,
    pub refined:Vec<solid_domain::ContactFrameAudit>,
    pub path_unresolved:bool,
    pub scrubbed:bool,
    pub extra_checks:usize,
    pub compensated: bool,
    pub playing: bool,
    pub phase_t: f32,
    pub try_snap_active: bool,
    pub try_sweep_active: bool,
    pub pair_count: Option<usize>,
    pub loose_count: usize,
    pub clash_count: usize,
    pub unresolved: usize,
    pub approximate: bool,
    pub nominal_min: Option<f32>,
    pub clashes: Vec<FitClashPoint>,
    pub active_yield_pct: f32,
    pub cpk_before: f32,
    pub snap_force_n: Option<f32>,
    pub snap:Option<solid_domain::SnapFitForceResult>,
    pub snap_issue:String,
    pub snap_count:usize,
    pub snap_mode:bool,
    pub sweep_clearance_mm: f32,
    pub tip_drift_mm: f32,
    pub mc_runs: u32,
    pub histogram: Vec<(f32,u32)>,
    pub failed_samples:Vec<u32>,
    pub limiting:Option<(String,String)>,
    pub translations_mm: std::collections::HashMap<String,[f32;3]>,
    pub frames: usize,
    pub sweep_pass: bool,
    pub first_contact_ratio: Option<f32>,
    pub first_contact_pair: Option<[String;2]>,
    pub drift_pass: bool,
    pub drift_complete:bool,
    pub missing_studies:Vec<String>,
}

impl PhysicalFitState {
    pub fn yield_label(&self)->String{
        if self.mc_runs==0 {return "良率 —".into();}
        format!("估算良率 {:.1}%",self.active_yield_pct)
    }
    pub fn summary(&self)->String{
        match self.pair_count {
            None=>"装配间隙未验证".into(),
            Some(0)=>"无装配对 · 试装不适用".into(),
            Some(1) if self.distant && self.unresolved==0=>"相隔较远 · 未确认配合关系".into(),
            Some(n)=>format!("{n} 对 · 过盈 {} · 松旷 {}{}",self.clash_count,self.loose_count,
                if self.unresolved>0 {" · 未解"} else if self.approximate {" · 近似"} else {""}),
        }
    }
    pub fn gap_label(&self)->String{
        if let Some(n)=self.nominal_min{
            if self.unavailable.is_empty() && self.unresolved==0{
                if let Some(g)=self.measured_min{
                    return format!("名义 {n:+.3} · 预计成品 {g:+.3} mm")
                }
            }
            format!("名义 {n:+.3} mm · 成品待核")
        }else{"名义间隙 —".into()}
    }
    pub fn predicted(&self)->bool{
        !self.snap_mode && self.display!=FitDisplay::Nominal && !self.fields.is_empty() && self.unavailable.is_empty()
    }
    pub fn scale(&self)->f32{
        if !self.predicted(){0.}else if self.display==FitDisplay::Magnified && !self.scrubbed && !self.try_sweep_active{5.}else{1.}
    }
    pub fn path_summary(&self)->String{
        let verdict=|v|match v{Some(true)=>"通过",Some(false)=>"阻挡",None=>"待核"};
        format!("路径 · 名义 {} · 成品 {}",verdict(self.nominal_ok),verdict(self.predicted_ok))
    }
    pub fn snap_pose(&self)->Option<&solid_domain::SnapPose>{
        if !self.snap_mode{return None}
        let trace=&self.snap.as_ref()?.trace;
        trace.get((trace.len().saturating_sub(1) as f32*self.phase_t.clamp(0.,1.)).round() as usize)
    }
    pub fn frame_index(&self)->usize{
        let last=self.frames.saturating_sub(1);
        (last as f32*self.phase_t.clamp(0.,1.)).round() as usize
    }
    pub fn current_pose(&self)->Option<&solid_domain::ContactFrameAudit>{
        if self.snap_mode{return None}
        let base=self.trace.get(self.frame_index())?;
        let t=self.phase_t as f64;
        Some(self.refined.iter().fold(base,|best,f|{
            if (f.progress_ratio-t).abs()<(best.progress_ratio-t).abs(){f}else{best}
        }))
    }
    pub fn critical_pose(&self)->Option<&solid_domain::ContactFrameAudit>{
        self.trace.iter().chain(&self.refined).filter(|f|f.penetration_count>0)
            .min_by(|a,b|a.min_clearance_mm.total_cmp(&b.min_clearance_mm))
    }
    pub fn joint_value(&self)->Option<f64>{
        self.current_pose()?.joint_coordinate
    }
    pub fn joint_caption(&self)->String{
        let Some(j)=&self.selected_joint else {
            return format!("拆装路径 · {} 个活动关节",self.joints.available.len())
        };
        let q=self.joint_value().unwrap_or(0.);
        if j.kind=="prismatic"{
            format!("{} · {:.1} mm · {:.1}~{:.1} mm",j.name,q,j.lower,j.upper)
        }else{
            format!("{} · {:.1}° · {:.1}~{:.1}°",j.name,q.to_degrees(),j.lower.to_degrees(),j.upper.to_degrees())
        }
    }
    pub fn motion_label(&self)->String{
        if self.frames==0 || (self.pair_count.unwrap_or(0)==0 && self.joints.available.is_empty()){return "运动检查 —".into();}
        let path=if self.sweep_pass {"连续路径无穿透".to_string()}
            else if let Some(w)=self.critical_pose(){
                if w.progress_ratio==0.{"起点已穿透".into()}else{format!("行程 {:.2}% 穿透",100.*w.progress_ratio)}
            }
            else if let Some(t)=self.first_contact_ratio{format!("行程 {:.2}% 接触或待核",100.*t)}
            else{"路径待核".into()};
        let drift=if self.drift_complete{format!("估算漂移 {:.3} mm {}",self.tip_drift_mm,if self.drift_pass{"≤ 0.5"}else{"> 0.5"})}
            else if !self.missing_studies.is_empty(){format!("漂移未验证 · 缺 {} 件",self.missing_studies.len())}
            else{"漂移未验证".to_string()};
        format!("{} 帧 · {path} · 采样最小 {:+.3} mm · {drift}",self.frames,self.sweep_clearance_mm)
    }
}

#[cfg(test)]
pub fn fit_from_reports(fit:Option<&Value>,mc:Option<&Value>,motion:Option<&Value>,map:&PartMap)->PhysicalFitState{
    fit_reports(fit,mc,motion,map,FitDisplay::Predicted,"")
}
pub fn fit_reports(fit:Option<&Value>,mc:Option<&Value>,motion:Option<&Value>,map:&PartMap,display:FitDisplay,selected:&str)->PhysicalFitState{
    let mut f=PhysicalFitState::default();
    f.display=display;
    // A verified nominal sweep and its independent clip curves can
    // complete before the static fit study. Keep yield and measured gaps
    // unavailable until their own revision-bound reports arrive.
    let pairs=fit.and_then(|r|r["pairs"].as_array());
    f.pair_count=pairs.map(Vec::len);
    let pairs=pairs.map(Vec::as_slice).unwrap_or_default();
    if let Some(meta)=fit{
        f.revision=meta["studio_revision"].as_str().unwrap_or("").into();
        let mut fields=serde_json::from_value::<std::collections::BTreeMap<String,solid_domain::fit_field::ManufacturingField>>(meta["fields"].clone()).unwrap_or_default();
        let mut mapped=std::collections::BTreeMap::new();
        if map.len()>1 {
            for (local,engine) in map{
                if let Some(field)=fields.remove(engine).filter(|g|g.valid()){
                    mapped.insert(local.clone(),field);
                }else{f.unavailable.push(local.clone());}
            }
        }
        f.fields=std::sync::Arc::new(mapped);
    }
    if pairs.is_empty() && map.len()<2{return f;}
    let predicted=f.predicted();
    let mut worst=f64::INFINITY;
    for p in pairs {
        let (Some(a),Some(b))=(local_part(map,&p["part_a"]),local_part(map,&p["part_b"])) else{return PhysicalFitState::default();};
        let (Some(nom),Some(gap))=(p["nominal_clearance_mm"].as_f64(),p["deformed_clearance_mm"].as_f64()) else{return PhysicalFitState::default();};
        if a==b {return PhysicalFitState::default();}
        f.nominal_min=Some(f.nominal_min.unwrap_or(f32::INFINITY).min(nom as f32));
        f.approximate |= p["approximate"]==true;
        if p["unresolved"]==true {f.unresolved+=1;continue;}
        f.measured_min=Some(f.measured_min.unwrap_or(f32::INFINITY).min(gap as f32));
        let (value,at)=if predicted{(gap,"hotspot_mm")}else{(nom,"nominal_hotspot_mm")};
        let hotspot=serde_json::from_value(p[at].clone()).ok();
        if value<worst{worst=value;f.hotspot=hotspot;}
        if value<0.{
            f.clash_count+=1;
            f.clashes.push(FitClashPoint{hotspot_mm:hotspot,part_id:a.clone(),other_id:b.clone(),depth_mm:value as f32,
                desc_zh:format!("{a} / {b} · {value:+.3} mm")});
        }else if value>0.5{
            f.loose_count+=1;
            f.loose_pairs.push((a,b));
            f.distant=pairs.len()==1 && nom.min(gap)>2.5;
        }
    }
    f.clashes.sort_by(|a,b|a.depth_mm.total_cmp(&b.depth_mm));
    if let (Some(raw),Some(v))=(fit,mc){
        if let (Ok(fit),Ok(sample))=(serde_json::from_value::<solid_domain::AssemblyDeformedFitReport>(raw.clone()),
            serde_json::from_value::<solid_domain::AssemblyMonteCarloYieldReport>(v.clone())){
            if sample.matches_fit(&fit) && sample.trials>0{
                f.failed_samples=sample.histogram_bins.iter().map(|b|b.failed_trials as u32).collect();
                f.limiting=v["worst_contributors"].as_array().and_then(|c|c.first())
                    .and_then(|p|Some((local_part(map,&p["part_a"])?,local_part(map,&p["part_b"])?)));
                f.histogram=sample.histogram_bins.iter().map(|b|(b.center_mm as f32,b.pre_fix_count as u32)).collect();
                f.cpk_before=sample.cpk_pre as f32;
                f.mc_runs=sample.trials as u32;
                f.active_yield_pct=sample.pre_fix_yield_pct as f32;
            }
        }
    }
    if let Some(m)=motion {
        let Ok(report)=serde_json::from_value::<solid_domain::AssemblyContactFitReport>(m.clone()) else{return f;};
        if !report.frames_match() || (report.joint.is_none() &&
            (map.len()!=report.translations_mm.len() ||
                map.values().any(|id|!report.translations_mm.contains_key(id)))) {return f;}
        let focus=map.get(selected).map(String::as_str).unwrap_or(selected);
        f.snap_count=report.snap_fits.len();
        f.snap=report.snap_fits.iter().find(|s|s.part_id==focus || s.counterpart_id==focus)
            .or_else(||report.snap_fits.first()).cloned();
        if let Some(s)=&mut f.snap {
            for key in [&mut s.part_id,&mut s.counterpart_id] {
                if let Some((id,_))=map.iter().find(|(_,external)|*external==key){*key=id.clone();}
            }
        }
        f.snap_issue=report.snap_issues.join(" · ");
        f.joints=report.joints.clone();
        f.selected_joint=report.joint.clone();
        f.nominal_ok=(!report.path_unresolved).then(||report.motion_pass());
        f.predicted_ok=report.manufactured.as_ref().filter(|p|!p.path_unresolved).map(|p|p.motion_pass());
        f.snap_force_n=f.snap.as_ref().map(|s|s.insertion_force_n as f32);
        f.missing_studies=report.missing_member_studies.clone();
        let drift=report.coupled_tip_drift_mm.filter(|x|x.is_finite() && *x>=0.);
        f.tip_drift_mm=drift.unwrap_or_default() as f32;
        f.drift_complete=drift.is_some() && f.missing_studies.is_empty();
        f.drift_pass=f.drift_complete && report.tip_drift_pass && f.tip_drift_mm<=0.5;
        let path=if predicted{
            let Some(path)=report.manufactured.as_deref() else{return f};
            path
        }else{&report};
        f.extra_checks=path.intermediate_checks;
        f.path_unresolved=path.path_unresolved;
        f.trace=path.frames.clone();
        f.refined=path.intermediate_poses.clone();
        f.frames=path.frames.len();
        f.sweep_clearance_mm=path.min_clearance_mm as f32;
        f.first_contact_ratio=path.first_contact_ratio.filter(|n|(0.0..=1.).contains(n)).map(|v|v as f32);
        f.first_contact_pair=path.first_contact_pair.clone();
        f.sweep_pass=path.motion_pass();
        for (studio,engine) in map {
            if let Some(t)=path.translations_mm.get(engine){
                f.translations_mm.insert(studio.clone(),t.map(|x|x as f32));
            }
        }
    }
    f
}

// =========================================================================
// ADR-24 / LD-24: Live Paper-Style ISO 2D Orthographic Projection from TriMesh
// =========================================================================

#[derive(Clone, Debug)]
pub struct GuideOperation {
    pub index: usize,
    pub total: usize,
    pub revision: String,
    pub sequence: String,
    pub rows: Vec<(solid_ingest::assembly::guide::Entry, Option<solid_geometry::detail::Pair>)>,
}

#[derive(Clone, Debug, Default)]
pub struct IsoDrawingData {
    pub engine_id:String,
    pub operation:Option<std::sync::Arc<GuideOperation>>,
    pub page:usize,
    pub project_name: String,
    pub part_id: String,
    pub part_name: String,
    pub drawing_code: String,
    pub process: ProcessKind,
    pub material_spec: String,
    pub surface_finish: String,
    pub roughness_spec: String,
    pub width_mm: f32,
    pub height_mm: f32,
    pub depth_mm: f32,
    pub primary_bore_mm: f32,
    pub secondary_datum_mm: f32,
    pub batch_qty: u32,
    pub unit_cost_cny: f64,
    pub yield_label: String,
    pub bilateral_note: String,
    /// Normalized `[0..1] x [0..1]` silhouette/feature line segments projected directly from real `TriMesh`!
    pub front_edges: Vec<([f32; 2], [f32; 2])>,
    pub top_edges: Vec<([f32; 2], [f32; 2])>,
    pub section_edges: Vec<([f32; 2], [f32; 2])>,
    pub tech_notes: Vec<String>,
    pub assembly_steps: Vec<(String, String)>,
    pub details:Vec<Option<solid_geometry::detail::Detail>>,
}

/// Project ANY loaded `PartNode`'s real 3D `TriMesh` into crisp orthographic Front (X-Z), Top (X-Y),
/// and Section A-A (X-Z) 2D feature edges + auto-derived ISO dimensions & datum tolerances!
pub fn project_part_to_iso_drawing(
    project_name: &str,
    part: &PartNode,
    datums: &[DetectedDatum],
    batch_qty: u32,
    yield_label: String,
) -> IsoDrawingData {
    let sz = part.metrics.bbox_size_mm;
    let [w,d,h] = sz;
    let Some(mesh) = TriMesh::read_meshbin(Path::new(&part.meshbin_path)) else {
        return IsoDrawingData::default();
    };
    let (front_edges,top_edges,section_edges) = extract_orthographic_feature_edges(&mesh);
    if front_edges.is_empty() && top_edges.is_empty() {return IsoDrawingData::default();}
    let features=datums.iter().filter(|dt|dt.part_id==part.part_id).collect::<Vec<_>>();
    let primary_bore=features.iter().find(|d|d.kind==DatumKind::CylindricalBore)
        .map_or(0.,|d|2.*d.radius_mm);
    let mut tech_notes=vec![format!("{} · 单位 mm",part.assigned_process.short_tag())];
    for dt in &features {
        let note=if dt.tolerance_spec.starts_with("digital diameter"){
            format!("补偿后 Ø{:.3} · 待复测",dt.radius_mm*2.)
        }else{format!("{} (建议)",dt.tolerance_spec)};
        tech_notes.push(format!("{} · {note}",dt.title_zh));
    }
    let mut assembly_steps=vec![(format!("核对零件 · {}",part.part_id),
        format!("{} · {:.3} × {:.3} × {:.3} mm",part.assigned_process.short_tag(),w,d,h))];
    let mut details=vec![None];
    if !features.is_empty(){
        let triangles:Vec<_>=mesh.indices.as_chunks::<3>().0.iter()
            .map(|t|t.map(|i|mesh.positions[i as usize])).collect();
        let mut views=solid_geometry::detail::Views::new(&triangles);
        for dt in &features{
            let [x,y,z]=dt.world_center_mm;
            let detail=views.detail(dt.world_center_mm,dt.axis,dt.radius_mm);
            let check=if dt.tolerance_spec.starts_with("digital diameter"){
                format!("补偿后 Ø{:.3} mm",dt.radius_mm*2.)
            }else if dt.radius_mm>0.{
                format!("设计 Ø{:.3} · 建议 {}",dt.radius_mm*2.,dt.tolerance_spec)
            }else{format!("建议 {}",dt.tolerance_spec)};
            assembly_steps.push((format!("复测 {} · {check}",dt.title_zh),
                format!("候选位置 X {x:.3} · Y {y:.3} · Z {z:.3} mm")));
            details.push(detail);
        }
    }
    IsoDrawingData {
        project_name: project_name.to_string(),
        part_id: part.part_id.clone(),
        part_name: part.display_name.clone(),
        drawing_code: part.part_id.clone(),engine_id:part.part_id.clone(),page:0,operation:None,
        process: part.assigned_process,
        material_spec: String::new(),
        surface_finish: String::new(),
        roughness_spec: "投影预览 · mm".into(),
        width_mm:w, height_mm:h, depth_mm:d,
        primary_bore_mm:primary_bore, secondary_datum_mm:0.,
        batch_qty,
        unit_cost_cny: part.active_unit_cost(),
        yield_label,
        bilateral_note: if section_edges.is_empty() {"截面无轮廓".into()}else{"Y 中心面 · 轮廓".into()},
        front_edges,
        top_edges,
        section_edges,
        tech_notes,
        assembly_steps,details,
    }
}

type OrthoEdgeTriple = (
    Vec<([f32; 2], [f32; 2])>,
    Vec<([f32; 2], [f32; 2])>,
    Vec<([f32; 2], [f32; 2])>,
);

/// Extract real crease + silhouette edges from a `TriMesh` into normalized `[0..1]×[0..1]` 2D segments
/// for Front (X-Z), Top (X-Y), and Section A-A (X-Z) orthographic views!
fn extract_orthographic_feature_edges(mesh: &TriMesh) -> OrthoEdgeTriple {
    let (lo, hi) = mesh.bbox();
    let sx = (hi[0] - lo[0]).max(1e-3);
    let sy = (hi[1] - lo[1]).max(1e-3);
    let sz = (hi[2] - lo[2]).max(1e-3);
    let mid_y = 0.5 * (lo[1] + hi[1]);

    let norm_xz = |p: [f32; 3]| [(p[0] - lo[0]) / sx, 1.0 - (p[2] - lo[2]) / sz];
    let norm_xy = |p: [f32; 3]| [(p[0] - lo[0]) / sx, (p[1] - lo[1]) / sy];

    // Quantized edge -> adjacent face normals (detect sharp crease & silhouette edges!)
    type EdgeKey = ((i32, i32, i32), (i32, i32, i32));
    type EdgeEntry = ([f32; 3], [f32; 3], [f32; 3], Option<[f32; 3]>);
    let qpt = |p: [f32; 3]| ((p[0] * 1000.0).round() as i32, (p[1] * 1000.0).round() as i32, (p[2] * 1000.0).round() as i32);

    let tri_count = mesh.indices.len() / 3;
    let mut edge_map: std::collections::HashMap<EdgeKey, EdgeEntry> =
        std::collections::HashMap::with_capacity(tri_count.min(3200) * 2);
    let mut section_edges = Vec::with_capacity(256);

    for tri in mesh.indices.as_chunks::<3>().0 {
        let (i0, i1, i2) = (tri[0] as usize, tri[1] as usize, tri[2] as usize);
        if i0 >= mesh.positions.len() || i1 >= mesh.positions.len() || i2 >= mesh.positions.len() {
            continue;
        }
        let pts = [mesh.positions[i0], mesh.positions[i1], mesh.positions[i2]];

        // True Section A-A plane cut at `y = mid_y`!
        let mut sh = [[0.0f32; 3]; 2];
        let mut sc = 0usize;
        for &(a, b) in &[(0usize, 1usize), (1, 2), (2, 0)] {
            let da = pts[a][1] - mid_y;
            let db = pts[b][1] - mid_y;
            if (da < 0.0 && db >= 0.0) || (da >= 0.0 && db < 0.0) {
                let f = da / (da - db);
                if sc < 2 {
                    sh[sc] = [
                        pts[a][0] + f * (pts[b][0] - pts[a][0]),
                        mid_y,
                        pts[a][2] + f * (pts[b][2] - pts[a][2]),
                    ];
                    sc += 1;
                }
            }
        }
        if sc == 2 {
            let a2 = norm_xz(sh[0]);
            let b2 = norm_xz(sh[1]);
            if (b2[0] - a2[0]).hypot(b2[1] - a2[1]) > 0.000001 {
                section_edges.push((a2, b2));
            }
        }

        let e1 = [pts[1][0] - pts[0][0], pts[1][1] - pts[0][1], pts[1][2] - pts[0][2]];
        let e2 = [pts[2][0] - pts[0][0], pts[2][1] - pts[0][1], pts[2][2] - pts[0][2]];
        let cr = [
            e1[1] * e2[2] - e1[2] * e2[1],
            e1[2] * e2[0] - e1[0] * e2[2],
            e1[0] * e2[1] - e1[1] * e2[0],
        ];
        let nl = (cr[0] * cr[0] + cr[1] * cr[1] + cr[2] * cr[2]).sqrt();
        if nl < 1e-6 {
            continue;
        }
        let n = [cr[0] / nl, cr[1] / nl, cr[2] / nl];

        for &(a, b) in &[(0usize, 1usize), (1, 2), (2, 0)] {
            let ka = qpt(pts[a]);
            let kb = qpt(pts[b]);
            let key = if ka <= kb { (ka, kb) } else { (kb, ka) };
            edge_map
                .entry(key)
                .and_modify(|e| {
                    if e.3.is_none() {
                        e.3 = Some(n);
                    }
                })
                .or_insert((pts[a], pts[b], n, None));
        }
    }

    let mut front_edges = Vec::with_capacity(420);
    let mut top_edges = Vec::with_capacity(420);
    for (pa, pb, n1, n2_opt) in edge_map.into_values() {
        let is_crease = match n2_opt {
            None => true,
            Some(n2) => (n1[0] * n2[0] + n1[1] * n2[1] + n1[2] * n2[2]) < 0.80,
        };
        let is_sil_front = n2_opt.is_some_and(|n2| n1[1] * n2[1] <= 0.0 && n1[1]!=n2[1]);
        let is_sil_top = n2_opt.is_some_and(|n2| n1[2] * n2[2] <= 0.0 && n1[2]!=n2[2]);
        if is_crease || is_sil_front {
            let a = norm_xz(pa);
            let b = norm_xz(pb);
            if (b[0] - a[0]).hypot(b[1] - a[1]) > 0.000001 {
                front_edges.push((a, b));
            }
        }
        if is_crease || is_sil_top {
            let a = norm_xy(pa);
            let b = norm_xy(pb);
            if (b[0] - a[0]).hypot(b[1] - a[1]) > 0.000001 {
                top_edges.push((a, b));
            }
        }
    }

    (front_edges,top_edges,section_edges)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::cad_loader::{load_assembly_local, write_synthetic_test_assembly_stl};

    #[test]
    fn v3_engine_solves_6color_advisor_wall_sizing_datums_fit_and_2d_drawing_on_non_robot_bracket() {
        let tmp = std::env::temp_dir().join("universal_v30_non_robot_bracket.stl");
        write_synthetic_test_assembly_stl(&tmp).unwrap();
        let graph = load_assembly_local(&tmp, 200).expect("load synthetic non-robot bracket");

        // 1. ADR-20: 6-color process advisor (greenfield default: 0 locked parts!)
        let goal = AdvisorGoalInput::default();
        assert_eq!(goal.locked_part_ids.len(), 0);
        let adv = compute_process_advisor(&graph, &goal);
        assert_eq!(adv.buckets.len(), 6);
        assert_eq!(adv.total_parts, graph.parts.len());
        assert_eq!(adv.composite_score,0);
        assert!(adv.recommended_assignments.is_empty());
        assert_eq!(adv.first_batch_unit_cny,graph.rollup.total_unit_cost_cny);
        assert!((adv.buckets.iter().map(|b|b.unit_cost_cny).sum::<f64>()-adv.first_batch_unit_cny).abs()<0.005);
        assert_eq!(adv.buckets.iter().map(|b|b.part_count).sum::<usize>(),graph.parts.len());
        for b in &adv.buckets {
            assert_eq!(b.part_count,graph.parts.iter().filter(|p|p.assigned_process==b.process).count());
        }
        assert_eq!(adv.budget_cap_cny,0.0);
        assert!(adv.first_batch_unit_cny > 0.0);

        // The live bridge tests cover the solve. A new view has no evidence.
        let hero=&graph.parts[0];
        let ws=wall_options_pending(hero,1.,2.5,1.);
        assert_eq!(ws.options.len(),5);
        assert!(ws.options.iter().all(|o|o.eliminated && o.modeled.is_none() && !o.recommended));

        // An unverified model must not contain example features or a yield estimate.
        let ids=PartMap::new();
        let dl=datums_from_report(None,&ids);
        assert!(dl.datums.is_empty() && dl.clearance_rows.is_empty());
        let fit_post=fit_from_reports(None,None,None,&ids);
        assert_eq!(fit_post.mc_runs,0);
        assert_eq!(fit_post.pair_count,None);

        // 5. ADR-24: Dynamic ISO 2D orthographic blueprint projected from real mesh
        let dwg = project_part_to_iso_drawing("TestBracket", hero, &dl.datums, 200, fit_post.yield_label());
        assert!(!dwg.front_edges.is_empty());
        assert!(!dwg.top_edges.is_empty());
        assert!(!dwg.section_edges.is_empty());
        assert!(dwg.width_mm > 5.0 && dwg.height_mm > 5.0);

        let _ = std::fs::remove_file(&tmp);
    }
}
