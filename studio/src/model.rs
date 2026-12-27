//! Desktop state shared by the controls and the viewport. Keep UI-only
//! serialization separate from the engine's checked, snake-case wire keys.
use makepad_micro_serde::*;
use std::collections::HashMap;
use std::path::{Path, PathBuf};

mod views;
pub use views::*;
mod molding;
pub use molding::*;
mod machining;
pub use machining::*;
mod printing;
pub use printing::*;
mod graph;
pub use graph::*;
mod beads;
pub use beads::*;
mod jobs;
pub use jobs::*;
mod projects;
pub use projects::*;
#[path = "eligibility.rs"]
pub(crate) mod eligibility;
use eligibility::AssignmentRules;
#[path = "allocation.rs"]
mod allocation;

#[derive(
    serde::Serialize,
    serde::Deserialize,
    Clone,
    Copy,
    Debug,
    Default,
    PartialEq,
    Eq,
    PartialOrd,
    Ord,
    Hash,
    SerJson,
    DeJson,
)]
pub enum ProcessKind {
    Mold,
    Cnc,
    SlsMjf,
    #[default]
    Fdm,
    Sla,
    StandardHardware,
}

impl From<solid_domain::ProcessKind> for ProcessKind {
    fn from(value: solid_domain::ProcessKind) -> Self {
        use solid_domain::ProcessKind as Wire;
        match value {
            Wire::Mold => Self::Mold,
            Wire::Cnc => Self::Cnc,
            Wire::SlsMjf => Self::SlsMjf,
            Wire::Fdm => Self::Fdm,
            Wire::Sla => Self::Sla,
            Wire::StandardHardware => Self::StandardHardware,
        }
    }
}

impl From<ProcessKind> for solid_domain::ProcessKind {
    fn from(value: ProcessKind) -> Self {
        match value {
            ProcessKind::Mold => Self::Mold,
            ProcessKind::Cnc => Self::Cnc,
            ProcessKind::SlsMjf => Self::SlsMjf,
            ProcessKind::Fdm => Self::Fdm,
            ProcessKind::Sla => Self::Sla,
            ProcessKind::StandardHardware => Self::StandardHardware,
        }
    }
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
        solid_domain::ProcessKind::from(self).as_str()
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

    pub fn from_wire(s: &str) -> Option<Self> {
        solid_domain::ProcessKind::from_str_loose(s)
            .filter(|k| k.as_str() == s)
            .map(Self::from)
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
pub enum DecisionState {
    #[default]
    Pending,
    Exploring,
    Committed,
}

impl DecisionState {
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

pub fn format_cny(v: f64) -> String {
    if !v.is_finite() {
        return "—".into();
    }
    let cents = (v.abs() * 100.).round() as i64;
    format!(
        "{}{}.{:02}",
        if v < 0. { "-" } else { "" },
        format_int_commas(cents / 100),
        cents % 100
    )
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
