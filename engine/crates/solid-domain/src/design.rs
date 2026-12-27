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

/// Non-negotiable brownfield engineering constraints for Adora Nano upgrade.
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
            arm_length_locked_mm: 465.79,
            base_spacing_locked_mm: 460.0,
            exterior_restyling_forbidden: true,
            servo_model: "STS3250".to_string(),
            servo_stall_torque_nm: 4.90,
            min_payload_g: 300.0,
            max_deflection_mm: 3.5,
            head_gimbal_sweep_deg: 352.0,
            initial_batch: 200,
            scale_batch_min: 1000,
            scale_batch_max: 5000,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DesignBrief {
    pub project_name: String,
    pub intent_text: String,
    pub constraints: HardConstraints,
    pub enabled_processes: Vec<ManufacturingProcess>,
    pub ingest_report: Option<IngestReport>,
}

impl DesignBrief {
    pub fn blank(project_name: &str) -> DesignBrief {
        DesignBrief {
            project_name: project_name.to_string(),
            intent_text: String::new(),
            constraints: HardConstraints {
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
            },
            enabled_processes: Vec::new(),
            ingest_report: None,
        }
    }
}

impl Default for DesignBrief {
    fn default() -> Self {
        Self {
            project_name: "Adora Nano / SO-102 强化升级".to_string(),
            intent_text: "保留现有工业外观与原底座 460 mm 安装位、保留 10-31 原加长臂展，换装 STS3250 舵机并移植 SO-ARM102 防断裂双侧支撑结构，满伸展负载 >= 300 g 且末端挠度 <= 3.5 mm，支持首批 200 台铝模/打印/CNC 混搭降本并平滑放量至 1k-5k 永久钢模。".to_string(),
            constraints: HardConstraints::default(),
            enabled_processes: vec![
                ManufacturingProcess::FdmPetCf,
                ManufacturingProcess::Cnc6061,
                ManufacturingProcess::AluMoldSteelInsert,
                ManufacturingProcess::SteelMold718H,
            ],
            ingest_report: None,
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

pub fn default_spatial_zones() -> Vec<SpatialZone> {
    vec![
        SpatialZone {
            id: "zone_preserve_base".to_string(),
            kind: ZoneKind::Preserve,
            label: "原底座 460 mm 安装位与外观大壳".to_string(),
            anchor: "@base_mount_460mm".to_string(),
            part_ids: vec![
                "base_link".to_string(),
                "M01_front_shell".to_string(),
                "M02_bottom_shell".to_string(),
                "dz_gdb_base_plate".to_string(),
            ],
            locked: true,
            rule_text: "严禁改动 460.0 mm 双臂中心距与工业外观 A 面".to_string(),
            world_pos_mm: [111.1, 0.0, 266.15],
        },
        SpatialZone {
            id: "zone_avoid_gimbal".to_string(),
            kind: ZoneKind::Avoid,
            label: "头部 352° 云台回转避让包络".to_string(),
            anchor: "@head_gimbal_352".to_string(),
            part_ids: vec!["head_pan".to_string(), "head_tilt".to_string()],
            locked: true,
            rule_text: "保持头部云台 352° 回转空间零干涉".to_string(),
            world_pos_mm: [75.0, 0.0, 372.4],
        },
        SpatialZone {
            id: "zone_grow_shoulders".to_string(),
            kind: ZoneKind::Grow,
            label: "双臂肩座与大臂防断裂强化区".to_string(),
            anchor: "@left_shoulder_mount".to_string(),
            part_ids: vec![
                "left_shoulder".to_string(),
                "left_upper_arm".to_string(),
                "right_shoulder".to_string(),
                "right_upper_arm".to_string(),
            ],
            locked: false,
            rule_text: "移植 SO-ARM102 双侧轴承环与 CNC 6061 加强结构，保留原臂长".to_string(),
            world_pos_mm: [111.1, 230.0, 266.15],
        },
    ]
}
