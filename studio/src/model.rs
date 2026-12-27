//! Universal v2.1 (ADR-15..18) data model aligned with `V2_WIRE_CONTRACT.md`.
//!
//! Zero product-specific constants: every part node, manufacturing unit, 80/20 cost share,
//! log-scale TCO crossover curve, mold/CNC/SLA physical simulation metric, and extruded
//! filament bead comes purely from loaded CAD geometry or live `solid-mcp` JSON hydration.

use makepad_micro_serde::*;
use std::collections::HashMap;
use std::path::{Path, PathBuf};

#[derive(serde::Serialize, serde::Deserialize, Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash, SerJson, DeJson)]
pub enum ProcessKind {
    Mold,
    Cnc,
    SlsMjf,
    #[default]
    Fdm,
    Sla,
    StandardHardware,
}

impl ProcessKind {
    pub fn key(self) -> &'static str {
        match self {
            Self::Mold => "Mold",
            Self::Cnc => "Cnc",
            Self::SlsMjf => "SlsMjf",
            Self::Fdm => "Fdm",
            Self::Sla => "Sla",
            Self::StandardHardware => "StandardHardware",
        }
    }

    pub fn wire_key(self) -> &'static str {
        match self {
            Self::Mold => "mold",
            Self::Cnc => "cnc",
            Self::SlsMjf => "sls_mjf",
            Self::Fdm => "fdm",
            Self::Sla => "sla",
            Self::StandardHardware => "standard_hardware",
        }
    }

    pub fn next_cycle(self) -> Self {
        match self {
            Self::Mold => Self::Cnc,
            Self::Cnc => Self::SlsMjf,
            Self::SlsMjf => Self::Fdm,
            Self::Fdm => Self::Sla,
            Self::Sla => Self::Mold,
            Self::StandardHardware => Self::StandardHardware,
        }
    }

    pub fn from_str_loose(s: &str) -> Self {
        let lower = s.trim().to_ascii_lowercase();
        if lower.contains("mold") || lower.contains("注塑") || lower.contains("开模") {
            Self::Mold
        } else if lower.contains("cnc") || lower.contains("机加") || lower.contains("铝") {
            Self::Cnc
        } else if lower.contains("sls")
            || lower.contains("mjf")
            || lower.contains("尼龙")
            || lower.contains("烧结")
        {
            Self::SlsMjf
        } else if lower.contains("sla") || lower.contains("光敏") || lower.contains("树脂") {
            Self::Sla
        } else if lower.contains("standard")
            || lower.contains("hardware")
            || lower.contains("外购")
            || lower.contains("标准")
        {
            Self::StandardHardware
        } else {
            Self::Fdm
        }
    }

    pub fn short_tag(self) -> &'static str {
        match self {
            Self::Mold => "注塑",
            Self::Cnc => "CNC",
            Self::SlsMjf => "SLS",
            Self::Fdm => "FDM",
            Self::Sla => "SLA",
            Self::StandardHardware => "外购",
        }
    }

    pub fn display_label(self) -> &'static str {
        match self {
            Self::Mold => "注塑开模",
            Self::Cnc => "CNC 机加",
            Self::SlsMjf => "SLS/MJF 尼龙烧结",
            Self::Fdm => "FDM 打印",
            Self::Sla => "光敏 SLA",
            Self::StandardHardware => "外购标准件",
        }
    }

    /// Exact 6-color process palette matching LD-20:
    /// Mold #42b878 | CNC #4b8ef0 | SLS/MJF #26d0ce | FDM #e88430 | SLA #9b72ee | Standard #9ea6b5
    pub fn rgba(self) -> [f32; 4] {
        match self {
            Self::Mold => [0.259, 0.722, 0.471, 1.0],
            Self::Cnc => [0.294, 0.557, 0.941, 1.0],
            Self::SlsMjf => [0.149, 0.816, 0.808, 1.0],
            Self::Fdm => [0.910, 0.518, 0.188, 1.0],
            Self::Sla => [0.608, 0.447, 0.933, 1.0],
            Self::StandardHardware => [0.620, 0.651, 0.710, 1.0],
        }
    }

    pub fn hex_u32(self) -> u32 {
        match self {
            Self::Mold => 0x42b878,
            Self::Cnc => 0x4b8ef0,
            Self::SlsMjf => 0x26d0ce,
            Self::Fdm => 0xe88430,
            Self::Sla => 0x9b72ee,
            Self::StandardHardware => 0x9ea6b5,
        }
    }
}

#[derive(serde::Serialize, serde::Deserialize, Clone, Copy, Debug, Default, PartialEq, Eq, SerJson, DeJson)]
pub enum DecisionState {
    #[default]
    Pending,
    Exploring,
    Committed,
}

impl DecisionState {
    pub fn from_str_loose(s: &str) -> Self {
        let lower = s.trim().to_ascii_lowercase();
        if lower.contains("commit") || lower.contains("ready") || lower.contains("定型") {
            Self::Committed
        } else if lower.contains("explor") || lower.contains("权衡") {
            Self::Exploring
        } else {
            Self::Pending
        }
    }

    pub fn short_label(self) -> &'static str {
        match self {
            Self::Committed => "定型 ✓",
            Self::Exploring => "权衡中",
            Self::Pending => "待定",
        }
    }

    pub fn wire_key(self) -> &'static str {
        match self {
            Self::Committed => "committed",
            Self::Exploring => "exploring",
            Self::Pending => "pending",
        }
    }

    pub fn rgba(self) -> [f32; 4] {
        match self {
            Self::Committed => [0.259, 0.722, 0.471, 1.0],
            Self::Exploring => [0.910, 0.518, 0.188, 1.0],
            Self::Pending => [0.522, 0.549, 0.608, 1.0],
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, SerJson, DeJson)]
pub enum ColorCodeMode {
    #[default]
    Process,
    Progress,
    Material,
    CostHeatmap,
    StressHeatmap,
}

impl ColorCodeMode {
    pub fn label(self) -> &'static str {
        match self {
            Self::Process => "工艺染色",
            Self::Progress => "进展染色",
            Self::Material => "实体原色",
            Self::CostHeatmap => "按成本热力",
            Self::StressHeatmap => "受力热图",
        }
    }

    pub fn wire_key(self) -> &'static str {
        match self {
            Self::Process => "process",
            Self::Progress => "progress",
            Self::Material => "material",
            Self::CostHeatmap => "cost_heatmap",
            Self::StressHeatmap => "stress_heatmap",
        }
    }
}

// =========================================================================
// v2.3 Structural Load FEA Models (`受力热图` + 1-Click CNC Strengthening)
// =========================================================================

#[derive(Clone, Debug, Default)]
pub struct FeaPartStress {
    pub part_id: String,
    pub display_name: String,
    pub governing_stress_mpa: f32,
    pub yield_mpa: f32,
    pub min_fos: f32,
    pub stress_ratio: f32, // larger of strength and displacement utilisation
    pub tip_deflection_mm: f32,
    pub deflection_limit_mm: f32,
    pub at_risk: bool,
    pub fracture_danger: bool,
}

#[derive(Clone, Debug, Default)]
pub struct FeaAssemblySummary {
    pub revision:String,
    pub complete:bool,
    pub target:f32,
    pub note:String,
    pub load_kg: f32,
    pub parts: HashMap<String, FeaPartStress>,
    pub weakest_part_id: String,
    pub weakest_part_name: String,
    pub weakest_fos: f32,
    pub peak_stress_mpa: f32,
    pub risk_count: usize,
    pub fracture_count: usize,
    pub all_safe: bool,
}

impl FeaAssemblySummary {
    /// Explain the governing check for the highlighted component. The lowest
    /// strength factor may belong to an entirely different component.
    pub fn critical_check(&self) -> Option<String> {
        if !self.complete || self.all_safe { return None; }
        let part = self.parts.get(&self.weakest_part_id)?;
        let displacement = part.tip_deflection_mm / part.deflection_limit_mm;
        if displacement > 1. && displacement >= self.target / part.min_fos {
            Some(format!("挠度超限 · {:.3}/{:.2} mm", part.tip_deflection_mm, part.deflection_limit_mm))
        } else if part.min_fos < self.target {
            Some(format!("强度不足 · {:.2}/{:.2}×", part.min_fos, self.target))
        } else {
            None
        }
    }

    pub fn label(&self)->String{
        let version=self.revision.get(..6).unwrap_or("—");
        let value=if !self.complete {"未验证".to_string()}else{format!("{:.2}",self.weakest_fos)};
        format!("{value}/{:.2}× · {version}",self.target)
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, SerJson, DeJson)]
pub enum PeelViewMode {
    Full,
    #[default]
    Peel,
    Interior,
    Section,
}

impl PeelViewMode {
    pub fn wire_key(self) -> &'static str {
        match self {
            Self::Full => "full",
            Self::Peel => "peel",
            Self::Interior => "interior",
            Self::Section => "section",
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, SerJson, DeJson)]
pub enum BeadColorMode {
    #[default]
    Role,
    Speed,
    Flow,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, SerJson, DeJson)]
pub enum SectionAxis {
    #[default]
    X,
    Y,
    Z,
}

/// Shared by the orientation cube and unambiguous view commands. Studio
/// draws CAD (X,Y,Z) at world (X,Z,-Y), with -Y facing the front viewer.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CameraView {
    Front,
    Back,
    Top,
    Bottom,
    Right,
    Left,
    Home,
    Orthographic,
    Perspective,
}

impl CameraView {
    pub fn angles(self) -> Option<(f32, f32)> {
        use std::f32::consts::{FRAC_PI_2, PI};
        Some(match self {
            Self::Front => (0., 0.),
            Self::Back => (PI, 0.),
            Self::Top => (0., FRAC_PI_2),
            Self::Bottom => (0., -FRAC_PI_2),
            Self::Right => (FRAC_PI_2, 0.),
            Self::Left => (-FRAC_PI_2, 0.),
            Self::Home => (-0.58, 0.38),
            _ => return None,
        })
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Front => "正视图",
            Self::Back => "后视图",
            Self::Top => "俯视图",
            Self::Bottom => "仰视图",
            Self::Right => "右视图",
            Self::Left => "左视图",
            Self::Home => "初始视角",
            Self::Orthographic => "正交投影",
            Self::Perspective => "透视投影",
        }
    }
}

