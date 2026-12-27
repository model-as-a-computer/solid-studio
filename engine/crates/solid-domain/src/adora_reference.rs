//! The explicitly chosen Adora Nano and SO-102 comparison plans share these
//! archived inputs. Imported assemblies use their own geometry and constraints.
use super::{
    resolve_solidworks_home, DesignBrief, HardConstraints, ManufacturingProcess, SpatialZone,
    ViewportControlState, ZoneKind,
};

pub fn constraints() -> HardConstraints {
    HardConstraints {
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

pub fn brief() -> DesignBrief {
    DesignBrief {
            project_name: "Adora Nano / SO-102 强化升级".to_string(),
            intent_text: "保留现有工业外观与原底座 460 mm 安装位、保留 10-31 原加长臂展，换装 STS3250 舵机并移植 SO-ARM102 防断裂双侧支撑结构，满伸展负载 >= 300 g 且末端挠度 <= 3.5 mm，支持首批 200 台铝模/打印/CNC 混搭降本并平滑放量至 1k-5k 永久钢模。".to_string(),
            constraints: constraints(),
            enabled_processes: vec![
                ManufacturingProcess::FdmPetCf,
                ManufacturingProcess::Cnc6061,
                ManufacturingProcess::AluMoldSteelInsert,
                ManufacturingProcess::SteelMold718H,
            ],
            ingest_report: None,
        }
}

pub fn spatial_zones() -> Vec<SpatialZone> {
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

pub fn viewport() -> ViewportControlState {
    ViewportControlState {
        field_mode: "wavefront".into(),
        playback_ratio: 0.74,
        candidate_id: "G1".into(),
        ..Default::default()
    }
}

/// ADR-14 Portable Adora Nano visual STL mesh directory resolution across M3 and local Apple Silicon Macs.
pub fn resolve_adora_visual_meshes_dir() -> Option<std::path::PathBuf> {
    let sw_home = resolve_solidworks_home();
    let home = std::env::var("HOME").unwrap_or_else(|_| ".".to_owned());
    let candidates = [
        sw_home.join("refs/adora-nano/adora_nano/meshes/visual"),
        std::path::PathBuf::from(&home)
            .join("home/dorobot/aisle-studio/data/adora_nano/meshes/visual"),
        std::path::PathBuf::from(&home).join("solidworks/refs/adora-nano/adora_nano/meshes/visual"),
    ];
    candidates.into_iter().find(|p| p.is_dir())
}
