//! Camera, stage selection, engineering summaries and display modes.
use super::*;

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
    pub revision: String,
    pub complete: bool,
    pub target: f32,
    pub note: String,
    pub load_kg: f32,
    pub parts: HashMap<String, FeaPartStress>,
    /// Per-part solver errors when a stress pass is incomplete (e.g. non-watertight
    /// or disconnected shell). Keeps partial per-part stress visible without ever
    /// marking the assembly `complete` or `all_safe`.
    pub part_errors: std::collections::BTreeMap<String, String>,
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
        if !self.complete || self.all_safe {
            return None;
        }
        let part = self.parts.get(&self.weakest_part_id)?;
        let displacement = part.tip_deflection_mm / part.deflection_limit_mm;
        if displacement > 1. && displacement >= self.target / part.min_fos {
            Some(format!(
                "挠度超限 · {:.3}/{:.2} mm",
                part.tip_deflection_mm, part.deflection_limit_mm
            ))
        } else if part.min_fos < self.target {
            Some(format!(
                "强度不足 · {:.2}/{:.2}×",
                part.min_fos, self.target
            ))
        } else {
            None
        }
    }

    pub fn label(&self) -> String {
        let version = self.revision.get(..6).unwrap_or("—");
        let value = if !self.complete {
            "未验证".to_string()
        } else {
            format!("{:.2}", self.weakest_fos)
        };
        format!("{value}/{:.2}× · {version}", self.target)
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
        Self {
            axis: SectionAxis::X,
            ratio: 0.5,
            reverse: false,
        }
    }
}

// =========================================================================
// ADR-18 Realigned 4-Stage Axis & Global Cost-Driven Allocator Types
// =========================================================================

#[derive(
    serde::Serialize,
    serde::Deserialize,
    Clone,
    Copy,
    Debug,
    Default,
    PartialEq,
    Eq,
    SerJson,
    DeJson,
)]
pub enum TopStage {
    #[default]
    Import,
    Allocate,
    Adapt,
    Ship,
}

#[derive(
    serde::Serialize,
    serde::Deserialize,
    Clone,
    Copy,
    Debug,
    Default,
    PartialEq,
    Eq,
    SerJson,
    DeJson,
)]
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
    /// Subtotals can be used for the verified members only.
    pub unpriced: usize,
    pub batch_qty: u32,
    pub strategy: GlobalStrategy,
    pub points: Vec<TcoBatchPoint>,
    pub available: [bool; 3],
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

#[derive(
    serde::Serialize,
    serde::Deserialize,
    Clone,
    Copy,
    Debug,
    Default,
    PartialEq,
    Eq,
    SerJson,
    DeJson,
)]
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

#[derive(
    serde::Serialize,
    serde::Deserialize,
    Clone,
    Copy,
    Debug,
    Default,
    PartialEq,
    Eq,
    SerJson,
    DeJson,
)]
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

#[derive(
    serde::Serialize,
    serde::Deserialize,
    Clone,
    Copy,
    Debug,
    Default,
    PartialEq,
    Eq,
    SerJson,
    DeJson,
)]
pub enum AdaptProcess {
    #[default]
    Fdm,
    Mold,
    Cnc,
    Sla,
    Sls,
    SheetMetal,
    VacuumCast,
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
            Self::Mold | Self::VacuumCast => ProcessKind::Mold,
            Self::Cnc | Self::SheetMetal => ProcessKind::Cnc,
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
            Self::SheetMetal => "钣金",
            Self::VacuumCast => "复模",
        }
    }
}