/// Clipping is a view preference expressed in the original CAD axes.
/// The slider spans the visible member group, independent of the camera.
#[derive(Clone, Copy, Debug, PartialEq, SerJson, DeJson)]
pub struct Section {
    pub axis: SectionAxis,
    pub ratio: f32,
    pub reverse: bool,
}

impl Default for Section {
    fn default() -> Self {
        Self { axis: SectionAxis::X, ratio: 0.5, reverse: false }
    }
}

// =========================================================================
// ADR-18 Realigned 4-Stage Axis & Global Cost-Driven Allocator Types
// =========================================================================

#[derive(serde::Serialize, serde::Deserialize, Clone, Copy, Debug, Default, PartialEq, Eq, SerJson, DeJson)]
pub enum TopStage {
    #[default]
    Import,
    Allocate,
    Adapt,
    Ship,
}

#[derive(serde::Serialize, serde::Deserialize, Clone, Copy, Debug, Default, PartialEq, Eq, SerJson, DeJson)]
pub enum GlobalStrategy {
    ZeroMold,
    #[default]
    HybridOptimal,
    AllSteel,
}

impl GlobalStrategy {
    pub fn label(self) -> &'static str {
        match self {
            Self::ZeroMold => "零开模试产",
            Self::HybridOptimal => "推荐组合",
            Self::AllSteel => "注塑优先",
        }
    }
}

/// One curve point on the log-scale TCO crossover cockpit (`50 -> 5,000 台`).
#[derive(Clone, Copy, Debug, Default)]
pub struct TcoBatchPoint {
    pub qty: u32,
    pub zero_mold_tco: f64,
    pub hybrid_alu_tco: f64,
    pub all_steel_tco: f64,
}

/// Complete dynamically computed TCO crossover model derived 100% from the loaded `AssemblyGraph`.
#[derive(Clone, Debug, Default)]
pub struct TcoAnalysis {
    pub batch_qty: u32,
    pub strategy: GlobalStrategy,
    pub points: Vec<TcoBatchPoint>,
    pub active_unit_tco_cny: f64,
    pub active_tooling_cny: f64,
    pub zero_mold_tco_at_batch: f64,
    pub hybrid_tco_at_batch: f64,
    pub steel_tco_at_batch: f64,
    pub steel_tooling_cny: f64,
    pub tooling_saved_vs_steel_cny: f64,
    pub target_budget_cny: f64,
    pub safety_factor: f32,
    pub alu_beats_zero_qty: u32,
    pub steel_beats_alu_qty: u32,
    pub steel_floor_5k_cny: f64,
    pub top2_cost_share_pct: u8,
    pub process_share_pct: [u8; 6], // Mold, Cnc, SlsMjf, Fdm, Sla, Standard
}

// =========================================================================
// ADR-17 + ADR-20..24 Five Standalone Process Stages & v3.0 Sub-Tabs
// =========================================================================

#[derive(serde::Serialize, serde::Deserialize, Clone, Copy, Debug, Default, PartialEq, Eq, SerJson, DeJson)]
pub enum AdaptSubTab {
    #[default]
    ProcessSim,
    WallSizing,
    DatumLock,
    PhysicalFit,
}

impl AdaptSubTab {
    pub fn label(self) -> &'static str {
        match self {
            Self::ProcessSim => "工艺仿真",
            Self::WallSizing => "壁厚反算",
            Self::DatumLock => "基准与公差",
            Self::PhysicalFit => "物理试装",
        }
    }
}

#[derive(serde::Serialize, serde::Deserialize, Clone, Copy, Debug, Default, PartialEq, Eq, SerJson, DeJson)]
pub enum ShipViewMode {
    #[default]
    Dual3D2D,
    AssemblyGuide,
    BomRfq,
}

impl ShipViewMode {
    pub fn label(self) -> &'static str {
        match self {
            Self::Dual3D2D => "3D + 2D 图纸",
            Self::AssemblyGuide => "A4 装配图册",
            Self::BomRfq => "BOM 询价表",
        }
    }
}

#[derive(serde::Serialize, serde::Deserialize, Clone, Copy, Debug, Default, PartialEq, Eq, SerJson, DeJson)]
pub enum AdaptProcess {
    #[default]
    Fdm,
    Mold,
    Cnc,
    Sla,
    Sls,
}

impl AdaptProcess {
    pub fn from_process_kind(k: ProcessKind) -> Self {
        match k {
            ProcessKind::Mold => Self::Mold,
            ProcessKind::Cnc => Self::Cnc,
            ProcessKind::SlsMjf => Self::Sls,
            ProcessKind::Sla => Self::Sla,
            ProcessKind::Fdm | ProcessKind::StandardHardware => Self::Fdm,
        }
    }

    pub fn to_process_kind(self) -> ProcessKind {
        match self {
            Self::Fdm => ProcessKind::Fdm,
            Self::Mold => ProcessKind::Mold,
            Self::Cnc => ProcessKind::Cnc,
            Self::Sla => ProcessKind::Sla,
            Self::Sls => ProcessKind::SlsMjf,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Fdm => "FDM",
            Self::Mold => "注塑",
            Self::Cnc => "CNC",
            Self::Sla => "SLA",
            Self::Sls => "SLS",
        }
    }
}

#[derive(Clone,Debug)]
pub struct PowderDisplay {
    pub key:String,
    pub tray:solid_moldflow::powder::Tray,
    pub active_index:usize,
    /// Chamber footprint and the selected member's anchor in the common
    /// scene frame. The camera fits the occupied region.
    pub bed_xz:[f32;4],
    pub anchor_xz:[f32;2],
    pub triangles:Vec<[[f32;3];3]>,
    pub height:f32,
    pub z_mm:[f64;2],
    pub summary:String,
    pub detail:String,
    pub ok:bool,
}

#[derive(Clone, Debug)]
pub struct SlsStageState {
    pub phase_t: f32,
    pub playing: bool,
    pub material_pa12_gf: bool,
    pub material_label: String,
    pub default_gf:bool,
    pub grades:std::collections::BTreeMap<String,bool>,
    pub preview:Option<std::sync::Arc<PowderDisplay>>,
    pub status:String,
    pub show_laser: bool,
    pub show_nesting: bool,
}

impl Default for SlsStageState {
    fn default() -> Self {
        Self {
            phase_t: 0.58,
            playing: false,
            material_pa12_gf: true,
            material_label: "PA12-GF 玻纤尼龙".to_string(),
            default_gf:true,
            grades:Default::default(),
            preview:None,
            status:"等待粉箱计算".into(),
            show_laser: true,
            show_nesting: true,
        }
    }
}

#[derive(serde::Serialize,serde::Deserialize,Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum MoldSubMode {
    #[default]
    Demold,
    DfmMorph,
    Moldflow,
    CoolingWarpage,
}

#[derive(serde::Serialize, serde::Deserialize, Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum CoolingChannelKind {
    #[default]
    Conformal,       // 随形水路 ★
    StraightDrilled, // 直钻水路 (传统基准)
}

impl CoolingChannelKind {
    pub fn label(self) -> &'static str {
        match self {
            Self::Conformal => "三维随形水路",
            Self::StraightDrilled => "传统直钻水路",
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum WarpageDisplayMode {
    Actual1x,
    #[default]
    Amplified5x, // 5× 翘曲放大 (默认，匹配 LD-19)
    Compensated, // 反变形预补偿 ✓
}

impl WarpageDisplayMode {
    pub fn label(self) -> &'static str {
        match self {
            Self::Actual1x => "1× 真实翘曲",
            Self::Amplified5x => "5× 放大对比",
            Self::Compensated => "反向位移预览",
        }
    }
}

pub use solid_ingest::resins::{find_resin_by_id, resin_catalog_50, resin_index_by_id, ResinMaterialSpec, RESIN_CATALOG_50};

pub use solid_domain::mold_inputs::MoldVariant;

#[derive(serde::Serialize, serde::Deserialize, Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum MoldSteel {
    #[default]
    Alu7075,
    P20,
    Steel718H,
}

impl MoldSteel {
    pub fn label(self) -> &'static str {
        match self {
            Self::Alu7075 => "7075 铝模",
            Self::P20 => "P20 钢模",
            Self::Steel718H => "718H 永久钢模",
        }
    }

    pub fn life_label(self) -> &'static str {
        match self {
            Self::Alu7075 => "7075 铝模 · 3k–5k 模",
            Self::P20 => "P20 钢模 · 50k 模",
            Self::Steel718H => "718H 永久钢模 · 300k+ 模",
        }
    }

    pub fn metal(self)->solid_domain::mold_inputs::ToolMetal {
        use solid_domain::mold_inputs::ToolMetal;
        match self {
            Self::Alu7075=>ToolMetal::Alu7075,
            Self::P20=>ToolMetal::P20,
            Self::Steel718H=>ToolMetal::Steel718H,
        }
    }
}

#[derive(Clone, Debug)]
pub struct MoldStageState {
    pub sub_mode: MoldSubMode,
    pub variant: MoldVariant,
    pub steel: MoldSteel,
    pub cavities: u8,
    pub phase_t: f32,
    pub playing: bool,
    pub show_cavity_core: bool,
    pub show_parting_line: bool,
    pub show_sliders: bool,
    pub show_ejectors: bool,
    pub show_draft_heatmap: bool,
    // LD-17A Mold DFM Morph 4 adaptation toggles
    pub morph_fillets: bool,
    pub morph_draft: bool,
    pub morph_pass_through: bool,
    pub morph_shell_uniform: bool,
    pub show_orig_ghost: bool,
    // ADR-19 / LD-19 v2.2 Cooling, Warpage & 50-Resin Physics Controls
    pub cooling_type: CoolingChannelKind,
    pub warpage_scale: WarpageDisplayMode,
    pub material_id: String,
    pub ejector_pin_dia_mm: f32,
    pub show_cooling_channels: bool,
    pub show_warpage_heatmap: bool,
    pub show_warpage_ghost: bool,
    pub show_ejector_stress: bool,
}

