use super::IngestReport;
use serde::{Deserialize, Serialize};

/// 4-stage unidirectional workflow axis from ADR-01 & HD_DESIGN_SPEC.md.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Stage {
    Brief,
    Explore,
    Tune,
    Ship,
}

/// 3D Stage viewport rendering mode from ADR-03 & HD_DESIGN_SPEC.md.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ViewportMode {
    Model,
    Zones,
    Force,
    Dfm,
}

/// Supported manufacturing processes across the 4-process hybrid pipeline.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ManufacturingProcess {
    FdmPetCf,
    SlaTough,
    Cnc6061,
    AluMold7075,
    AluMoldSteelInsert,
    SteelMold718H,
    ReuseOriginal,
    StandardFastener,
}

impl ManufacturingProcess {
    pub fn display_zh(&self) -> &'static str {
        match self {
            Self::FdmPetCf => "FDM PET-CF",
            Self::SlaTough => "SLA 韧性树脂",
            Self::Cnc6061 => "CNC 6061",
            Self::AluMold7075 => "7075 铝模",
            Self::AluMoldSteelInsert => "铝模+钢镶件",
            Self::SteelMold718H => "718H 钢模",
            Self::ReuseOriginal => "沿用原件",
            Self::StandardFastener => "标准紧固件/轴承",
        }
    }

    pub fn from_str_loose(s: &str) -> Option<Self> {
        match s.trim().to_ascii_lowercase().as_str() {
            "fdm" | "fdm_pet_cf" | "pet-cf" | "pet_cf" | "3d_print" => Some(Self::FdmPetCf),
            "sla" | "sla_tough" => Some(Self::SlaTough),
            "cnc" | "cnc_6061" | "cnc6061" | "6061" => Some(Self::Cnc6061),
            "alu" | "alu_mold" | "alu_mold_7075" | "7075" => Some(Self::AluMold7075),
            "alu_steel_insert" | "alu_mold_steel_insert" | "m02_alu_steel_insert" => {
                Some(Self::AluMoldSteelInsert)
            }
            "steel" | "steel_718h" | "steel_mold_718h" | "718h" => Some(Self::SteelMold718H),
            "reuse" | "reuse_original" => Some(Self::ReuseOriginal),
            "std" | "standard" | "standard_fastener" => Some(Self::StandardFastener),
            _ => None,
        }
    }
}

/// Optional mechanical targets. A blank design has no locked dimensions or servo.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct HardConstraints {
    pub arm_length_locked_mm: f64,
    pub base_spacing_locked_mm: f64,
    pub exterior_restyling_forbidden: bool,
    pub servo_model: String,
    pub servo_stall_torque_nm: f64,
    pub min_payload_g: f64,
    pub max_deflection_mm: f64,
    pub head_gimbal_sweep_deg: f64,
    pub initial_batch: u32,
    pub scale_batch_min: u32,
    pub scale_batch_max: u32,
}

impl Default for HardConstraints {
    fn default() -> Self {
        Self {
            arm_length_locked_mm: 0.0,
            base_spacing_locked_mm: 0.0,
            exterior_restyling_forbidden: false,
            servo_model: String::new(),
            servo_stall_torque_nm: 0.0,
            min_payload_g: 0.0,
            max_deflection_mm: 0.0,
            head_gimbal_sweep_deg: 0.0,
            initial_batch: 200,
            scale_batch_min: 1000,
            scale_batch_max: 5000,
        }
    }
}

#[derive(Debug, Default, Clone, Serialize, Deserialize)]
pub struct DesignBrief {
    pub project_name: String,
    pub intent_text: String,
    pub constraints: HardConstraints,
    pub enabled_processes: Vec<ManufacturingProcess>,
    pub ingest_report: Option<IngestReport>,
}

impl DesignBrief {
    pub fn blank(project_name: &str) -> DesignBrief {
        Self {
            project_name: project_name.to_owned(),
            ..Self::default()
        }
    }
}

/// Three-color spatial constraint semantics from ADR-03.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ZoneKind {
    Preserve,
    Avoid,
    Grow,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SpatialZone {
    pub id: String,
    pub kind: ZoneKind,
    pub label: String,
    pub anchor: String,
    pub part_ids: Vec<String>,
    pub locked: bool,
    pub rule_text: String,
    pub world_pos_mm: [f64; 3],
}

/// Imported designs start without restrictions or anchors from another model.
pub fn default_spatial_zones() -> Vec<SpatialZone> {
    Vec::new()
}
