use super::{ManufacturingProcess, ZoneKind};
use serde::{Deserialize, Serialize};

// =============================================================================
// ADR-09: Multi-Level Semantic Zoom & Full-Screen Focus
// =============================================================================

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ZoomLevel {
    L0System,
    L1Module,
    L2SubAssembly,
    L3Part,
}

impl ZoomLevel {
    pub fn code(&self) -> &'static str {
        match self {
            Self::L0System => "L0",
            Self::L1Module => "L1",
            Self::L2SubAssembly => "L2",
            Self::L3Part => "L3",
        }
    }

    pub fn label_zh(&self) -> &'static str {
        match self {
            Self::L0System => "L0 整机",
            Self::L1Module => "L1 组件",
            Self::L2SubAssembly => "L2 部件",
            Self::L3Part => "L3 单零件",
        }
    }

    pub fn from_str_loose(s: &str) -> Option<Self> {
        match s.trim().to_ascii_lowercase().as_str() {
            "l0" | "l0_system" | "system" | "0" => Some(Self::L0System),
            "l1" | "l1_module" | "module" | "1" => Some(Self::L1Module),
            "l2" | "l2_sub_assembly" | "l2_subassembly" | "sub_assembly" | "subassembly" | "2" => {
                Some(Self::L2SubAssembly)
            }
            "l3" | "l3_part" | "part" | "3" => Some(Self::L3Part),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ZoomBreadcrumb {
    pub level: ZoomLevel,
    pub target_id: String,
    pub label: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct FrozenInterface {
    pub id: String,
    pub name: String,
    pub anchor: String,
    pub constraint_rule: String,
    pub tolerance_spec: String,
    pub zone_kind: ZoneKind,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LocalVariant {
    pub id: String,
    pub code: String,
    pub name: String,
    pub process: ManufacturingProcess,
    pub local_cost_cny: f64,
    pub local_mass_g: Option<f64>,
    pub local_metric_label: String,
    pub local_metric_value: String,
    pub safety_factor: Option<f64>,
    pub deflection_mm: Option<f64>,
    pub bubble_up_robot_tco_cny: f64,
    pub bubble_up_delta_cny: f64,
    pub recommended: bool,
    pub feasible: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BubbleUpLedger {
    pub l3_part_name: String,
    pub l3_part_cost_cny: f64,
    pub l2_subassembly_name: String,
    pub l2_per_side_cost_cny: f64,
    pub l2_dual_arm_cost_cny: f64,
    pub l1_module_name: String,
    pub l1_module_cost_cny: f64,
    pub l0_whole_robot_tco_cny: f64,
    pub delta_vs_baseline_plan_b_cny: f64,
    pub symmetric_dual_arm: bool,
    pub reconciled: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ZoomScopeState {
    pub current_level: ZoomLevel,
    pub target_id: String,
    pub target_label: String,
    pub fullscreen: bool,
    pub ghost_opacity: f32,
    pub breadcrumbs: Vec<ZoomBreadcrumb>,
    pub frozen_interfaces: Vec<FrozenInterface>,
    pub local_variants: Vec<LocalVariant>,
    pub selected_variant_id: String,
    pub bubble_up_chain: BubbleUpLedger,
}