impl Default for MoldStageState {
    fn default() -> Self {
        Self {
            sub_mode: MoldSubMode::Demold,
            variant: MoldVariant::WithSliders,
            steel: MoldSteel::Alu7075,
            cavities: 1,
            phase_t: 0.68,
            playing: false,
            show_cavity_core: true,
            show_parting_line: true,
            show_sliders: true,
            show_ejectors: true,
            show_draft_heatmap: true,
            morph_fillets: false,
            morph_draft: false,
            morph_pass_through: false,
            morph_shell_uniform: false,
            show_orig_ghost: true,
            cooling_type: CoolingChannelKind::Conformal,
            warpage_scale: WarpageDisplayMode::Amplified5x,
            material_id: "pc_abs".to_string(),
            ejector_pin_dia_mm: 4.0,
            show_cooling_channels: true,
            show_warpage_heatmap: true,
            show_warpage_ghost: true,
            show_ejector_stress: true,
        }
    }
}

impl MoldStageState {
    pub fn active_resin(&self) -> &'static ResinMaterialSpec {
        find_resin_by_id(&self.material_id)
    }

    pub fn conformal(&self)->bool{
        self.cooling_type==CoolingChannelKind::Conformal
    }

    pub fn tool_price(&self,part:&PartNode,variant:MoldVariant)->f64{
        use solid_domain::mold_inputs::{base_tool,tool_price};
        let m=&part.metrics;
        tool_price(base_tool(m.bbox_size_mm,m.surface_area_cm2),self.steel.metal(),
            self.cavities,self.conformal(),variant)
    }

    pub fn budget_piece(&self,part:&PartNode)->f64{
        let resin=self.active_resin();
        let material=resin.density_g_cm3 as f64*resin.cost_cny_per_kg as f64*0.001;
        solid_domain::mold_inputs::budget_piece(part.metrics.volume_cm3,material,self.cavities)
    }

    pub fn price_part(&self,part:&mut PartNode,variant:MoldVariant,rate:Option<[f64;2]>){
        let tool=self.tool_price(part,variant);
        let price=rate.unwrap_or_else(||[self.budget_piece(part),0.]);
        part.fill_quote=None;
        part.mold_capacity=self.steel.metal().capacity(self.cavities);
        if let Some(q)=part.options.iter_mut().find(|q|q.process==ProcessKind::Mold){
            q.tooling_cost_cny=tool;
            q.mass_g=part.metrics.volume_cm3*self.active_resin().density_g_cm3 as f64;
            part.fill_quote=Some(price);
        }
    }
}

/// Populated only from a complete, revision-matched solve.
#[derive(Clone, Copy, Debug, Default)]
pub struct MoldComputedMetrics {
    pub conformal_cycle_s:f32,
    pub straight_cycle_s:f32,
    pub cycle_saved_pct:i32,
    pub punching_risk_count:u32,
    pub pin_layout_pass:bool,
    pub direct_pull_clear:bool,
    pub coolant_in_c:f32,
    pub coolant_out_c:f32,
    pub hotspot_temp_c:f32,
    pub warpage_mm:f32,
    pub tolerance_mm:f32,
    pub warpage_pass:bool,
    pub undercut_area_mm2:f32,
    pub demold_force_kn:f32,
    pub max_pin_stress_mpa:f32,
    pub whitening_risk_count:u32,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum CncSubMode {
    #[default]
    FiveAxis,
    ThreeAxisFlip,
    CollisionCheck,
}

#[derive(serde::Serialize, serde::Deserialize, Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum CncVariant {
    #[default]
    FiveAxisOneSetup, // C-A: 5 轴联动一次成型
    ThreeAxisRelaxR3, // C-B: 3 轴 2 次装夹 + 扩角 R3.0
    ThreeAxisSharp,   // C-C: 3 轴 2 次装夹 (保留尖角)
}

impl CncVariant {
    pub fn method(self)->solid_geometry::dfm::Method{
        use solid_geometry::dfm::Method;
        match self{
            Self::FiveAxisOneSetup=>Method::FiveAxis,
            Self::ThreeAxisRelaxR3=>Method::ThreeAxisR3,
            Self::ThreeAxisSharp=>Method::ThreeAxisPreserve
        }
    }
}

#[derive(Clone, Debug)]
pub struct CncStageState {
    pub reach_path: String,
    pub feature_focus: Option<usize>,
    // Only contacts on the displayed geometry may drive the spindle.
    // C-B is inspected on the original until its redesign is applied.
    pub reach: [Option<std::sync::Arc<solid_geometry::mill_access::Survey>>; 2],
    pub sub_mode: CncSubMode,
    pub variant: CncVariant,
    pub phase_t: f32,
    pub playing: bool,
    pub show_trunnion: bool,
    pub show_billet_ghost: bool,
    pub show_toolpath: bool,
    pub show_coolant: bool,
    pub show_sharp_corners: bool,
}

impl Default for CncStageState {
    fn default() -> Self {
        Self {
            reach_path:String::new(),
            feature_focus: None,
            reach:Default::default(),
            sub_mode: CncSubMode::FiveAxis,
            variant: CncVariant::FiveAxisOneSetup,
            phase_t: 0.64,
            playing: false,
            show_trunnion: true,
            show_billet_ghost: true,
            show_toolpath: true,
            show_coolant: true,
            show_sharp_corners: true,
        }
    }
}

impl CncStageState {
    pub fn survey(&self)->Option<&solid_geometry::mill_access::Survey>{
        self.reach[usize::from(self.variant!=CncVariant::FiveAxisOneSetup)].as_deref()
    }
    pub fn feature(&self) -> Option<&solid_geometry::mill_access::FeatureAccess> {
        self.survey()?.features.get(self.feature_focus?)
    }
    pub fn locate_feature(&mut self) {
        self.playing = false;
        let next = self.feature_focus.map_or(0, |i|i+1);
        self.feature_focus = self.survey().filter(|q| next<q.features.len()).map(|_|next);
    }
    pub fn pose(&self)->Option<(solid_geometry::mill_access::Contact,f32)>{
        if let Some(f) = self.feature() {
            return f.contact.map(|contact| (contact, 1.));
        }
        let motions=&self.survey()?.preview;
        let t=self.phase_t.clamp(0.,0.999999)*motions.len() as f32;
        let sample=*motions.get(t as usize)?;
        let stroke=(1.-(2.*t.fract()-1.).abs()).min(0.75)/0.75;
        // Retract fully before indexing. Pause at each inspection site.
        let fraction=stroke*stroke*(3.-2.*stroke);
        Some((sample,fraction))
    }
    pub fn compute_metrics(&self, part: &PartNode, batch_qty: u32) -> CncComputedMetrics {
        use solid_geometry::machining::{estimate,quantity_factor};
        let rate=|kind:CncVariant| estimate(kind.method(),part.metrics.bbox_size_mm,
            part.metrics.volume_cm3,part.metrics.surface_area_cm2,0,1.);
        let base=rate(CncVariant::FiveAxisOneSetup);
        let discount=quantity_factor(batch_qty as f64);
        let cost_5ax=base.single_piece_cny*discount;
        let cost_3ax_r3=rate(CncVariant::ThreeAxisRelaxR3).single_piece_cny*discount;
        let cost_3ax_sharp=rate(CncVariant::ThreeAxisSharp).single_piece_cny*discount;
        let removal_pct=base.removed_percent;

        let pose=self.pose().filter(|_|part.meshbin_path==self.reach_path);
        let (a_tilt_deg,c_rot_deg)=pose.map_or((0.,0.),|(p,_)|(p.a_deg,p.c_deg));

        CncComputedMetrics {
            cost_5ax,
            cost_3ax_r3,
            cost_3ax_sharp,
            removal_pct,
            a_tilt_deg,
            c_rot_deg,
        }
    }
}

#[derive(Clone, Copy, Debug, Default)]
pub struct CncComputedMetrics {
    pub cost_5ax: f64,
    pub cost_3ax_r3: f64,
    pub cost_3ax_sharp: f64,
    pub removal_pct: f64,
    pub a_tilt_deg: f32,
    pub c_rot_deg: f32,
}

#[derive(serde::Serialize, serde::Deserialize, Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum SlaPrinterArch {
    #[default]
    BottomUpMsla, // 桌面倒挂 MSLA (405 nm UV LCD 底部固化 + 倒挂拉升)
    TopDownLaser, // 工业激光 SLA (355 nm 振镜顶部激光扫描 + 平台下沉)
}

impl SlaPrinterArch {
    pub fn label(self) -> &'static str {
        match self {
            Self::BottomUpMsla => "桌面倒挂 MSLA",
            Self::TopDownLaser => "工业激光 SLA",
        }
    }
}

#[derive(serde::Serialize,serde::Deserialize,Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum SlaSubMode {
    #[default]
    VatPullUp,
    HollowSection,
    SupportContacts,
}

#[derive(serde::Serialize, serde::Deserialize, Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum SlaVariant {
    #[default]
    Tilt35Hollow,   // S-A: 35° 防翘曲 + 2 mm 抽壳 ★
    Tilt45Cosmetic, // S-B: 45° 极致外观面 (零前支撑)
    Flat0Solid,     // S-C: 0° 贴底实心 (高翘曲风险)
}

impl SlaVariant {
    pub const ALL: [Self; 3] = [Self::Tilt35Hollow, Self::Tilt45Cosmetic, Self::Flat0Solid];

    pub fn tilt_deg(self) -> f32 {
        match self {
            Self::Tilt35Hollow => 35.,
            Self::Tilt45Cosmetic => 45.,
            Self::Flat0Solid => 0.,
        }
    }
}

#[derive(serde::Serialize, serde::Deserialize, Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum FdmVariant {
    #[default]
    StrengthPetgCf, // F-A: 结构强化 · 0.20mm · 30% 螺旋体 ★ (PETG-CF, 4 壁)
    FastDraftPla,   // F-B: 快速验证 · 0.28mm · 15% 网格 (PLA+, 2 壁)
    FineDetail,     // F-C: 精细外观 · 0.16mm · 20% 螺旋体 + 支撑
}

#[derive(serde::Serialize, serde::Deserialize, Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum FdmFilament {
    #[default]
    PetgCf,
    PlaPlus,
    Pa12Cf,
}

impl FdmFilament {
    pub fn label(self) -> &'static str {
        match self {
            Self::PetgCf => "PETG-CF 碳纤",
            Self::PlaPlus => "PLA+ 韧性料",
            Self::Pa12Cf => "PA12-CF 尼龙",
        }
    }

    pub fn cny_per_kg(self) -> f64 {
        match self {
            Self::PetgCf => 165.0,
            Self::PlaPlus => 88.0,
            Self::Pa12Cf => 320.0,
        }
    }
}

#[derive(Clone, Copy, Debug)]
pub struct FdmLayerVisibility {
    pub show_outer_wall: bool,
    pub show_inner_wall: bool,
    pub show_infill: bool,
    pub show_supports: bool,
    pub show_travel: bool,
    pub show_ghost: bool,
}

impl Default for FdmLayerVisibility {
    fn default() -> Self {
        Self {
            show_outer_wall: true,
            show_inner_wall: true,
            show_infill: true,
            show_supports: true,
            show_travel: true,
            show_ghost: true,
        }
    }
}

#[derive(Clone, Debug)]
pub struct SlaStageState {
    pub slice_error:String,
    pub printer_arch: SlaPrinterArch,
    pub sub_mode: SlaSubMode,
    pub variant: SlaVariant,
    pub phase_t: f32,
    pub playing: bool,
    pub sla_move_playing: bool,
    /// Active slab index in `SlaSliceStack` (`0..slab_count-1`).
    pub active_slab_idx: usize,
    /// Intra-layer animation progress `0.0..=1.0`:
    /// - MSLA: `0.00–0.18` press -> `0.18–0.52` UV tile flash -> `0.52–0.80` FEP peel-lift -> `0.80–1.00` dip-back
    /// - Laser SLA: `0.00–0.18` recoater blade sweep -> `0.18–1.00` 355 nm galvo laser move-by-move hatch scan!
    pub sub_beat_t: f32,
    pub active_laser_move: usize,
    pub total_laser_moves: usize,
    pub show_platform: bool,
    pub show_resin_vat: bool,
    pub show_supports: bool,
    pub show_drain_holes: bool,
    pub show_hollow_cavity: bool,
    pub show_honeycomb: bool,
    pub active_area_cm2: f32,
    pub peak_area_cm2: f32,
    pub peel_force_n: f32,
    pub live_support_count: u32,
    pub detected_islands: usize,
    pub suction_cups_raw: usize,
    pub suction_cups_active: usize,
    pub peak_layer_idx: usize,
    pub peak_physical_layer: u32,
}

impl Default for SlaStageState {
    fn default() -> Self {
        Self {
            slice_error:String::new(),
            printer_arch: SlaPrinterArch::BottomUpMsla,
            sub_mode: SlaSubMode::VatPullUp,
            variant: SlaVariant::Tilt35Hollow,
            phase_t: 0.56,
            playing: false,
            sla_move_playing: false,
            active_slab_idx: 32,
            sub_beat_t: 0.42,
            active_laser_move: 48,
            total_laser_moves: 120,
            show_platform: true,
            show_resin_vat: true,
            show_supports: true,
            show_drain_holes: true,
            show_hollow_cavity: true,
            show_honeycomb: true,
            active_area_cm2: 0.0,
            peak_area_cm2: 0.0,
            peel_force_n: 0.0,
            live_support_count: 0,
            detected_islands: 0,
            suction_cups_raw: 0,
            suction_cups_active: 0,
            peak_layer_idx: 0,
            peak_physical_layer: 1,
        }
    }
}

impl SlaStageState {
    pub fn compute_metrics(&self,stack:Option<&crate::sla_slicer::SlaSliceStack>)->SlaComputedMetrics{
        let mut met=SlaComputedMetrics{
            tilt_deg:self.variant.tilt_deg(),
            layer_mm:if self.printer_arch==SlaPrinterArch::BottomUpMsla{0.05}else{0.10},
            ..Default::default()
        };
        if let Some(stack)=stack{
            let i=stack.layer_index_for_phase(self.phase_t);
            let current=&stack.layers[i];
            met.current_layer=stack.physical_layer_for_slab(i);
            met.total_layers=stack.physical_total_layers;
            met.active_area_cm2=current.area_cm2;
            met.peak_area_cm2=stack.layers[stack.peak_layer_idx].area_cm2;
            met.peel_force_n=current.peel_force_n;
        }
        met
    }
}

#[derive(Clone, Copy, Debug, Default)]
pub struct SlaComputedMetrics {
    pub tilt_deg:f32,
    pub layer_mm:f32,
    pub total_layers:u32,
    pub current_layer:u32,
    pub active_area_cm2:f32,
    pub peak_area_cm2:f32,
    pub peel_force_n:f32,
}

// =========================================================================
// Core AssemblyGraph & Part Geometry Models (V2_WIRE_CONTRACT.md)
// =========================================================================

#[derive(Clone, Debug, Default, PartialEq, SerJson, DeJson)]
pub struct PartGeometryMetrics {
    pub bbox_min_mm: [f32; 3],
    pub bbox_max_mm: [f32; 3],
    pub bbox_size_mm: [f32; 3],
    pub centroid_mm: [f32; 3],
    pub volume_cm3: f64,
    pub surface_area_cm2: f64,
    pub tri_count: usize,
    pub overhang_ratio: f32,
    pub is_thin_shell: bool,
    pub is_watertight: bool,
    /// Edges without exactly two opposite uses. Older project snapshots
    /// recorded only the verdict, so a missing count is not a clean mesh.
    pub boundary_edges: Option<usize>,
    /// Computed with the mesh at import/rebuild, never during a UI frame.
    /// Older graphs may not have individual orientation measurements.
    pub sla_fits: Option<[bool; 3]>,
    pub is_outer_cover: bool,
    pub is_tiny_hardware: bool,
}

impl PartGeometryMetrics {
    pub fn printable_solid(&self) -> bool {
        self.is_watertight && self.volume_cm3.is_finite() && self.volume_cm3 > 0.
    }
}

#[derive(Clone, Debug, Default, PartialEq, SerJson, DeJson)]
pub struct ProcessOptionQuote {
    pub process: ProcessKind,
    pub label: String,
    pub recommended: bool,
    pub unit_cost_cny: f64,
    pub tooling_cost_cny: f64,
    pub lead_time_label: String,
    pub print_time_min: Option<f64>,
    pub mass_g: f64,
    pub rationale: String,
}

#[derive(Clone, Debug, Default, PartialEq, SerJson, DeJson)]
pub struct PartNode {
    pub part_id: String,
    pub display_name: String,
    pub parent_id: Option<String>,
    pub source_mesh_path: String,
    pub meshbin_path: String,
    pub fill_quote:Option<[f64;2]>,
    pub mold_capacity:u32,
    /// Piece and tooling charges used by the current batch ledger.
    /// Recomputed from the raw options after every assignment or batch edit.
    pub current_price:Option<[f64;2]>,
    pub unit_id: String,
    pub metrics: PartGeometryMetrics,
    pub peel_vector_mm: [f32; 3],
    pub peeled: bool,
    pub recommended_process: ProcessKind,
    pub assigned_process: ProcessKind,
    pub decision_state: DecisionState,
    pub options: Vec<ProcessOptionQuote>,
    pub rgba_process: [f32; 4],
    pub rgba_progress: [f32; 4],
    pub rgba_material: [f32; 4],
}

impl PartNode {
    pub fn active_quote(&self) -> Option<&ProcessOptionQuote> {
        self.options
            .iter()
            .find(|o| o.process == self.assigned_process)

    }

    pub fn quote_for(&self, proc: ProcessKind) -> Option<&ProcessOptionQuote> {
        self.options.iter().find(|o| o.process == proc)
    }

    pub fn active_unit_cost(&self) -> f64 {
        self.current_price.map_or_else(||self.active_quote().map_or(0.0, |q| q.unit_cost_cny),|v|v[0])
    }

    pub fn active_tooling_cost(&self) -> f64 {
        self.current_price.map_or_else(||self.active_quote().map_or(0.0, |q| q.tooling_cost_cny),|v|v[1])
    }

    pub fn refresh_colors(&mut self) {
        self.rgba_process = self.assigned_process.rgba();
        self.rgba_progress = self.decision_state.rgba();
    }
}

#[derive(Clone, Debug, Default, PartialEq, SerJson, DeJson)]
pub struct ManufacturingUnit {
    pub unit_id: String,
    pub display_name: String,
    pub locked_indivisible: bool,
    pub process: ProcessKind,
    pub part_ids: Vec<String>,
    pub committed_count: usize,
    pub total_count: usize,
    pub unit_cost_cny: f64,
    pub tooling_cost_cny: f64,
    pub deliverable_label: String,
    pub deliverable_ready: bool,
}

#[derive(Clone, Debug, Default, PartialEq, SerJson, DeJson)]
pub struct AssemblyRollup {
    pub total_parts: usize,
    pub committed_parts: usize,
    pub exploring_parts: usize,
    pub pending_parts: usize,
    pub progress_pct: u8,
    pub unit_count: usize,
    pub locked_atomic_count: usize,
    pub remaining_by_process: HashMap<String, usize>,
    pub total_unit_cost_cny: f64,
    pub total_tooling_cny: f64,
}

#[derive(Clone, Debug, Default, PartialEq, SerJson, DeJson)]
pub struct AssemblyGraph {
    pub schema_version: String,
    pub source_path: String,
    /// Identity of the bytes used to construct this graph, including linked assets.
    pub loaded_source_sha256: String,
    pub source_format: String,
    pub assembly_name: String,
    pub batch_qty: u32,
    pub bbox_min_mm: [f32; 3],
    pub bbox_max_mm: [f32; 3],
    pub color_mode: ColorCodeMode,
    pub view_mode: PeelViewMode,
    pub peel_factor: f32,
    pub parts: Vec<PartNode>,
    pub units: Vec<ManufacturingUnit>,
    pub rollup: AssemblyRollup,
}

#[path="allocation.rs"]
mod allocation;

impl AssemblyGraph {
    /// Opening a legacy solitary body in Interior mode could hide every
    /// surface. Preserve any explicit cut while normalizing assembly views.
    pub fn available_view(&self, requested: PeelViewMode) -> PeelViewMode {
        if self.parts.len() <= 1 && matches!(requested, PeelViewMode::Peel | PeelViewMode::Interior)
            || requested == PeelViewMode::Interior && self.parts.iter().all(|p| p.metrics.is_outer_cover)
        {
            PeelViewMode::Full
        } else {
            requested
        }
    }

    pub fn invalid_solids(&self)->usize{
        self.parts.iter().filter(|p|p.assigned_process!=ProcessKind::StandardHardware &&
            (!p.metrics.is_watertight || p.metrics.volume_cm3<=0.)).count()
    }

    /// Recompute every unit's amortized cost at `self.batch_qty` and top-level `AssemblyRollup`.
    pub fn recompute_rollup(&mut self) {
        let batch = self.batch_qty.max(1) as f64;
        let mut total_unit_cost = 0.0f64;
        let mut total_tooling = 0.0f64;
        let mut committed = 0usize;
        let mut exploring = 0usize;
        let mut pending = 0usize;
        let mut remaining_by_proc: HashMap<String, usize> = HashMap::new();

        // Refresh amortized Mold option quote on every part cleanly when batch_qty changes!
        for p in &mut self.parts {
            p.refresh_colors();
            p.current_price=None;
            let unit=p.price_at(ProcessKind::Mold,batch,false).0;
            if let Some(mopt)=p.options.iter_mut().find(|o|o.process==ProcessKind::Mold){
                mopt.unit_cost_cny=unit;
            }
            match p.decision_state {
                DecisionState::Committed => committed += 1,
                DecisionState::Exploring => {
                    exploring += 1;
                    *remaining_by_proc
                        .entry(p.assigned_process.short_tag().to_string())
                        .or_insert(0) += 1;
                }
                DecisionState::Pending => {
                    pending += 1;
                    *remaining_by_proc
                        .entry(p.assigned_process.short_tag().to_string())
                        .or_insert(0) += 1;
                }
            }
        }

        for u in &mut self.units {
            let mut u_committed = 0usize;
            let mut u_piece_cost = 0.0f64;
            if let Some(first)=u.part_ids.first().and_then(|id|self.parts.iter().find(|p|p.part_id==*id)) {
                u.process=first.assigned_process;
            }
            let mut u_tool = 0.0f64;
            u.part_ids
                .retain(|pid| self.parts.iter().any(|p| p.part_id == *pid));
            for pid in &u.part_ids {
                if let Some(part) = self.parts.iter_mut().find(|p| p.part_id == *pid) {
                    if part.decision_state == DecisionState::Committed {
                        u_committed += 1;
                    }
                    let (cost,tool)=part.price_at(part.assigned_process,batch,
                        u.locked_indivisible && u.part_ids.len()>1);
                    part.current_price=Some([cost,tool]);
                    u_piece_cost+=cost;
                    u_tool+=tool;
                }
            }
            let u_cost=u_piece_cost;
            u.committed_count = u_committed;
            u.total_count = u.part_ids.len();
            u.unit_cost_cny = (u_cost * 100.0).round() / 100.0;
            u.tooling_cost_cny = (u_tool*100.).round()/100.;
            // Confirmations do not imply that artifacts exist or passed checks.
            u.deliverable_ready=false;
            u.deliverable_label=format!("{} · 已确认 {}/{}",u.process.display_label(),u_committed,u.total_count);
            total_unit_cost += u.unit_cost_cny;
            total_tooling += u.tooling_cost_cny;
        }
        self.units.retain(|u| !u.part_ids.is_empty());

        let total_parts = self.parts.len();
        let progress_pct = if total_parts == 0 {
            0
        } else {
            ((committed as f64 / total_parts as f64) * 100.0)
                .round()
                .clamp(0.0, 100.0) as u8
        };
        let locked_atomic_count = self.units.iter().filter(|u| u.locked_indivisible).count();

        self.rollup = AssemblyRollup {
            total_parts,
            committed_parts: committed,
            exploring_parts: exploring,
            pending_parts: pending,
            progress_pct,
            unit_count: self.units.len(),
            locked_atomic_count,
            remaining_by_process: remaining_by_proc,
            total_unit_cost_cny: (total_unit_cost * 100.0).round() / 100.0,
            total_tooling_cny: (total_tooling*100.).round()/100.,
        };
    }

    /// Units sorted descending by unit cost share (80/20 Pareto allocator view, `LD-18`).
    pub fn units_sorted_by_cost(&self) -> Vec<(usize, &ManufacturingUnit, u8)> {
        let total = self.rollup.total_unit_cost_cny.max(0.01);
        let mut indexed: Vec<(usize, &ManufacturingUnit, u8)> = self
            .units
            .iter()
            .enumerate()
            .map(|(i, u)| {
                let pct = ((u.unit_cost_cny / total) * 100.0).round().clamp(0.0, 100.0) as u8;
                (i, u, pct)
            })
            .collect();
        indexed.sort_by(|a, b| {
            b.1.unit_cost_cny
                .partial_cmp(&a.1.unit_cost_cny)
                .unwrap_or(std::cmp::Ordering::Equal)
        });
        indexed
    }

    /// Compute cost-heatmap RGBA for a part based on its parent unit's cost share (`LD-18`).
    pub fn part_cost_heatmap_rgba(&self, part: &PartNode) -> [f32; 4] {
        let total = self.rollup.total_unit_cost_cny.max(1.0);
        let u_cost = self
            .units
            .iter()
            .find(|u| u.unit_id == part.unit_id)
            .map_or(part.active_unit_cost(), |u| u.unit_cost_cny);
        let share = (u_cost / total).clamp(0.0, 1.0) as f32;
        // Cool slate-blue (low cost) -> amber (mid cost) -> vivid coral-orange (top cost driver!)
        if share > 0.35 {
            [0.95, 0.36, 0.28, 1.0]
        } else if share > 0.16 {
            [0.94, 0.68, 0.24, 1.0]
        } else if share > 0.06 {
            [0.34, 0.72, 0.86, 1.0]
        } else {
            [0.44, 0.50, 0.60, 1.0]
        }
    }

    /// Percentages use largest remainders to keep the visible total at 100%.
    pub fn process_shares(&self)->[u8;6]{
        let bq=self.batch_qty.max(1) as f64;
        let mut proc_sums = [0.0f64; 6];
        for p in &self.parts {
            let combined=self.units.iter().any(|u|u.unit_id==p.unit_id && u.locked_indivisible && u.part_ids.len()>1);
            let idx = match p.assigned_process {
                ProcessKind::Mold => 0,
                ProcessKind::Cnc => 1,
                ProcessKind::SlsMjf => 2,
                ProcessKind::Fdm => 3,
                ProcessKind::Sla => 4,
                ProcessKind::StandardHardware => 5,
            };
            proc_sums[idx] += p.price_at(p.assigned_process,bq,combined).0;
        }
        let sum=proc_sums.iter().sum::<f64>();
        if sum<=0.{return [0;6]}
        let exact=proc_sums.map(|cost|cost*100./sum);
        let mut pct=exact.map(|v|v.floor() as u8);
        let mut order=[0usize,1,2,3,4,5];
        order.sort_by(|&a,&b|exact[b].fract().total_cmp(&exact[a].fract()));
        let missing=100usize.saturating_sub(pct.iter().map(|v|*v as usize).sum::<usize>());
        for &i in order.iter().take(missing){pct[i]+=1;}
        pct
    }

    /// All three curves run exactly the plans that the strategy buttons would
    /// apply, including process exclusions and indivisible units. Pre-aggregate
    /// the three price terms so evaluating a quantity is constant-time.
    pub fn compute_tco_analysis(&self, strategy: GlobalStrategy, locks:&[String]) -> TcoAnalysis {
        let grouped=self.parts.iter().map(|p|self.units.iter().any(|u|
            u.unit_id==p.unit_id && u.locked_indivisible && u.part_ids.len()>1)).collect::<Vec<_>>();
        let quote=|s|{
            let mut plan=self.parts.iter().map(|p|(p.part_id.clone(),self.strategy_assignment(p,s))).collect::<Vec<_>>();
            self.atomic_plan(&mut plan,locks);
            let mut rates=Vec::new();
            let (mut piece,mut mold,mut tool)=(0.,0.,0.);
            let mut capacities=std::collections::BTreeMap::<u32,f64>::new();
            for ((p,(_,k)),combined) in self.parts.iter().zip(plan).zip(&grouped){
                let (price,t)=p.base_rates(k,*combined);
                let capacity=if k==ProcessKind::Mold{p.mold_capacity}else{0};
                let sets=solid_domain::mold_inputs::sets(capacity,self.batch_qty as f64);
                tool+=solid_geometry::machining::quote(k==ProcessKind::Mold,price,t*sets,1.).1;
                if t>0.{*capacities.entry(capacity).or_default()+=t;}
                if k==ProcessKind::Mold {mold+=price;}else{piece+=price;}
                rates.push((k==ProcessKind::Mold,price,t,capacity));
            }
            let exact=move |q:f64|rates.iter().map(|&(is_mold,base,t,capacity)|
                solid_geometry::machining::quote(is_mold,base,t*solid_domain::mold_inputs::sets(capacity,q),q).0).sum::<f64>();
            // Locate the crossing of the underlying curves before rounding.
            // Every displayed data point uses the per-line rounded prices.
            let timed=capacities.into_iter().collect::<Vec<_>>();
            let trend=move |q:f64|{
                let batch_tools=timed.iter().map(|(capacity,base)|
                    base*solid_domain::mold_inputs::sets(*capacity,q)).sum::<f64>();
                piece*solid_geometry::machining::quantity_factor(q)+mold+batch_tools/q.max(1.)
            };
            (exact,trend,tool)
        };
        let (eval_zero,z_trend,_)=quote(GlobalStrategy::ZeroMold);
        let (eval_hybrid,h_trend,_)=quote(GlobalStrategy::HybridOptimal);
        let (eval_steel,s_trend,steel_tool)=quote(GlobalStrategy::AllSteel);
        // Only mark a crossover when a real ordering change occurs. Equality
        // for identical plans, and an advantage across the range, have none.
        let mut alu_beats_zero=0;
        let mut steel_beats_alu=0;
        let mut prev=[0.,0.];
        for q in 50..=5000 {
            let n=q as f64;
            let next=[h_trend(n)-z_trend(n),s_trend(n)-h_trend(n)];
            if prev[0]>1e-6 && next[0]<=0. && alu_beats_zero==0 {alu_beats_zero=q;}
            if prev[1]>1e-6 && next[1]<=0. && steel_beats_alu==0 {steel_beats_alu=q;}
            prev=next;
        }
        let mut samples=vec![50,80,120,199,200,350,600,999,1000,1800,3000,3001,4999,5000];
        for q in [self.batch_qty,alu_beats_zero,steel_beats_alu]{
            if (50..=5000).contains(&q){samples.push(q);}
        }
        samples.sort_unstable();
        samples.dedup();
        let points=samples.into_iter().map(|qty|TcoBatchPoint{
            qty,zero_mold_tco:eval_zero(qty as f64),hybrid_alu_tco:eval_hybrid(qty as f64),
            all_steel_tco:eval_steel(qty as f64)
        }).collect();
        let bq=self.batch_qty.max(1) as f64;
        let z_at=eval_zero(bq);
        let h_at=eval_hybrid(bq);
        let s_at=eval_steel(bq);
        let active_tco=self.rollup.total_unit_cost_cny;
        let active_tool=self.rollup.total_tooling_cny;

        let pareto = self.units_sorted_by_cost();
        let top2 = pareto.iter().take(2).map(|x| x.2 as u16).sum::<u16>().min(100) as u8;

        let process_share_pct=self.process_shares();

        // Budget and safety are supplied by the current goal and load analysis.
        let target_budget = 0.0;
        let safety_factor = 0.0;

        TcoAnalysis {
            batch_qty: self.batch_qty,
            strategy,
            points,
            active_unit_tco_cny: active_tco,
            active_tooling_cny: active_tool,
            zero_mold_tco_at_batch: z_at,
            hybrid_tco_at_batch: h_at,
            steel_tco_at_batch: s_at,
            steel_tooling_cny: steel_tool,
            tooling_saved_vs_steel_cny: (steel_tool - active_tool).max(0.0),
            target_budget_cny: target_budget,
            safety_factor,
            alu_beats_zero_qty: alu_beats_zero,
            steel_beats_alu_qty: steel_beats_alu,
            steel_floor_5k_cny: eval_steel(5000.0).round(),
            top2_cost_share_pct: top2,
            process_share_pct,
        }
    }

    pub fn part_by_id(&self, id: &str) -> Option<&PartNode> {
        self.parts.iter().find(|p| p.part_id == id)
    }

    pub fn part_by_id_mut(&mut self, id: &str) -> Option<&mut PartNode> {
        self.parts.iter_mut().find(|p| p.part_id == id)
    }


}

/// A decoded SBD1 move. Expand the v1 wire ordinal to preserve dense layers.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct BeadSeg {
    pub p0: [f32; 3],
    pub p1: [f32; 3],
    pub width_mm: f32,
    pub height_mm: f32,
    pub layer_idx: u16,
    pub move_in_layer: u32,
    pub role: u8,
    pub kind: u8,
    pub speed_mm_s: u16,
}

#[derive(Clone, Debug, Default)]
pub struct BeadsFile {
    pub version: u32,
    pub layer_count: u32,
    pub layer_height_mm: f32,
    pub nozzle_mm: f32,
    pub bbox_min: [f32; 3],
    pub bbox_max: [f32; 3],
    // The viewport, active preview and cache all read the same immutable path.
    // A large stream can contain millions of moves.
    pub segments: std::sync::Arc<Vec<BeadSeg>>,
    pub layer_move_counts: Vec<u32>,
    pub(crate) ordered_layers: bool,
}

impl BeadsFile {
    pub const MAGIC: &'static [u8; 4] = b"SBD1";
    pub const HEADER_BYTES: usize = 48;
    pub const RECORD_BYTES: usize = 40;

    pub fn recompute_layer_counts(&mut self) {
        let n = self.layer_count.max(1) as usize;
        self.layer_move_counts = vec![0; n];
        self.ordered_layers = self.segments.windows(2).all(|p| p[0].layer_idx <= p[1].layer_idx);
        for seg in self.segments.iter() {
            let li = (seg.layer_idx as usize).min(n - 1);
            let m = seg.move_in_layer.saturating_add(1);
            if m > self.layer_move_counts[li] {
                self.layer_move_counts[li] = m;
            }
        }
    }

    pub fn to_bytes(&self) -> Vec<u8> {
        let mut buf =
            Vec::with_capacity(Self::HEADER_BYTES + self.segments.len() * Self::RECORD_BYTES);
        buf.extend_from_slice(Self::MAGIC);
        buf.extend_from_slice(&self.version.to_le_bytes());
        buf.extend_from_slice(&self.layer_count.to_le_bytes());
        buf.extend_from_slice(&(self.segments.len() as u32).to_le_bytes());
        buf.extend_from_slice(&self.layer_height_mm.to_le_bytes());
        buf.extend_from_slice(&self.nozzle_mm.to_le_bytes());
        for c in self.bbox_min {
            buf.extend_from_slice(&c.to_le_bytes());
        }
        for c in self.bbox_max {
            buf.extend_from_slice(&c.to_le_bytes());
        }
        for seg in self.segments.iter() {
            for c in seg.p0 {
                buf.extend_from_slice(&c.to_le_bytes());
            }
            for c in seg.p1 {
                buf.extend_from_slice(&c.to_le_bytes());
            }
            buf.extend_from_slice(&seg.width_mm.to_le_bytes());
            buf.extend_from_slice(&seg.height_mm.to_le_bytes());
            buf.extend_from_slice(&seg.layer_idx.to_le_bytes());
            buf.extend_from_slice(&(seg.move_in_layer.min(u16::MAX as u32) as u16).to_le_bytes());
            buf.push(seg.role);
            buf.push(seg.kind);
            buf.extend_from_slice(&seg.speed_mm_s.to_le_bytes());
        }
        buf
    }

    pub fn from_bytes(bytes: &[u8]) -> Option<Self> {
        if bytes.len() < Self::HEADER_BYTES || &bytes[0..4] != Self::MAGIC {
            return None;
        }
        let rd_u32 = |o: usize| -> Option<u32> {
            Some(u32::from_le_bytes(bytes.get(o..o + 4)?.try_into().ok()?))
        };
        let rd_f32 = |o: usize| -> Option<f32> {
            Some(f32::from_le_bytes(bytes.get(o..o + 4)?.try_into().ok()?))
        };
        let rd_u16 = |o: usize| -> Option<u16> {
            Some(u16::from_le_bytes(bytes.get(o..o + 2)?.try_into().ok()?))
        };

        let version = rd_u32(4)?;
        let layer_count = rd_u32(8)?;
        let bead_count = rd_u32(12)? as usize;
        let layer_height_mm = rd_f32(16)?;
        let nozzle_mm = rd_f32(20)?;
        let bbox_min = [rd_f32(24)?, rd_f32(28)?, rd_f32(32)?];
        let bbox_max = [rd_f32(36)?, rd_f32(40)?, rd_f32(44)?];

        let expected = Self::HEADER_BYTES + bead_count * Self::RECORD_BYTES;
        if bytes.len()!=expected || version!=1 || bead_count==0 || layer_count==0
            || layer_count>u16::MAX as u32+1 || layer_count as usize>bead_count
            || !layer_height_mm.is_finite() || layer_height_mm<=0.
            || !nozzle_mm.is_finite() || nozzle_mm<=0.
            || (0..3).any(|i|!bbox_min[i].is_finite() || !bbox_max[i].is_finite() || bbox_min[i]>bbox_max[i]) {
            return None;
        }
        let mut segments = Vec::with_capacity(bead_count);
        let mut layer_move_counts = vec![0u32; layer_count as usize];
        let mut ordered_layers = true;
        let mut last_layer = 0;
        for i in 0..bead_count {
            let o = Self::HEADER_BYTES + i * Self::RECORD_BYTES;
            let layer_idx = rd_u16(o + 32)?;
            ordered_layers &= layer_idx >= last_layer;
            last_layer = layer_idx;
            let next = layer_move_counts.get_mut(layer_idx as usize)?;
            // V1 caps the stored counter, never the number of 40-byte
            // records. The order within this layer gives the exact index.
            let move_in_layer = *next;
            if rd_u16(o + 34)? as u32 != move_in_layer.min(u16::MAX as u32) {
                return None;
            }
            *next = next.checked_add(1)?;
            segments.push(BeadSeg {
                p0: [rd_f32(o)?, rd_f32(o + 4)?, rd_f32(o + 8)?],
                p1: [rd_f32(o + 12)?, rd_f32(o + 16)?, rd_f32(o + 20)?],
                width_mm: rd_f32(o + 24)?,
                height_mm: rd_f32(o + 28)?,
                layer_idx,
                move_in_layer,
                role: bytes[o + 36],
                kind: bytes[o + 37],
                speed_mm_s: rd_u16(o + 38)?,
            });
        }
        if segments.iter().any(|s| s.layer_idx as u32>=layer_count
                || !s.width_mm.is_finite() || !s.height_mm.is_finite()
                || s.width_mm<0. || s.height_mm<0.
                || s.p0.iter().chain(&s.p1).any(|v|!v.is_finite())) {
            return None;
        }
        Some(Self {
            version,
            layer_count,
            layer_height_mm,
            nozzle_mm,
            bbox_min,
            bbox_max,
            segments: std::sync::Arc::new(segments),
            layer_move_counts,
            ordered_layers,
        })
    }

    pub fn load_file(path: &Path) -> Option<Self> {
        let bytes = std::fs::read(path).ok()?;
        Self::from_bytes(&bytes)
    }

    /// Narrow the draw loop to the requested layer in the ordered planner
    /// stream. Retain the layer filter for older interleaved SBD1 files.
    pub(crate) fn draw_ranges(&self, layer_idx: u16) -> (&[BeadSeg], &[BeadSeg]) {
        let all = self.segments.as_slice();
        if !self.ordered_layers {
            return (all, all);
        }
        let first = all.partition_point(|seg| seg.layer_idx < layer_idx);
        let count = self.layer_move_counts.get(layer_idx as usize).copied().unwrap_or(0) as usize;
        (&all[..first], &all[first..(first + count).min(all.len())])
    }

    /// Support interfaces may introduce extra Z levels. The nominal profile
    /// height is not a layer coordinate. Ignore travel and retraction lifts.
    pub fn extrusion_z_mm(&self, layer_1based: u32) -> Option<f32> {
        let li = u16::try_from(layer_1based.checked_sub(1)?).ok()?;
        self.draw_ranges(li).1.iter()
            .find(|s| s.layer_idx == li && s.kind == 0)
            .map(|s| s.p1[2])
    }

    pub fn moves_in_layer(&self, layer_1based: u32) -> u32 {
        let idx = layer_1based.saturating_sub(1) as usize;
        self.layer_move_counts.get(idx).copied().unwrap_or(1).max(1)
    }
}

#[derive(Clone, Debug, Default)]
pub struct BeadRoleCounts {
    pub outer_wall: usize,
    pub inner_wall: usize,
    pub infill: usize,
    pub support: usize,
    pub travel: usize,
    pub top_bottom: usize,
}

#[derive(Clone, Debug, Default)]
pub struct FabSliceSummary {
    pub part_id: String,
    pub beads_path: PathBuf,
    pub beads_sha256: String,
    pub gcode_3mf_path: Option<PathBuf>,
    pub layer_count: u32,
    pub total_moves: usize,
    pub layer_height_mm: f32,
    pub nozzle_mm: f32,
    pub infill_pct: f32,
    pub infill_pattern: String,
    pub filament_g: f64,
    pub print_time_min: f64,
    pub material_cost_cny: f64,
    pub has_overhang_supports: bool,
    pub slicer_engine: String,
    pub role_counts: BeadRoleCounts,
}

impl FabSliceSummary {
    pub fn usage(&self)->solid_geometry::printing::Usage{
        solid_geometry::printing::Usage::Fdm{minutes:self.print_time_min,filament_g:self.filament_g,
            material_cny:self.material_cost_cny}
    }
}

#[derive(serde::Serialize, serde::Deserialize, Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum AdaptScopeMode {
    #[default]
    SinglePart,      // 单件精调 (default, keeps v2.1.3 exact selected-part lock)
    IndivisibleUnit, // 不可分整组 (full manufacturing unit arranged together on stage)
}

impl AdaptScopeMode {
    pub fn label(self) -> &'static str {
        match self {
            Self::SinglePart => "单件精调",
            Self::IndivisibleUnit => "不可分整组",
        }
    }
}

#[derive(serde::Serialize, serde::Deserialize, Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum PrinterProfile {
    #[default]
    BambuX1C,      // Bambu Lab X1-Carbon (256×256×256 mm FDM)
    FormlabsForm4, // Formlabs Form 4 (200×125×210 mm MSLA)
    UnionTechSla,  // 联泰激光 SLA (450×450×350 mm Top-Down)
}

impl PrinterProfile {
    pub fn id(self) -> &'static str {
        match self {
            Self::BambuX1C => "bambu_x1c",
            Self::FormlabsForm4 => "formlabs_form4",
            Self::UnionTechSla => "uniontech_sla",
        }
    }

    pub fn short_label(self) -> &'static str {
        match self {
            Self::BambuX1C => "Bambu X1C",
            Self::FormlabsForm4 => "Form 4 MSLA",
            Self::UnionTechSla => "联泰激光 SLA",
        }
    }

    pub fn display_name(self) -> &'static str {
        match self {
            Self::BambuX1C => "Bambu X1C (256³ FDM)",
            Self::FormlabsForm4 => "Formlabs Form 4 (200×125 MSLA)",
            Self::UnionTechSla => "联泰工业激光 SLA (450³)",
        }
    }

    pub fn build_volume_mm(self) -> [f32; 3] {
        match self {
            Self::BambuX1C => [256.0, 256.0, 256.0],
            Self::FormlabsForm4 => [200.0, 125.0, 210.0],
            Self::UnionTechSla => [450.0, 450.0, 350.0],
        }
    }

    pub fn is_sla(self) -> bool {
        !matches!(self, Self::BambuX1C)
    }
}

#[derive(Clone, Debug)]
pub struct PrinterJobState {
    pub job_id: String,
    pub profile: PrinterProfile,
    pub file_path: PathBuf,
    pub file_label: String,
    pub file_size_bytes: u64,
    pub status: String,
    pub progress_pct: f32,
    pub layer_count: u32,
    pub est_duration_min: f32,
    pub est_material_g: f32,
    pub active: bool,
    pub queue_depth: usize,
}

impl Default for PrinterJobState {
    fn default() -> Self {
        Self {
            job_id: String::new(),
            profile: PrinterProfile::BambuX1C,
            file_path: PathBuf::new(),
            file_label: String::new(),
            file_size_bytes: 0,
            status: "idle".to_string(),
            progress_pct: 0.0,
            layer_count: 0,
            est_duration_min: 0.0,
            est_material_g: 0.0,
            active: false,
            queue_depth: 0,
        }
    }
}

#[derive(Clone, Debug)]
pub struct OptimizerPlan {
    pub stress:HashMap<String,[f32;4]>,
    pub plan_id: String,
    pub short_title: String,
    pub title_zh: String,
    pub recommended: bool,
    pub unit_tco_cny: f64,
    pub mold_capex_cny: f64,
    pub min_fos: f32,
    pub meets_cost_target: bool,
    pub meets_fos_target: bool,
    pub dfm_unit_savings_cny: f64,
    pub strategy: GlobalStrategy,
    /// Per-part process assignments computed by real FEA + TCO optimization.
    pub part_assignments: Vec<(String, ProcessKind)>,
    pub apply_mold_dfm: bool,
    pub apply_cnc_dfm: bool,
    pub apply_sla_dfm: bool,
    pub explanation_zh: String,
}

#[derive(Clone, Debug)]
pub struct OptimizerRunResult {
    pub revision:String,
    pub review_idx:Option<usize>,
    pub goal_prompt: String,
    pub batch_qty: u32,
    pub target_cost_cny: f64,
    pub load_kg: f32,
    pub min_fos_req: f32,
    pub plans: Vec<OptimizerPlan>,
    pub applied_idx: Option<usize>,
    pub hotspot_part_id: String,
    pub summary_zh: String,
}

#[derive(Clone, Debug, Default)]
pub struct DeliverableCategoryEntry {
    pub key: String,
    pub label_zh: String,
    pub ext_tag: String,
    pub file_count: usize,
    pub total_bytes: u64,
    pub primary_path: PathBuf,
    pub validated: bool,
}

#[derive(Clone, Debug, Default)]
pub struct UnitExportEntry {
    pub unit_id: String,
    pub display_name: String,
    pub process: ProcessKind,
    pub locked_indivisible: bool,
    pub part_count: usize,
    pub output_dir: PathBuf,
    pub artifact_summary: String,
}

#[derive(Clone, Debug, Default)]
pub struct AtomicDeliverySummary {
    pub sample_summary:String,
    pub acceptance:Option<solid_ingest::assembly::criteria::Record>,
    pub archive:Option<(PathBuf,String)>,
    pub gates:Vec<(String,bool)>,
    pub issues:Vec<String>,
    pub out_dir: PathBuf,
    pub manifest_path: PathBuf,
    pub units_exported: Vec<UnitExportEntry>,
    pub categories: Vec<DeliverableCategoryEntry>,
    pub bom_csv_path: Option<PathBuf>,
    pub mold_report_html_path: Option<PathBuf>,
    pub fdm_gcode_path: Option<PathBuf>,
    pub cnc_nc_path: Option<PathBuf>,
    pub sla_supported_stl_path: Option<PathBuf>,
    pub total_files: usize,
    pub total_bytes: u64,
    pub all_validated: bool,
}

/// Persistent multi-turn Octos chat record saved strictly in `<proj>.solidproj/chat_history.json`
/// (NEVER touches `project.json`!).
#[derive(Clone, Debug, Default, SerJson, DeJson)]
pub struct ChatTurnRecord {
    pub turn_id: u32,
    pub timestamp_unix: u64,
    pub role: String,
    pub content: String,
}

#[derive(Clone, Debug, Default, SerJson, DeJson)]
pub struct ChatHistoryFile {
    pub schema_version: String,
    pub turns: Vec<ChatTurnRecord>,
}

impl ChatHistoryFile {
    pub fn save_to_project_dir(&self, proj_dir: &Path) -> std::io::Result<PathBuf> {
        let target = proj_dir.join("chat_history.json");
        let tmp = proj_dir.join("chat_history.json.tmp");
        let json = self.serialize_json();
        std::fs::write(&tmp, json.as_bytes())?;
        std::fs::rename(&tmp, &target)?;
        Ok(target)
    }

    pub fn load_from_project_dir(proj_dir: &Path) -> Option<Self> {
        let raw = std::fs::read_to_string(proj_dir.join("chat_history.json")).ok()?;
        Self::deserialize_json(&raw).ok()
    }
}

#[derive(Clone, Debug, Default)]
pub struct DiscoveredProject {
    pub dir_name: String,
    pub display_name: String,
    pub path: PathBuf,
    pub assembly_source: Option<PathBuf>,
    pub part_count_hint: usize,
    pub updated_label: String,
}

/// UI-only camera/panel/stage prefs stored strictly in `<proj>.solidproj/studio_ui.json`
/// (NEVER overwrites `project.json`!).
#[derive(Clone, Debug, Default, SerJson, DeJson)]
pub struct StudioUiPrefs {
    pub schema_version: String,
    pub active_part_id: String,
    pub color_mode: ColorCodeMode,
    pub view_mode: PeelViewMode,
    pub peel_factor: f32,
    pub cam_yaw: f32,
    pub cam_pitch: f32,
    pub cam_distance: f32,
    pub cam_pan: Option<[f32; 2]>,
    pub section: Option<Section>,
    pub orthographic: Option<bool>,
    pub ai_follow: bool,
    pub left_open: bool,
    pub right_open: bool,
    pub batch_qty: u32,
}

impl StudioUiPrefs {
    pub fn save_to_project_dir(&self, proj_dir: &Path) -> std::io::Result<PathBuf> {
        let target = proj_dir.join("studio_ui.json");
        let tmp = proj_dir.join("studio_ui.json.tmp");
        let json = self.serialize_json();
        std::fs::write(&tmp, json.as_bytes())?;
        std::fs::rename(&tmp, &target)?;
        Ok(target)
    }

    pub fn load_from_project_dir(proj_dir: &Path) -> Option<Self> {
        let raw = std::fs::read_to_string(proj_dir.join("studio_ui.json")).ok()?;
        Self::deserialize_json(&raw).ok()
    }
}

/// Extract a string field inside a named nested JSON object (e.g. `"urdf": { "path": "..." }`)
/// without pulling same-named fields from unrelated objects (such as `step_files` or `xls_files`).
pub fn extract_nested_json_str(raw: &str, object_key: &str, field_key: &str) -> Option<String> {
    let needle = format!("\"{object_key}\"");
    let mut search_from = 0usize;
    while let Some(rel) = raw[search_from..].find(&needle) {
        let pos = search_from + rel;
        let rest = &raw[pos + needle.len()..];
        let Some(colon) = rest.find(':') else {
            break;
        };
        let after_colon = rest[colon + 1..].trim_start();
        if !after_colon.starts_with('{') {
            search_from = pos + needle.len();
            continue;
        }
        let mut depth = 0usize;
        let mut in_str = false;
        let mut escaped = false;
        let mut end_byte: Option<usize> = None;
        for (bi, ch) in after_colon.char_indices() {
            if in_str {
                if escaped {
                    escaped = false;
                } else if ch == '\\' {
                    escaped = true;
                } else if ch == '"' {
                    in_str = false;
                }
            } else {
                match ch {
                    '"' => in_str = true,
                    '{' => depth += 1,
                    '}' => {
                        depth = depth.saturating_sub(1);
                        if depth == 0 {
                            end_byte = Some(bi + 1);
                            break;
                        }
                    }
                    _ => {}
                }
            }
        }
        let block = match end_byte {
            Some(end) => &after_colon[..end],
            None => after_colon,
        };
        if let Some(found) = extract_json_str(block, field_key) {
            if !found.trim().is_empty() {
                return Some(found);
            }
        }
        search_from = pos + needle.len();
    }
    None
}

/// Extract the best stored assembly source hint from a `.solidproj` directory (preserving cross-machine
/// paths so `state::resolve_project_assembly_source` can relocate them cleanly on any Mac).
pub fn find_project_source_hint(proj_dir: &Path) -> Option<PathBuf> {
    let doc = project_record(proj_dir, "project.json")?;
    project_source(proj_dir, &doc)
}

fn project_record(proj_dir: &Path, name: &str) -> Option<serde_json::Value> {
    serde_json::from_slice(&std::fs::read(proj_dir.join(name)).ok()?).ok()
}

fn project_source(proj_dir: &Path, doc: &serde_json::Value) -> Option<PathBuf> {
    if let Some(design)=doc.get("workspace_revision"){
        return design["source_path"].as_str().filter(|s|!s.trim().is_empty()).map(PathBuf::from);
    }
    for field in ["/source_path","/studio_state/brief/ingest_report/urdf/path",
            "/snapshot/brief/ingest_report/urdf/path","/brief/ingest_report/urdf/path",
            "/ingest_report/urdf/path","/urdf/path"]{
        if let Some(path)=doc.pointer(field).and_then(|v|v.as_str()).filter(|s|!s.trim().is_empty()){
            return Some(PathBuf::from(path));
        }
    }
    if let Some(brief)=project_record(proj_dir, "01_brief/brief_state.json"){
        if let Some(path)=brief.pointer("/brief/ingest_report/urdf/path").and_then(|v|v.as_str())
            .filter(|s|!s.trim().is_empty()){
            return Some(PathBuf::from(path));
        }
    }
    // Older projects sometimes persisted the source in an assembly graph.
    // A random file from a brief or delivery is not a source declaration.
    let graph=project_record(proj_dir, "01_brief/assembly_graph.json")?;
    graph["source_path"].as_str().filter(|s|!s.trim().is_empty()).map(PathBuf::from)
}

pub fn scan_existing_projects(projects_root: &Path) -> Vec<DiscoveredProject> {
    let mut out = Vec::new();
    let Ok(entries) = std::fs::read_dir(projects_root) else {
        return out;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if !path.is_dir() {
            continue;
        }
        let dir_name = entry.file_name().to_string_lossy().to_string();
        if !dir_name.ends_with(".solidproj") {
            continue;
        }
        let stem = dir_name.trim_end_matches(".solidproj").to_string();
        let mut display_name = stem.replace('_', " ");
        let record = project_record(&path, "project.json");
        let assembly_source = record.as_ref().and_then(|doc| project_source(&path, doc));
        let mut updated_label="清单不可读";
        let mut part_count_hint=0;
        if let Some(doc) = record {
            if let Some(name)=doc["display_name"].as_str().or_else(||doc["name"].as_str()).filter(|s|!s.trim().is_empty()){
                display_name=name.to_owned();
            }
            let saved=&doc["workspace_revision"];
            part_count_hint=saved["engineering"]["part_states"].as_array().map_or(0,Vec::len);
            updated_label=if assembly_source.is_none(){"缺少源模型记录"}
                else if saved.is_null(){"旧版方案 · 待迁移"}
                else if saved["schema"]!=1 || part_count_hint==0{"待检查工程版本"}
                else if doc["delivery_stale"]==true{"已保存 · 交付待核对"}
                else{"打开时核对版本"};
        }
        out.push(DiscoveredProject {
            dir_name,
            display_name,
            path,
            assembly_source,
            part_count_hint,
            updated_label: updated_label.to_owned(),
        });
    }
    out.sort_by(|a, b| a.dir_name.cmp(&b.dir_name));
    out
}

pub fn extract_json_str(raw: &str, key: &str) -> Option<String> {
    let needle = format!("\"{key}\"");
    let pos = raw.find(&needle)?;
    let rest = &raw[pos + needle.len()..];
    let colon = rest.find(':')?;
    let val_start = rest[colon + 1..].trim_start();
    if !val_start.starts_with('"') {
        return None;
    }
    let mut out = String::new();
    let mut escaped = false;
    for ch in val_start[1..].chars() {
        if escaped {
            match ch {
                'n' => out.push('\n'),
                't' => out.push('\t'),
                '"' => out.push('"'),
                '\\' => out.push('\\'),
                other => out.push(other),
            }
            escaped = false;
        } else if ch == '\\' {
            escaped = true;
        } else if ch == '"' {
            return Some(out);
        } else {
            out.push(ch);
        }
    }
    None
}

pub fn extract_json_u32(raw: &str, key: &str) -> Option<u32> {
    let needle = format!("\"{key}\"");
    let pos = raw.find(&needle)?;
    let rest = &raw[pos + needle.len()..];
    let colon = rest.find(':')?;
    let val = rest[colon + 1..].trim_start();
    let digits: String = val.chars().take_while(|c| c.is_ascii_digit()).collect();
    digits.parse().ok()
}

pub fn extract_json_f64(raw: &str, key: &str) -> Option<f64> {
    let needle = format!("\"{key}\"");
    let pos = raw.find(&needle)?;
    let rest = &raw[pos + needle.len()..];
    let colon = rest.find(':')?;
    let val = rest[colon + 1..].trim_start();
    let num: String = val
        .chars()
        .take_while(|c| c.is_ascii_digit() || matches!(c, '.' | '-' | '+' | 'e' | 'E'))
        .collect();
    num.parse().ok()
}

pub fn format_cny(v: f64) -> String {
    if !v.is_finite(){return "—".into();}
    let cents=(v.abs()*100.).round() as i64;
    format!("{}{}.{:02}",if v<0. {"-"}else{""},format_int_commas(cents/100),cents%100)
}

pub fn format_wan(v: f64) -> String {
    if v >= 10_000.0 {
        format!("¥{:.1} 万", v / 10_000.0)
    } else if v <= 0.5 {
        "¥0".to_string()
    } else {
        format!("¥{}", format_cny(v))
    }
}

pub fn format_int_commas(v: i64) -> String {
    let neg = v < 0;
    let s = v.unsigned_abs().to_string();
    let mut out = String::with_capacity(s.len() + s.len() / 3 + 1);
    for (i, ch) in s.chars().enumerate() {
        let rem = s.len() - i;
        if i > 0 && rem.is_multiple_of(3) {
            out.push(',');
        }
        out.push(ch);
    }
    if neg {
        format!("-{out}")
    } else {
        out
    }
}
