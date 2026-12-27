use serde::{Deserialize, Serialize};

/// A short label of at most this many Unicode scalar values. Keep the full
/// identifier for equality checks and evidence verification.
pub fn prefix(value: &str, count: usize) -> &str {
    value.char_indices().nth(count).map_or(value, |(n, _)| &value[..n])
}

#[test]
fn id_labels_handle_empty_short_and_multibyte_input() {
    assert_eq!(prefix("𐐀零一", 2), "𐐀零");
    assert_eq!(prefix("", 12), "");
    assert_eq!(prefix("abcd", 10), "abcd");
    assert_eq!(prefix("0ab1234", 3), "0ab");
}

pub mod chat;
pub mod drawing;
pub mod procurement;
pub mod storage;
pub mod layer_strength;

/// Shared spelling of component filenames in the issued inventory. The producer
/// refuses collisions before writing, including case and punctuation variants.
pub fn delivery_slug(raw: &str) -> String {
    let s: String = raw
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || c == '_' || c == '-' {
                c.to_ascii_lowercase()
            } else {
                '_'
            }
        })
        .collect();
    let trimmed = s.trim_matches('_');
    if trimmed.is_empty() {
        "part".to_string()
    } else {
        trimmed.to_string()
    }
}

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

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct StepAssetReport {
    pub file_name: String,
    pub path: String,
    pub size_bytes: u64,
    pub sha256: String,
    pub schema: String,
    pub originator: String,
    pub manifold_solid_brep: usize,
    pub advanced_face: usize,
    pub b_spline_surface_with_knots: usize,
    pub cylindrical_surface: usize,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct UrdfReport {
    pub path: String,
    pub sha256: String,
    pub robot_name: String,
    pub link_count: usize,
    pub joint_count: usize,
    pub left_shoulder_xyz_m: [f64; 3],
    pub right_shoulder_xyz_m: [f64; 3],
    pub dual_arm_spacing_mm: f64,
    pub arm_chain_segments_mm: Vec<(String, f64)>,
    pub arm_reach_mm: f64,
    pub finger_tip_offset_mm: f64,
    pub head_pan_lower_deg: f64,
    pub head_pan_upper_deg: f64,
    pub head_pan_span_deg: f64,
    pub baseline_arm_effort_nm: f64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CatalogPart {
    pub seq: u32,
    pub part_code: String,
    pub name: String,
    pub dimensions_mm: String,
    pub qty_per_unit: u32,
    pub net_weight_g: f64,
    pub mold_code: Option<String>,
    pub tonnage: Option<String>,
    pub material: String,
    pub is_internal_bracket: bool,
    pub m3x8_inserts: u32,
    pub m2x6_inserts: u32,
    pub notes: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct XlsAssetChecksum {
    pub file_name: String,
    pub path: String,
    pub size_bytes: u64,
    pub sha256: String,
    pub ole2_magic_valid: bool,
    pub verified_tokens: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct So102AssetReport {
    pub root_dir: String,
    pub follower_step_count: usize,
    pub follower_stl_count: usize,
    pub has_clamp_d60: bool,
    pub has_clamp_d61: bool,
    pub has_clamp_d62: bool,
    pub has_urdf: bool,
    pub has_mass_properties: bool,
    pub verified_key_files: Vec<(String, String)>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct IngestReport {
    pub urdf: UrdfReport,
    pub step_files: Vec<StepAssetReport>,
    pub so102: So102AssetReport,
    pub xls_files: Vec<XlsAssetChecksum>,
    pub base_catalog: Vec<CatalogPart>,
    pub internal_bracket_count: usize,
    pub baseline_steel_mold_count: usize,
    pub total_m3x8_inserts: u32,
    pub total_m2x6_inserts: u32,
    pub total_heat_set_inserts: u32,
    pub weak_zones: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PhysicsResult {
    pub plan_id: String,
    pub payload_g: f64,
    pub arm_reach_mm: f64,
    pub tip_deflection_mm: f64,
    pub deflection_delta_pct_vs_baseline: f64,
    pub deflection_pass: bool,
    pub max_von_mises_mpa: f64,
    pub material_yield_mpa: f64,
    pub safety_factor: f64,
    pub j2_required_torque_nm: f64,
    pub sts3250_torque_nm: f64,
    pub torque_margin_ratio: f64,
    pub gimbal_clearance_deg: f64,
    pub gimbal_clearance_mm: f64,
    pub gimbal_clear: bool,
    pub segment_deflections_mm: Vec<(String, f64)>,
    pub fracture_risk: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CandidatePlan {
    pub id: String,
    pub code: String,
    pub name: String,
    pub summary: String,
    pub batch_volume: u32,
    pub unit_tco_cny: f64,
    pub upfront_mold_cny: f64,
    pub mold_count: u32,
    pub physics: PhysicsResult,
    pub recommended: bool,
    pub pareto_optimal: bool,
    pub badge: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ProposalStatus {
    Pending,
    GhostPreview,
    Accepted,
    Declined,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MetricDelta {
    pub label: String,
    pub before: String,
    pub after: String,
    pub improved: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ProposalSnapshot {
    pub proposal_id: String,
    pub version: u32,
    pub title: String,
    pub status: ProposalStatus,
    pub ghost_enabled: bool,
    pub temp_tab_active: bool,
    pub camera_follow_anchor: String,
    pub deltas: Vec<MetricDelta>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DfmSeverity {
    Error,
    Warning,
    Pass,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DfmOption {
    pub id: String,
    pub label: String,
    pub summary: String,
    pub recommended_for_batch: String,
    pub upfront_delta_cny: f64,
    pub mold_life_shots: u32,
    pub exterior_unchanged: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DfmFinding {
    pub id: String,
    pub part_code: String,
    pub title: String,
    pub process: ManufacturingProcess,
    pub severity: DfmSeverity,
    pub action_required: bool,
    pub resolved: bool,
    pub selected_option: Option<String>,
    pub plain_explanation: String,
    pub business_impact: String,
    pub world_pos_mm: [f64; 3],
    pub options: Vec<DfmOption>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DfmInspectionReport {
    pub plan_id: String,
    pub batch_volume: u32,
    pub action_required: Vec<DfmFinding>,
    pub passed: Vec<DfmFinding>,
    pub all_resolved: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BomLineItem {
    pub id: String,
    pub group_id: String,
    pub name: String,
    pub part_summary: String,
    pub qty_per_unit: u32,
    pub process: ManufacturingProcess,
    pub allowed_processes: Vec<ManufacturingProcess>,
    pub mold_count: u32,
    pub upfront_mold_cny: f64,
    pub mold_amort_per_unit_cny: f64,
    pub piece_cost_per_unit_cny: f64,
    pub unit_total_cny: f64,
    pub mold_life_shots: Option<u32>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BomGroup {
    pub id: String,
    pub title: String,
    pub subtotal_unit_cny: f64,
    pub items: Vec<BomLineItem>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CostRampPoint {
    pub batch_volume: u32,
    pub hybrid_alu_unit_cny: f64,
    pub hybrid_auto_switch_unit_cny: f64,
    pub steel_17_baseline_unit_cny: f64,
    pub alu_retooling_penalty_applied: bool,
    pub recommended_tooling: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BomLedger {
    pub batch_volume: u32,
    pub groups: Vec<BomGroup>,
    pub unit_tco_cny: f64,
    pub baseline_steel_unit_tco_cny: f64,
    pub unit_savings_pct: f64,
    pub mold_count: u32,
    pub upfront_mold_cny: f64,
    pub baseline_steel_mold_count: u32,
    pub baseline_steel_upfront_cny: f64,
    pub upfront_savings_cny: f64,
    pub upfront_savings_pct: f64,
    pub m3x8_inserts: u32,
    pub m2x6_inserts: u32,
    pub total_inserts: u32,
    pub inflection_volume: u32,
    pub ramp_curve: Vec<CostRampPoint>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct GateCheck {
    pub id: String,
    pub code: String,
    pub title: String,
    pub passed: bool,
    pub detail: String,
    pub remediation_stage: Stage,
}

/// Release requires one successful verdict for each distinct control.
pub fn passed_all_gates(gates: &[GateCheck]) -> bool {
    const EXPECTED: [&str; 8] = ["G1", "G2", "G3", "G4", "G5", "G6", "G7", "G8"];
    gates.len() == EXPECTED.len()
        && EXPECTED.iter().all(|id| gates.iter().any(|g| g.id == *id && g.passed))
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DeliveryFileRecord {
    pub bucket: String,
    pub relative_path: String,
    pub format: String,
    pub size_bytes: u64,
    pub sha256: String,
    pub summary: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DeliveryManifest {
    pub project_name: String,
    pub generated_at_utc: String,
    pub output_dir: String,
    pub zip_path: String,
    pub zip_sha256: String,
    pub batch_volume: u32,
    pub unit_tco_cny: f64,
    pub all_gates_passed: bool,
    pub gates: Vec<GateCheck>,
    pub files: Vec<DeliveryFileRecord>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct StudioState {
    pub active_stage: Stage,
    pub viewport_mode: ViewportMode,
    pub batch_volume: u32,
    pub selected_plan_id: String,
    pub brief: DesignBrief,
    pub zones: Vec<SpatialZone>,
    pub zoom: ZoomScopeState,
    pub baseline_physics: PhysicsResult,
    pub candidates: Vec<CandidatePlan>,
    pub active_proposal: ProposalSnapshot,
    pub dfm: DfmInspectionReport,
    pub bom: BomLedger,
    pub gates: Vec<GateCheck>,
    pub last_delivery: Option<DeliveryManifest>,
}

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

// =============================================================================
// ADR-10 Part A: Real Open CASCADE (OCCT) B-Rep Geometry Engine Models
// =============================================================================

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct OcctInspectReport {
    pub input_path: String,
    pub occt_version: String,
    pub solid_count: usize,
    pub shell_count: usize,
    pub face_count: usize,
    pub edge_count: usize,
    pub bbox_min_mm: [f64; 3],
    pub bbox_max_mm: [f64; 3],
    pub dims_mm: [f64; 3],
    pub volume_cm3: f64,
    pub surface_area_cm2: f64,
    pub brep_valid: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct OcctDfmEditRequest {
    pub input_step: String,
    pub output_step: String,
    pub output_stl: Option<String>,
    pub draft_deg: Option<f64>,
    pub fillet_mm: Option<f64>,
    pub coring_mm: Option<f64>,
    pub shrinkage_pct: Option<f64>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct OcctDfmEditResult {
    #[serde(default,skip_serializing_if="Option::is_none")]
    pub cavity_measurement: Option<solid_geometry::dfm::cavity::Measurement>,
    pub input_path: String,
    pub output_step_path: String,
    pub output_stl_path: Option<String>,
    pub occt_version: String,
    pub operations_applied: Vec<String>,
    pub before: OcctInspectReport,
    pub after: OcctInspectReport,
    pub scale_factor_applied: f64,
    pub output_step_sha256: String,
    pub output_step_size_bytes: u64,
    pub brep_check_passed: bool,
}

// =============================================================================
// ADR-10 Part B: Dual-Layer Injection Moldflow Models
// =============================================================================

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PolymerMaterial {
    pub id: String,
    pub polymer_type: String,
    pub grade_name: String,
    pub producer: String,
    pub mfi_spec: String,
    // Cross-WLF viscosity parameters
    pub cross_n: f64,
    pub cross_tau_star_pa: f64,
    pub wlf_d1_pa_s: f64,
    pub wlf_d2_k: f64,
    pub wlf_d3_k_per_pa: f64,
    pub wlf_a1: f64,
    pub wlf_a2_tilde_k: f64,
    // 2-Domain Tait PVT parameters (melt & solid)
    pub tait_b5_k: f64,
    pub tait_b6_k_per_pa: f64,
    pub tait_b1m_m3_per_kg: f64,
    pub tait_b2m_m3_per_kg_k: f64,
    pub tait_b3m_pa: f64,
    pub tait_b4m_per_k: f64,
    pub tait_b1s_m3_per_kg: f64,
    pub tait_b2s_m3_per_kg_k: f64,
    pub tait_b3s_pa: f64,
    pub tait_b4s_per_k: f64,
    // Thermal & processing envelope
    pub cp_j_per_kg_k: f64,
    pub k_thermal_w_per_m_k: f64,
    pub melt_temp_min_c: f64,
    pub melt_temp_c: f64,
    pub melt_temp_max_c: f64,
    pub mold_temp_min_c: f64,
    pub mold_temp_c: f64,
    pub mold_temp_max_c: f64,
    pub eject_temp_c: f64,
    pub freeze_temp_c: f64,
    pub max_shear_rate_s: f64,
    pub shrinkage_pct: f64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct FactoryMoldflowIssue {
    pub kind: String,
    pub slide_number: u32,
    pub problem_description: String,
    pub advisor_solutions: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct FactoryChartReading {
    pub key: String,
    pub slide_number: u32,
    pub media_path: String,
    pub media_sha256: String,
    pub label: String,
    pub unit: String,
    pub upper_limit: f64,
    pub scale_kind: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct FactoryPptxReport {
    pub path: String,
    pub sha256: String,
    pub slide_count: usize,
    pub embedded_media_count: usize,
    pub report_title: String,
    pub report_city: String,
    pub report_date: String,
    pub part_dims_mm: [f64; 3],
    pub element_count: usize,
    pub node_count: usize,
    pub polymer_type: String,
    pub grade_name: String,
    pub producer: String,
    pub mfi_spec: String,
    pub melt_temp_range_c: [f64; 2],
    pub mold_temp_range_c: [f64; 2],
    pub eject_temp_c: f64,
    pub freeze_temp_c: f64,
    pub filling_time_s: f64,
    pub packing_time_s: f64,
    pub melt_temp_c: f64,
    pub mold_temp_c: f64,
    pub max_machine_pressure_mpa: f64,
    /// Optional readings of chart scale labels, never machine measurements.
    #[serde(default)]
    pub chart_readings: Vec<FactoryChartReading>,
    pub max_cavity_pressure_mpa: Option<f64>,
    #[serde(default)]
    pub max_sprue_pressure_mpa: Option<f64>,
    pub clamping_force_ton: Option<f64>,
    pub max_temp_c: Option<f64>,
    pub max_shear_rate_s: Option<f64>,
    pub max_cooling_time_s: Option<f64>,
    pub advisor_issues: Vec<FactoryMoldflowIssue>,
    pub blank_conclusion_slide_detected: bool,
    pub blank_conclusion_text: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct GatePoint {
    pub id: String,
    pub label: String,
    pub pos_mm: [f64; 3],
    pub diameter_mm: f64,
    pub valve_delay_s: f64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ClampingTimePoint {
    pub time_s: f64,
    pub fill_pct: f64,
    pub clamping_force_ton: f64,
    pub sprue_pressure_mpa: f64,
}

/// Reference budget for the original M02 runner options. These are
/// scenario assumptions shared by the quote and BOM, not solver results.
pub fn m02_reference_quote(id:&str)->Option<(u32,f64)>{
    match id {
        "G0"=>Some((2200,68.0)),
        "G1"=>Some((3500,54.0)),
        "G2"=>Some((3100,59.0)),
        "G3"=>Some((3800,53.0)),
        _=>None,
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MoldflowCandidateResult {
    #[serde(default)]
    pub geometry_source:String,
    #[serde(default)]
    pub study_kind:String,
    #[serde(default)]
    pub price_basis:String,
    #[serde(default)]
    pub peak_cavity_pressure_mpa:f64,
    #[serde(default)]
    pub nominal_wall_mm:f64,
    #[serde(default)]
    pub nominal_volume_cm3:f64,
    pub candidate_id: String,
    pub name: String,
    pub runner_kind: String,
    pub gates: Vec<GatePoint>,
    pub mesh_triangles: usize,
    pub mesh_dims_mm: [f64; 3],
    pub solve_time_ms: u64,
    pub fill_time_s: f64,
    pub max_injection_pressure_mpa: f64,
    pub peak_clamping_force_ton: f64,
    pub recommended_press_ton: Option<u32>,
    pub peak_melt_temp_c: f64,
    pub peak_shear_rate_s: f64,
    pub degradation_risk: bool,
    pub front_cosmetic_weld_line: bool,
    pub weld_line_count: usize,
    pub air_trap_count: usize,
    pub vent_locations_mm: Vec<[f64; 3]>,
    pub cooling_time_alu_7075_s: f64,
    pub cooling_time_steel_718h_s: f64,
    pub estimated_cycle_time_s: f64,
    pub alu_7075_expected_shots: Option<u32>,
    pub m02_piece_cost_cny: Option<f64>,
    pub m02_piece_delta_cny: Option<f64>,
    pub robot_tco_cny: Option<f64>,
    pub clamping_curve: Vec<ClampingTimePoint>,
    pub alu_safety_limit_pass: bool,
    pub recommended: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct OpenFoamCaseSummary {
    pub candidate_id: String,
    pub case_dir: String,
    pub files_generated: Vec<String>,
    pub solver: String,
    pub docker_available: bool,
    #[serde(default = "default_true")]
    pub zero_docker: bool,
    #[serde(default)]
    pub native_openfoam_available: bool,
    pub verification_status: String,
    pub viscosity_235c_1000s_pa_s: f64,
    pub tait_density_235c_50mpa_kg_m3: f64,
}

fn default_true() -> bool {
    true
}

/// ADR-12 Interactive 3D Viewport Control State synchronized between Agent (`solid-mcp`) and UI.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ViewportControlState {
    pub camera_preset: String,
    pub projection: String,
    pub section_axis: String,
    pub section_ratio: f64,
    pub field_mode: String,
    pub playback_ratio: f64,
    pub candidate_id: String,
}

impl Default for ViewportControlState {
    fn default() -> Self {
        Self {
            camera_preset: "iso".to_string(),
            projection: "perspective".to_string(),
            section_axis: "none".to_string(),
            section_ratio: 0.50,
            field_mode: "wavefront".to_string(),
            playback_ratio: 0.74,
            candidate_id: "G1".to_string(),
        }
    }
}

/// ADR-12 Interactive `< 50 ms` 3D Surface Gate-Drag Result.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MoldflowDragGateResult {
    pub part_id: String,
    pub candidate_id: String,
    pub gate_index: usize,
    pub requested_pos_mm: [f64; 3],
    pub snapped_pos_mm: [f64; 3],
    pub solve_time_ms: u64,
    pub before_clamping_ton: f64,
    pub after_clamping_ton: f64,
    pub clamping_delta_ton: f64,
    pub before_peak_temp_c: f64,
    pub after_peak_temp_c: f64,
    pub before_robot_tco_cny: f64,
    pub after_robot_tco_cny: f64,
    pub alu_safety_pass: bool,
    pub mfield_path: Option<String>,
    pub mfield_size_bytes: u64,
    pub candidate: MoldflowCandidateResult,
}

#[derive(Debug,Clone,Serialize,Deserialize)]
pub struct VolumeFillSample{
    pub time_s:f64,
    pub fill_pct:f64,
}

/// ADR-13 Native Zero-Docker Apple Silicon `OpenFOAM.app` Environment Detection.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct NativeOpenFoamEnv {
    /// A complete set of paths is configured, pending a live probe.
    pub available: bool,
    #[serde(default)]
    pub detection: String,
    pub zero_docker: bool,
    pub openfoam_app_path: Option<String>,
    pub openfoam_version: Option<String>,
    pub openfoam_cli_path: Option<String>,
    pub wmake_plugin_path: Option<String>,
    pub wmake_plugin_compiled: bool,
}

/// ADR-13 Per-Candidate Real 3D OpenFOAM Solve Telemetry.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Native3dCandidateReport {
    #[serde(default)]
    pub timeline:Vec<VolumeFillSample>,
    #[serde(default)]
    pub plugin_log_sample:Vec<String>,
    pub candidate_id: String,
    pub name: String,
    pub runner_kind: String,
    pub num_gates: usize,
    pub gates_mm: Vec<[f64; 3]>,
    pub mesh_cells: usize,
    pub solve_wall_s: f64,
    pub timesteps: usize,
    pub written_frames: usize,
    #[serde(default)]
    pub final_3d_fill_pct: Option<f64>,
    #[serde(default)]
    pub raw_openfoam_peak_p_mpa: Option<f64>,
    pub mu_crosswlf_mean_pa_s: f64,
    pub rho_tait_mean_kg_m3: f64,
    pub fill_time_s: f64,
    pub peak_cavity_pressure_mpa: f64,
    pub peak_clamping_ton: Option<f64>,
    pub peak_temp_c: f64,
    pub cycle_time_s: Option<f64>,
    pub front_weld_eliminated: Option<bool>,
    pub alu_7075_shots: Option<u32>,
    pub m02_piece_cost_cny: Option<f64>,
    pub robot_tco_cny: Option<f64>,
    pub mold_upfront_delta_cny: Option<f64>,
    pub mfield_path: String,
    pub mfield_size_bytes: u64,
    pub mfield_sha256: String,
}

/// ADR-13 Three-Way Physical Reconciliation Report (`reconciliation_3d.json`).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Native3dReconciliationReport {
    /// A cache never establishes that a solver ran on this request.
    #[serde(default)]
    pub source_kind:String,
    #[serde(default)]
    pub executed_now:bool,
    #[serde(default)]
    pub limitations:Vec<String>,
    pub schema_version: String,
    pub part_id: String,
    pub resin: String,
    pub openfoam_version: String,
    pub openfoam_app_path: String,
    pub zero_docker: bool,
    pub wmake_plugin_path: String,
    pub wmake_plugin_sha256: String,
    pub solver_used: String,
    pub mesh_method: String,
    pub meshbin_path: String,
    pub meshbin_sha256: String,
    pub meshbin_triangles: usize,
    pub total_batch_wall_s: f64,
    #[serde(default)]
    pub layer1_vs_3d_match_pct: Option<f64>,
    pub recommended_id: String,
    pub candidates: Vec<Native3dCandidateReport>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MoldflowReconciliationReport {
    pub part_id: String,
    pub resin: PolymerMaterial,
    pub factory_baseline: Option<FactoryPptxReport>,
    pub candidates: Vec<MoldflowCandidateResult>,
    pub recommended_candidate_id: String,
    pub openfoam_cases: Vec<OpenFoamCaseSummary>,
    pub alu_clamping_safe_limit_ton: f64,
}

/// ADR-14 Portable workspace root resolution (`SOLIDWORKS_HOME`):
/// 1. `$SOLIDWORKS_HOME` (or legacy `$SOLIDWORKS_ROOT`) if set and exists
/// 2. `<current_exe_dir>/..` (if `projects/` or `out/` exists next to `bin/`) or `<current_exe_dir>/../..` (for `<root>/out/bin/`)
/// 3. `$HOME/home/solidworks` (if exists — user local Apple Silicon Mac)
/// 4. `$HOME/solidworks` (M3 studio host fallback)
pub fn resolve_solidworks_home() -> std::path::PathBuf {
    for var in ["SOLIDWORKS_HOME", "SOLIDWORKS_ROOT"] {
        if let Ok(val) = std::env::var(var) {
            let p = std::path::PathBuf::from(val.trim());
            if !val.trim().is_empty() && p.exists() {
                return p;
            }
        }
    }
    if let Ok(exe) = std::env::current_exe() {
        if let Some(exe_dir) = exe.parent() {
            if let Some(p1) = exe_dir.parent() {
                if p1.join("projects").is_dir() || p1.join("out").is_dir() {
                    return p1.to_path_buf();
                }
                if let Some(p2) = p1.parent() {
                    if p2.join("projects").is_dir() || p2.join("out").is_dir() {
                        return p2.to_path_buf();
                    }
                }
            }
        }
    }
    let home = std::env::var("HOME").unwrap_or_else(|_| ".".to_owned());
    let local_mac = std::path::PathBuf::from(&home).join("home/solidworks");
    if local_mac.exists() {
        return local_mac;
    }
    std::path::PathBuf::from(&home).join("solidworks")
}

/// ADR-14 Portable Adora Nano visual STL mesh directory resolution across M3 and local Apple Silicon Macs.
pub fn resolve_adora_visual_meshes_dir() -> Option<std::path::PathBuf> {
    let sw_home = resolve_solidworks_home();
    let home = std::env::var("HOME").unwrap_or_else(|_| ".".to_owned());
    let candidates = [
        sw_home.join("refs/adora-nano/adora_nano/meshes/visual"),
        std::path::PathBuf::from(&home).join("home/dorobot/aisle-studio/data/adora_nano/meshes/visual"),
        std::path::PathBuf::from(&home).join("solidworks/refs/adora-nano/adora_nano/meshes/visual"),
    ];
    candidates.into_iter().find(|p| p.is_dir())
}

// =============================================================================
// ADR-14 Direct 3D Print Bay Types (Slicer, Plate Manifest, Virtual/LAN Printers)
// =============================================================================

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AmsTray {
    pub tray_index: usize,
    pub label: String,
    pub material: String,
    pub color_name: String,
    pub color_hex: String,
    pub remaining_grams: f64,
    pub nozzle_temp_c: f64,
    pub bed_temp_c: f64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PrinterDeviceInfo {
    pub printer_id: String,
    pub name: String,
    pub model: String,
    pub protocol: String,
    pub is_virtual: bool,
    pub online: bool,
    pub bed_mm: [f64; 3],
    pub nozzle_current_c: f64,
    pub nozzle_target_c: f64,
    pub bed_current_c: f64,
    pub bed_target_c: f64,
    pub state: String,
    pub active_tray_index: usize,
    pub ams_trays: Vec<AmsTray>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct NestedPlatePart {
    pub index: usize,
    /// XYZ positions in millimetres, before any plate translation.
    #[serde(default)]
    pub source_mesh_sha256: String,
    #[serde(default)]
    pub translation_mm: [f64;3],
    #[serde(default)]
    pub first_layer_moves: usize,
    pub part_id: String,
    pub display_name: String,
    pub source_stl: String,
    pub pos_xy_mm: [f64; 2],
    pub size_mm: [f64; 3],
    pub triangles: usize,
    pub overhang_warnings: usize,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PrintPlateManifest {
    pub schema_version: String,
    #[serde(default)]
    pub review_only: bool,
    #[serde(default)]
    pub slicer_engine: String,
    #[serde(default)]
    pub gcode_path: String,
    #[serde(default)]
    pub gcode_sha256: String,
    #[serde(default)]
    pub beads_path: String,
    #[serde(default)]
    pub beads_sha256: String,
    #[serde(default)]
    pub bed_origin: String,
    pub plate_id: String,
    pub printer_id: String,
    pub material: String,
    pub part_count: usize,
    pub bed_mm: [u32; 3],
    pub layer_height_mm: f64,
    pub total_layers: u32,
    pub preview_layer: u32,
    pub preview_z_mm: f64,
    pub filament_grams: f64,
    pub filament_cost_cny: f64,
    pub estimated_time_min: u32,
    pub estimated_time_label: String,
    pub overhang_warnings: u32,
    pub first_layer_ok: bool,
    #[serde(default,skip_serializing_if="Option::is_none")]
    pub printing_bucket_tco_cny: Option<f64>,
    #[serde(default,skip_serializing_if="Option::is_none")]
    pub molds_saved: Option<u32>,
    #[serde(default,skip_serializing_if="Option::is_none")]
    pub robot_tco_cny: Option<f64>,
    pub gcode_3mf_path: String,
    pub gcode_3mf_size_bytes: u64,
    pub gcode_3mf_sha256: String,
    pub preview_meshbin_path: String,
    pub preview_meshbin_size_bytes: u64,
    pub preview_meshbin_sha256: String,
    pub manifest_json_path: String,
    pub total_triangles: usize,
    pub parts: Vec<NestedPlatePart>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PrinterJobStatus {
    pub printer_id: String,
    pub printer_name: String,
    pub state: String,
    pub job_name: Option<String>,
    pub plate_job_path: Option<String>,
    pub ams_tray_index: usize,
    pub ams_material: String,
    pub current_layer: u32,
    pub total_layers: u32,
    pub current_z_mm: f64,
    pub progress_pct: f64,
    pub remaining_min: u32,
    pub nozzle_current_c: f64,
    pub nozzle_target_c: f64,
    pub bed_current_c: f64,
    pub bed_target_c: f64,
    pub first_layer_ok: bool,
    pub eight_gates_passed: bool,
    pub message: String,
}

// =============================================================================
// ADR-15 Universal Zero-Hardcoding Assembly Engine + Real Fab Beads Types (v2.0)
// =============================================================================

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ProcessKind {
    Mold,
    Cnc,
    SlsMjf,
    Fdm,
    Sla,
    StandardHardware,
}

impl ProcessKind {
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::Mold => "mold",
            Self::Cnc => "cnc",
            Self::SlsMjf => "sls_mjf",
            Self::Fdm => "fdm",
            Self::Sla => "sla",
            Self::StandardHardware => "standard_hardware",
        }
    }

    pub fn from_str_loose(s: &str) -> Option<Self> {
        let low = s.trim().to_ascii_lowercase();
        match low.as_str() {
            "mold" | "injection" | "injection_mold" | "alu_mold" | "steel_mold" | "开模" | "注塑" => {
                Some(Self::Mold)
            }
            "cnc" | "cnc_6061" | "machining" | "机加" => Some(Self::Cnc),
            "sls" | "mjf" | "sls_mjf" | "sls/mjf" | "pa12" | "pa12_gf" | "nylon_sinter" | "尼龙烧结" | "烧结" => {
                Some(Self::SlsMjf)
            }
            "fdm" | "3dp" | "print" | "petg" | "pet_cf" | "打印" => Some(Self::Fdm),
            "sla" | "resin" | "光敏" => Some(Self::Sla),
            "standard_hardware" | "standard" | "hardware" | "cots" | "buy" | "外购" | "标准件" => {
                Some(Self::StandardHardware)
            }
            _ => None,
        }
    }

    pub fn display_zh(&self) -> &'static str {
        match self {
            Self::Mold => "注塑开模",
            Self::Cnc => "CNC 金属机加",
            Self::SlsMjf => "SLS/MJF 尼龙烧结",
            Self::Fdm => "FDM 3D 打印",
            Self::Sla => "SLA 光敏树脂",
            Self::StandardHardware => "外购标准件/沿用",
        }
    }

    /// Exact ADR-20 / HD_DESIGN_SPEC Section 13 6-color process palette (`[r, g, b, a]`).
    pub fn rgba(&self) -> [f32; 4] {
        match self {
            Self::Fdm => [0.922, 0.541, 0.204, 1.0],              // #eb8a34 Warm Orange
            Self::Sla => [0.643, 0.471, 0.949, 1.0],              // #a478f2 Violet
            Self::Cnc => [0.333, 0.604, 1.000, 1.0],              // #559aff Steel Blue
            Self::SlsMjf => [0.149, 0.816, 0.808, 1.0],           // #26d0ce Turquoise
            Self::Mold => [0.314, 0.784, 0.522, 1.0],             // #50c885 Emerald Green
            Self::StandardHardware => [0.553, 0.580, 0.651, 1.0], // #8d94a6 Cool Satin Grey
        }
    }

    pub fn color_hex(&self) -> &'static str {
        match self {
            Self::Mold => "#50c885",
            Self::Cnc => "#559aff",
            Self::SlsMjf => "#26d0ce",
            Self::Fdm => "#eb8a34",
            Self::Sla => "#a478f2",
            Self::StandardHardware => "#8d94a6",
        }
    }

    pub fn deliverable_label(&self) -> &'static str {
        match self {
            Self::Mold => "型腔 STEP、STL 与模流冷却分析",
            Self::Cnc => "零件 STEP、特征测量与尺寸检查图 PDF",
            Self::SlsMjf => "按粉材分箱 3MF 与抽粉检查",
            Self::Fdm => "Fab 切片 G-code、3MF 与 SBD 预览",
            Self::Sla => "SLD 分层与支撑参考 STL",
            Self::StandardHardware => "标准外购件采购 BOM (.csv)",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DecisionState {
    Pending,
    Exploring,
    Committed,
}

impl DecisionState {
    pub fn from_str_loose(s: &str) -> Option<Self> {
        match s.trim().to_ascii_lowercase().as_str() {
            "pending" | "todo" | "待定" => Some(Self::Pending),
            "exploring" | "review" | "权衡" | "权衡中" => Some(Self::Exploring),
            "committed" | "ready" | "done" | "confirmed" | "定型" | "已定型" => {
                Some(Self::Committed)
            }
            _ => None,
        }
    }

    pub fn rgba(&self) -> [f32; 4] {
        match self {
            Self::Pending => [0.392, 0.455, 0.545, 1.0],   // #64748b Cool Slate
            Self::Exploring => [0.961, 0.620, 0.043, 1.0], // #f59e0b Amber
            Self::Committed => [0.133, 0.773, 0.369, 1.0], // #22c55e Green
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ColorCodeMode {
    Process,
    Progress,
    Material,
}

impl ColorCodeMode {
    pub fn from_str_loose(s: &str) -> Option<Self> {
        match s.trim().to_ascii_lowercase().as_str() {
            "process" | "craft" | "工艺" => Some(Self::Process),
            "progress" | "status" | "state" | "进展" => Some(Self::Progress),
            "material" | "appearance" | "材质" => Some(Self::Material),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PeelViewMode {
    Full,
    Peel,
    Interior,
    Section,
}

impl PeelViewMode {
    pub fn from_str_loose(s: &str) -> Option<Self> {
        match s.trim().to_ascii_lowercase().as_str() {
            "full" | "assembled" | "normal" | "整机" => Some(Self::Full),
            "peel" | "explode" | "exploded" | "展开" | "掀开" => Some(Self::Peel),
            "interior" | "inside" | "内部" => Some(Self::Interior),
            "section" | "cut" | "剖面" => Some(Self::Section),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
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
    pub is_outer_cover: bool,
    pub is_tiny_hardware: bool,
    #[serde(default)]
    pub is_watertight: bool,
    #[serde(default)]
    pub boundary_edges: usize,
    #[serde(default)]
    pub geometry_sha256: Option<String>,
    /// Ordered f32 world coordinates in the component mesh. The shape
    /// fingerprint above deliberately ignores face order and winding.
    #[serde(default, skip_serializing_if="Option::is_none")]
    pub mesh_sha256: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ProcessOptionQuote {
    pub process: ProcessKind,
    /// Explicit family for a fixed tooling route. None follows the quantity schedule.
    #[serde(default,skip_serializing_if="Option::is_none")]
    pub steel_tool: Option<bool>,
    pub label: String,
    pub recommended: bool,
    pub unit_cost_cny: f64,
    pub tooling_cost_cny: f64,
    pub lead_time_label: String,
    pub print_time_min: Option<f64>,
    pub mass_g: f64,
    pub rationale: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PartNode {
    pub part_id: String,
    pub display_name: String,
    pub parent_id: Option<String>,
    pub source_mesh_path: String,
    pub meshbin_path: String,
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
    /// Size is a procurement suggestion only. Manufacturing studies,
    /// assignment constraints and release all follow the selected role.
    pub fn is_purchased(&self) -> bool {
        self.assigned_process == ProcessKind::StandardHardware
    }

    pub fn refresh_colors(&mut self) {
        self.rgba_process = self.assigned_process.rgba();
        self.rgba_progress = self.decision_state.rgba();
    }

    pub fn active_rgba(&self, mode: ColorCodeMode) -> [f32; 4] {
        match mode {
            ColorCodeMode::Process => self.rgba_process,
            ColorCodeMode::Progress => self.rgba_progress,
            ColorCodeMode::Material => self.rgba_material,
        }
    }

    pub fn selected_quote(&self) -> Option<&ProcessOptionQuote> {
        self.options
            .iter()
            .find(|o| o.process == self.assigned_process)
            .or_else(|| self.options.first())
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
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

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AssemblyRollup {
    pub total_parts: usize,
    pub committed_parts: usize,
    pub exploring_parts: usize,
    pub pending_parts: usize,
    pub progress_pct: u8,
    pub unit_count: usize,
    pub locked_atomic_count: usize,
    pub remaining_by_process: std::collections::BTreeMap<String, usize>,
    pub total_unit_cost_cny: f64,
    pub total_tooling_cny: f64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AssemblyGraph {
    pub schema_version: String,
    pub source_path: String,
    /// Fingerprint at import, including reference assets. Older graphs must be
    /// reloaded before requesting manufacturing files.
    #[serde(default)]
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

impl AssemblyGraph {
    /// Recompute per-part colors, per-unit membership/costs/commit counts, and whole-assembly rollup.
    pub fn recompute_rollup(&mut self) {
        for p in &mut self.parts {
            p.refresh_colors();
        }
        // Rebuild each unit's part_ids & totals cleanly from parts.
        for u in &mut self.units {
            u.part_ids.clear();
            u.committed_count = 0;
            u.total_count = 0;
            u.unit_cost_cny = 0.0;
            u.tooling_cost_cny = 0.0;
        }
        let mut unit_index: std::collections::BTreeMap<String, usize> =
            std::collections::BTreeMap::new();
        for (idx, u) in self.units.iter().enumerate() {
            unit_index.insert(u.unit_id.clone(), idx);
        }
        for p in &self.parts {
            if let Some(&ui) = unit_index.get(&p.unit_id) {
                let u = &mut self.units[ui];
                u.part_ids.push(p.part_id.clone());
                u.total_count += 1;
                if p.decision_state == DecisionState::Committed {
                    u.committed_count += 1;
                }
                if let Some(q) = p.selected_quote() {
                    u.unit_cost_cny += q.unit_cost_cny;
                    u.tooling_cost_cny += q.tooling_cost_cny;
                }
            }
        }
        // Drop empty unlocked units so unit list stays tidy; keep locked units even if manually emptied.
        self.units
            .retain(|u| u.total_count > 0 || u.locked_indivisible);

        for u in &mut self.units {
            u.unit_cost_cny = (u.unit_cost_cny * 100.0).round() / 100.0;
            u.tooling_cost_cny = (u.tooling_cost_cny * 100.0).round() / 100.0;
            // For locked indivisible Mold units combining shells into one shared mold family,
            // consolidate tooling overhead gently while keeping realistic mold tooling cost.
            u.deliverable_label = u.process.deliverable_label().to_string();
            u.deliverable_ready = u.total_count > 0 && u.committed_count == u.total_count;
        }

        let total_parts = self.parts.len();
        let mut committed_parts = 0usize;
        let mut exploring_parts = 0usize;
        let mut pending_parts = 0usize;
        let mut remaining_by_process: std::collections::BTreeMap<String, usize> =
            std::collections::BTreeMap::new();
        let mut total_unit_cost_cny = 0.0_f64;
        let mut total_tooling_cny = 0.0_f64;

        for p in &self.parts {
            match p.decision_state {
                DecisionState::Committed => committed_parts += 1,
                DecisionState::Exploring => {
                    exploring_parts += 1;
                    *remaining_by_process
                        .entry(p.assigned_process.as_str().to_string())
                        .or_insert(0) += 1;
                }
                DecisionState::Pending => {
                    pending_parts += 1;
                    *remaining_by_process
                        .entry(p.assigned_process.as_str().to_string())
                        .or_insert(0) += 1;
                }
            }
            if let Some(q) = p.selected_quote() {
                total_unit_cost_cny += q.unit_cost_cny;
                total_tooling_cny += q.tooling_cost_cny;
            }
        }

        let progress_pct =
            ((committed_parts as f64 / total_parts.max(1) as f64) * 100.0).round() as u8;
        let locked_atomic_count = self.units.iter().filter(|u| u.locked_indivisible).count();

        self.rollup = AssemblyRollup {
            total_parts,
            committed_parts,
            exploring_parts,
            pending_parts,
            progress_pct,
            unit_count: self.units.len(),
            locked_atomic_count,
            remaining_by_process,
            total_unit_cost_cny: (total_unit_cost_cny * 100.0).round() / 100.0,
            total_tooling_cny: (total_tooling_cny * 100.0).round() / 100.0,
        };
    }

    /// Compute current per-part 3D display translation offsets `[dx, dy, dz]` in mm based on
    /// `view_mode`, `peel_factor` (`0.0..=1.0`), and individual `part.peeled` toggles.
    pub fn compute_peel_offsets_mm(&self) -> std::collections::BTreeMap<String, [f32; 3]> {
        let mut out = std::collections::BTreeMap::new();
        let pf = self.peel_factor.clamp(0.0, 1.0);
        for p in &self.parts {
            let eff = match self.view_mode {
                PeelViewMode::Full => {
                    if p.peeled {
                        1.0_f32
                    } else {
                        0.0_f32
                    }
                }
                PeelViewMode::Peel => {
                    let base = if p.metrics.is_outer_cover { pf } else { pf * 0.45 };
                    if p.peeled { base.max(1.0) } else { base }
                }
                PeelViewMode::Interior => {
                    if p.metrics.is_outer_cover || p.peeled {
                        1.0_f32.max(pf)
                    } else {
                        0.0_f32
                    }
                }
                PeelViewMode::Section => {
                    if p.peeled {
                        1.0_f32
                    } else {
                        0.0_f32
                    }
                }
            };
            out.insert(
                p.part_id.clone(),
                [
                    (p.peel_vector_mm[0] * eff * 100.0).round() / 100.0,
                    (p.peel_vector_mm[1] * eff * 100.0).round() / 100.0,
                    (p.peel_vector_mm[2] * eff * 100.0).round() / 100.0,
                ],
            );
        }
        out
    }
}

/// ADR-15 Real Makepad Fab Slicer (`SBD1`) Bead Role Counts.
pub use solid_geometry::{FabBeadRoleCounts,FabSliceBeadsReport};
pub use solid_geometry::timestamp::utc_timestamp;

/// ADR-15 Per-File Checksum Entry Inside an Atomic Manufacturing Unit Package.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct UnitDeliverableFile {
    pub rel_path: String,
    pub kind: String,
    pub size_bytes: u64,
    pub sha256: String,
}

/// ADR-15 Single Packaged Manufacturing / Atomic Unit Deliverable Folder.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct UnitDeliverablePackage {
    pub unit_id: String,
    pub unit_slug: String,
    pub display_name: String,
    pub process: ProcessKind,
    pub locked_indivisible: bool,
    pub part_ids: Vec<String>,
    pub dir_path: String,
    pub files: Vec<UnitDeliverableFile>,
}

/// ADR-15 Complete Unit-Packaged Delivery Report (`units_manifest.json`).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AtomicUnitsDeliveryReport {
    pub schema_version: String,
    pub assembly_name: String,
    pub out_dir: String,
    pub manifest_path: String,
    /// Only the response carries the digest of the final manifest bytes.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub manifest_sha256: String,
    #[serde(default)]
    pub source_sha256: String,
    /// Old atomic packages have no approval record and remain drafts.
    #[serde(default)]
    pub status: String,
    #[serde(default)]
    pub invalid_solid_ids: Vec<String>,
    pub total_units: usize,
    pub total_files: usize,
    pub units: Vec<UnitDeliverablePackage>,
}

// =============================================================================
// ADR-17 & ADR-18 Universal Multi-Process Physics Stages & Global Allocator (v2.1)
// =============================================================================

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SliderCluster {
    pub cluster_id: usize,
    pub centroid_mm: [f32; 3],
    pub pull_dir: [f32; 3],
    pub area_cm2: f64,
    pub slider_cost_cny: f64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MoldDemoldOption {
    pub option_id: String,
    pub label: String,
    pub recommended: bool,
    pub slider_count: usize,
    pub lifter_count: usize,
    pub mold_cost_cny: f64,
    pub piece_cost_cny: f64,
    pub unit_tco_cny: f64,
    pub savings_vs_ma_mold_cny: f64,
    pub savings_vs_ma_unit_cny: f64,
    pub lead_time_days: u32,
    pub rationale: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MoldSteelOption {
    pub steel_id: String,
    pub label: String,
    pub shot_life: u32,
    pub mold_multiplier: f64,
    pub mold_cost_cny: f64,
    pub unit_tco_cny: f64,
    pub lead_time_days: u32,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MoldCavityOption {
    pub cavities: u32,
    pub mold_cost_cny: f64,
    pub piece_cost_cny: f64,
    pub unit_tco_cny: f64,
    pub throughput_multiplier: f64,
}

/// Tool 40: `mold_analyze_demold` (`ADR-17` View A).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MoldDemoldReport {
    pub mesh_path: String,
    pub pull_axis: String,
    pub auto_selected_axis: bool,
    pub bbox_min_mm: [f32; 3],
    pub bbox_max_mm: [f32; 3],
    pub bbox_size_mm: [f32; 3],
    pub tri_count: usize,
    pub volume_cm3: f64,
    pub surface_area_cm2: f64,
    pub safe_draft_pct: f64,
    pub risk_draft_pct: f64,
    pub undercut_pct: f64,
    pub parting_z_mm: f32,
    pub slider_count: usize,
    pub slider_clusters: Vec<SliderCluster>,
    pub ejector_pins_xy_mm: Vec<[f32; 2]>,
    pub batch_qty: u32,
    pub mold_steel: String,
    pub cavities: u32,
    pub options: Vec<MoldDemoldOption>,
    pub steel_comparison: Vec<MoldSteelOption>,
    pub cavities_comparison: Vec<MoldCavityOption>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MorphStageDescriptor {
    #[serde(default)]
    pub geometry_verified: bool,
    #[serde(default)]
    pub mesh_sha256: Option<String>,
    #[serde(default)]
    pub volume_cm3: Option<f64>,
    pub step_index: usize,
    pub code: String,
    pub label: String,
    pub progress: f32,
    pub exterior_delta_mm: f64,
    pub active_sliders: usize,
    pub safe_draft_pct: f64,
    pub summary: String,
}

/// Tool 41: `mold_simulate_dfm_morph` (`ADR-17` View B).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MoldDfmMorphReport {
    #[serde(default)]
    pub geometry_verified: bool,
    #[serde(default)]
    pub blocked_reason: Option<String>,
    #[serde(default)]
    pub source_mesh_sha256: String,
    #[serde(default)]
    pub finished_mesh_sha256: Option<String>,
    #[serde(default)]
    pub before_volume_cm3: f64,
    #[serde(default)]
    pub after_volume_cm3: Option<f64>,
    #[serde(default)]
    pub measured_floor_mm: Option<f32>,
    #[serde(default)]
    pub through_open: bool,
    #[serde(default)]
    pub strength_evaluated: bool,
    pub mesh_path: String,
    pub batch_qty: u32,
    pub apply_fillet_mm: f64,
    pub apply_draft_deg: f64,
    pub remove_undercuts: bool,
    pub uniform_wall_mm: f64,
    pub fillet_edge_count: usize,
    pub sliders_before: usize,
    pub sliders_after: usize,
    pub safe_draft_before_pct: f64,
    pub safe_draft_after_pct: f64,
    pub max_exterior_delta_mm: f64,
    pub visually_invisible: Option<bool>,
    pub before_mold_cny: f64,
    pub after_mold_cny: f64,
    pub mold_savings_cny: f64,
    pub before_unit_cny: f64,
    pub after_unit_cny: f64,
    pub unit_savings_cny: f64,
    pub cooling_speedup_pct: Option<f64>,
    pub material_savings_pct: f64,
    pub safety_factor_before: Option<f64>,
    pub safety_factor_after: Option<f64>,
    pub strength_pass: bool,
    pub committed_step_path: Option<String>,
    pub occt_verified: bool,
    pub morph_preview: Vec<MorphStageDescriptor>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CncToolpathOption {
    #[serde(default)]
    pub clearance: Option<solid_geometry::mill_access::Survey>,
    #[serde(default)]
    pub geometry_screen_passed:bool,
    #[serde(default)]
    pub inaccessible_faces:Vec<u32>,
    #[serde(default)]
    pub radii_mm:Vec<f32>,
    pub option_id: String,
    pub label: String,
    pub recommended: bool,
    pub axes: u8,
    pub setups: u8,
    pub cycle_time_min: f64,
    pub unit_cost_cny: f64,
    pub savings_vs_5axis_cny: f64,
    pub savings_vs_keep_corner_cny: f64,
    pub batch_savings_cny: f64,
    pub rationale: String,
}

/// Tool 42: `cnc_analyze_toolpath` (`ADR-17` Standalone 5-Axis vs 3-Axis CNC).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CncToolpathReport {
    pub mesh_path: String,
    pub material: String,
    pub batch_qty: u32,
    pub bbox_size_mm: [f32; 3],
    pub billet_size_mm: [f32; 3],
    pub part_vol_cm3: f64,
    pub billet_vol_cm3: f64,
    pub removal_pct: f64,
    pub oblique_area_pct: f64,
    pub setups_3axis: u8,
    pub setups_5axis: u8,
    pub a_deg: f64,
    pub c_deg: f64,
    /// A tolerance can only be certified by metrology on a manufactured part.
    pub coaxiality_mm: Option<f64>,
    #[serde(default)]
    pub toolpath_preview_only:bool,
    #[serde(default)]
    pub radius_measurement_available:bool,
    pub cutter_diameter_mm: f64,
    pub enlarge_fillet_mm: f64,
    pub sharp_corner_count: usize,
    pub min_corner_radius_mm: f64,
    pub sharp_corner_xyz_mm: [f32; 3],
    pub spindle_spec: String,
    pub options: Vec<CncToolpathOption>,
    pub toolpath_pts_mm: Vec<[f32; 3]>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SlaOrientationOption {
    pub option_id: String,
    pub label: String,
    pub tilt_deg: f64,
    pub hollowed: bool,
    pub recommended: bool,
    pub tilted_height_mm: f64,
    pub total_layers: u32,
    pub max_slice_area_cm2: f64,
    pub support_count: usize,
    pub support_tip_mm: f64,
    pub hollow_savings_pct: f64,
    #[serde(default)]
    pub drain_holes_mm: Vec<[f32;3]>,
    #[serde(default)]
    pub trapped_sections: usize,
    #[serde(default)]
    pub flat_comparison_available: bool,
    pub resin_ml: f64,
    pub print_time_min: f64,
    pub unit_cost_cny: f64,
    pub savings_vs_flat_cny: f64,
    pub batch_savings_cny: f64,
    pub suction_risk: String,
    pub rationale: String,
}

/// Tool 43: `sla_analyze_orientation` (`ADR-17` Standalone SLA Vat Orientation & Hollowing).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SlaOrientationReport {
    pub mesh_path: String,
    pub batch_qty: u32,
    pub resin_type: String,
    pub layer_thickness_mm: f64,
    pub wall_thickness_mm: f64,
    pub part_vol_cm3: f64,
    pub surface_area_cm2: f64,
    pub recommended_option_id: String,
    #[serde(default)]
    pub excluded_orientations: Vec<String>,
    pub drain_holes_mm: Vec<[f32; 3]>,
    pub drain_hole_diameter_mm: f64,
    pub options: Vec<SlaOrientationOption>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ParetoUnitAllocation {
    pub rank: usize,
    pub unit_id: String,
    pub display_name: String,
    pub process: ProcessKind,
    pub locked_indivisible: bool,
    pub part_count: usize,
    pub part_ids: Vec<String>,
    pub unit_cost_cny: f64,
    pub tooling_cny: f64,
    pub cost_share_pct: f64,
    pub cumulative_share_pct: f64,
    pub pending_dfm_savings_cny: f64,
    pub min_safety_factor: Option<f64>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TcoCurvePoint {
    pub batch_qty: u32,
    pub zero_mold_unit_cny: Option<f64>,
    pub hybrid_al_mold_unit_cny: Option<f64>,
    pub steel_mass_unit_cny: Option<f64>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TcoRampCurves {
    pub batch_points: Vec<u32>,
    pub points: Vec<TcoCurvePoint>,
    pub al_beats_zero_qty: Option<u32>,
    pub steel_beats_al_qty: Option<u32>,
    pub steel_5k_unit_cny: Option<f64>,
}

/// Tool 44: `assembly_optimize_process_mix` (`ADR-18` Global Batch & Cost-Driven Allocator).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ProcessMixOptimizationReport {
    pub assembly_name: String,
    pub batch_qty: u32,
    pub strategy: String,
    pub target_unit_budget_cny: Option<f64>,
    pub min_safety_factor_req: f64,
    pub achieved_min_safety_factor: Option<f64>,
    #[serde(default)]
    pub applied: bool,
    #[serde(default)]
    pub load_kg:f64,
    #[serde(default)]
    pub infeasible_reasons: Vec<String>,
    #[serde(default)]
    pub member_studies:std::collections::BTreeMap<String,FeaLoadReport>,
    pub safety_guardrail_pass: bool,
    pub total_unit_tco_cny: f64,
    pub total_tooling_cny: f64,
    pub total_pending_dfm_savings_cny: f64,
    pub budget_pass: bool,
    pub top2_share_pct: f64,
    pub pareto_units: Vec<ParetoUnitAllocation>,
    pub tco_curves: TcoRampCurves,
    pub rollup: AssemblyRollup,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PartDfmDeltaItem {
    pub part_id: String,
    pub process: ProcessKind,
    pub change_label: String,
    pub status: String,
    pub unit_delta_cny: f64,
    pub tooling_delta_cny: f64,
    pub exterior_delta_mm: Option<f64>,
    pub safety_factor: Option<f64>,
    #[serde(default)]
    pub original_mesh_sha256: String,
    #[serde(default)]
    pub finished_mesh_sha256: String,
    #[serde(default)]
    pub baseline_safety_factor:Option<f64>,
    #[serde(default)]
    pub max_displacement_mm:Option<f64>,
    #[serde(default)]
    pub strength_pass:bool,
}

/// Tool 45: `assembly_evaluate_dfm_delta` (`ADR-18` Before-vs-After DFM Design-Change Ledger).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AssemblyDfmDeltaReport {
    pub assembly_name: String,
    pub batch_qty: u32,
    pub baseline_unit_tco_cny: f64,
    pub current_unit_tco_cny: f64,
    pub potential_after_all_dfm_unit_cny: f64,
    pub baseline_tooling_cny: f64,
    pub current_tooling_cny: f64,
    pub tooling_saved_cny: f64,
    pub pending_unit_savings_cny: f64,
    pub pending_batch_savings_cny: f64,
    pub min_safety_factor: Option<f64>,
    #[serde(default)]
    pub load_kg:f64,
    #[serde(default)]
    pub required_safety_factor:f64,
    #[serde(default)]
    pub unverified_parts: Vec<String>,
    #[serde(default)]
    pub potential_strength_pass:bool,
    #[serde(default)]
    pub scope:String,
    pub strength_guardrail_pass: bool,
    pub applied_count: usize,
    pub pending_count: usize,
    pub dfm_items: Vec<PartDfmDeltaItem>,
}

// =============================================================================
// ADR-19 Mold Physics Depth: 50-Material DB, Packing/Cooling, Hex8 Warpage FEA & BVH Ejection (v2.2)
// =============================================================================

/// Tool 46: Single engineering plastic / photopolymer / reference entry in the 50-material catalog.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MaterialEntry50 {
    pub material_id: String,
    pub grade_code: String,
    pub display_name_zh: String,
    pub category: String,
    pub recommended_process: String,
    pub summary_zh: String,
    // Cross-WLF rheology
    pub n: f64,
    pub tau_star_pa: f64,
    pub d1_pa_s: f64,
    pub t_star_k: f64,
    pub a1: f64,
    pub a2_k: f64,
    // 2-Domain Tait PVT
    pub b1m: f64,
    pub b2m: f64,
    pub b5_k: f64,
    pub b1s: f64,
    pub b2s: f64,
    // Thermal & mechanical properties
    pub k_w_mk: f64,
    pub cp_j_kgk: f64,
    pub melt_temp_c: f64,
    pub mold_temp_c: f64,
    pub eject_temp_c: f64,
    pub shrink_flow_pct: f64,
    pub shrink_trans_pct: f64,
    pub modulus_mpa: f64,
    pub yield_mpa: f64,
    pub cte_ppm_k: f64,
    pub density_g_cm3: f64,
    pub cost_cny_per_kg: f64,
}

/// Tool 46: `mold_material_library` response.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MaterialLibraryResponse {
    pub action: String,
    pub total_catalog_count: usize,
    pub returned_count: usize,
    pub material: Option<MaterialEntry50>,
    pub materials: Vec<MaterialEntry50>,
}

/// Tool 47: Single 3D cooling channel point with local coolant temperature.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CoolingChannelPoint {
    pub pos_mm: [f32; 3],
    pub temp_c: f32,
}

/// Tool 47: Single 3D cooling circuit polyline loop.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CoolingChannelLoop {
    pub loop_id: usize,
    pub region: String,
    pub diameter_mm: f32,
    pub points: Vec<CoolingChannelPoint>,
}

pub mod mold_inputs;

/// Diagnostics from the transient polymer and tool energy balance.
/// Coordinates are part coordinates in millimetres.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CoolingBalance {
    pub start:mold_inputs::ThermalStart,
    pub dimensions:[usize;3],
    pub active_cells:usize,
    pub boundary_faces:usize,
    pub steps:usize,
    pub dt_s:f64,
    pub peak_location_mm:[f64;3],
    pub mean_temperature_c:f64,
    pub volume_mm3:f64,
    pub mesh_volume_mm3:f64,
    pub heat_from_polymer_j:f64,
    #[serde(alias="heat_from_steel_j")]
    pub heat_from_tool_j:f64,
    pub heat_to_water_j:f64,
    pub relative_energy_error:f64,
    pub min_channel_clearance_mm:f64,
    pub max_channel_clearance_mm:f64,
}

/// Tool 47: Per-strategy (`conformal` or `straight`) thermal & hydraulic cooling summary.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CoolingStrategySummary {
    #[serde(default)]
    pub hot_core_pct_at_gate_freeze:f64,
    #[serde(default)]
    pub sink_mark_spots:Vec<SinkMarkSpot>,
    #[serde(default)]
    pub thermal:Option<CoolingBalance>,
    /// Cooling overlaps packing. Only this remainder follows gate freeze.
    #[serde(default)]
    pub after_pack_s:f64,
    pub layout: String,
    #[serde(default)]
    pub center_temperature_c: f64,
    #[serde(default)]
    pub ejection_temperature_c: f64,
    #[serde(default)]
    pub section_mm: f64,
    pub cooling_time_s: f64,
    pub total_cycle_s: f64,
    pub mold_wall_max_c: f64,
    pub mold_wall_delta_c: f64,
    pub coolant_inlet_c: f64,
    pub coolant_outlet_c: f64,
    pub coolant_reynolds: f64,
    pub turbulent_flow: bool,
    pub channels: Vec<CoolingChannelLoop>,
}

/// Tool 47: Thick-section sink mark hotspot.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SinkMarkSpot {
    pub pos_mm: [f32; 3],
    pub local_wall_mm: f64,
    pub sink_depth_mm: f64,
    pub severity: String,
}

/// Tool 47: `mold_simulate_packing_cooling` full report.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PackingCoolingReport {
    #[serde(default)]
    pub sink_layout:String,
    #[serde(default)]
    pub freeze_temperature_c:f64,
    #[serde(default)]
    pub batch_qty:u32,
    #[serde(default)]
    pub coolant_flow_lpm:f64,
    #[serde(default)]
    pub fill_time_s:f64,
    #[serde(default)]
    pub open_close_s:f64,
    pub part_id: String,
    pub mesh_path: String,
    pub material_id: String,
    pub material_name_zh: String,
    pub solver_backend: String,
    pub provenance: String,
    pub solve_time_ms: u64,
    pub wall_min_mm: f64,
    pub wall_mean_mm: f64,
    pub wall_max_mm: f64,
    pub gate_freeze_time_s: f64,
    pub packing_pressure_mpa: f64,
    pub packing_pressure_drop_mpa: f64,
    pub volumetric_shrinkage_pct: f64,
    pub max_sink_mark_mm: f64,
    pub sink_mark_pass: bool,
    pub sink_mark_spots: Vec<SinkMarkSpot>,
    pub conformal: CoolingStrategySummary,
    pub straight: CoolingStrategySummary,
    pub cycle_time_saved_s: f64,
    pub cycle_reduction_pct: f64,
    pub unit_cost_savings_cny: f64,
    pub batch_cost_savings_cny: f64,
    pub openfoam_cht_case_dir: Option<String>,
    pub openfoam_native_ran: bool,
}

/// Tool 48: Single 5× exaggerated warpage displacement sample point.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct WarpageSamplePoint {
    pub orig_mm: [f32; 3],
    pub disp_mm: [f32; 3],
    pub warped_5x_mm: [f32; 3],
    pub mag_mm: f32,
}

/// Identical mesh, constraints, occupancy and nodal loads in both solvers.
/// The comparison is limited to numerical equilibrium and displacement.
pub const CALCULIX_SCOPE:&str="same_discretization_nodal_displacements";
pub const WARP_BACKEND:&str="thermoelastic_c3d8i_ssor_pcg";
pub const WARP_CCX_BACKEND:&str="thermoelastic_c3d8i_ssor_pcg_and_calculix";

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CalculixComparison {
    #[serde(default)]
    pub scope:String,
    pub version:String,
    pub nodes_checked:usize,
    pub max_vector_error_mm:f64,
    pub comparison_limit_mm:f64,
    pub input_sha256:String,
}

/// Tool 48: `mold_simulate_warpage_fea` full 3D Hex8 thermo-elastic FEM report.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct WarpageFeaReport {
    #[serde(default)]
    pub thermal:Option<CoolingBalance>,
    #[serde(default)]
    pub calculix_comparison:Option<CalculixComparison>,
    #[serde(default)]
    pub displacement_field:Option<fit_field::ThermalGrid>,
    pub part_id: String,
    pub mesh_path: String,
    pub material_id: String,
    pub material_name_zh: String,
    pub cooling_layout: String,
    pub solver_backend: String,
    pub provenance: String,
    pub solve_time_ms: u64,
    pub hex_element_count: usize,
    pub node_count: usize,
    pub dof_count: usize,
    pub pcg_iterations: usize,
    pub pcg_residual: f64,
    pub shrink_flow_pct: f64,
    pub shrink_trans_pct: f64,
    pub cooling_delta_t_c: f64,
    pub max_warpage_mm: f64,
    pub flatness_error_mm: f64,
    pub tolerance_mm: f64,
    pub pass: bool,
    pub inverse_camber_compensation_mm: [f32; 3],
    pub warpage_5x_samples: Vec<WarpageSamplePoint>,
    pub calculix_inp_path: Option<String>,
    pub calculix_native_available: bool,
}

/// Tool 49: Clustered self-occluded undercut pocket detected by BVH dual-raycast.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct UndercutPocketCluster {
    pub pocket_id: usize,
    pub tri_count: usize,
    pub projected_area_mm2: f64,
    pub centroid_mm: [f32; 3],
    pub slider_dir: [f32; 3],
    pub required_slider_stroke_mm: f64,
}

/// Tool 49: Synthesized ejector pin with local wall thickness & whitening stress audit.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct EjectorPinSpec {
    #[serde(default)]
    pub face_index:usize,
    #[serde(default)]
    pub load_n:f64,
    #[serde(default)]
    pub radial_clearance_mm:f64,
    #[serde(default)]
    pub punching_shear_mpa:f64,
    #[serde(default)]
    pub punching_risk:bool,
    #[serde(default)]
    pub recommended_diameter_fits:bool,
    pub pin_id: usize,
    pub x: f32,
    pub y: f32,
    pub z: f32,
    pub dia_mm: f64,
    pub recommended_dia_mm: f64,
    pub local_wall_mm: f64,
    pub stress_mpa: f64,
    pub whitening_risk: bool,
}

/// Tool 49: `mold_verify_undercut_ejector` full BVH dual-raycast & ejection mechanics report.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct UndercutEjectorReport {
    #[serde(default)]
    pub cooling_layout:Option<String>,
    #[serde(default)]
    pub requested_pin_count:usize,
    #[serde(default)]
    pub load_center_mm:[f64;3],
    #[serde(default)]
    pub reactions_balanced:bool,
    #[serde(default)]
    pub punching_risk_count:usize,
    #[serde(default)]
    pub allowable_shear_mpa:f64,
    #[serde(default)]
    pub direct_pull_clear:bool,
    #[serde(default)]
    pub pin_layout_pass:bool,
    pub part_id: String,
    pub mesh_path: String,
    pub pull_axis: String,
    pub material_id: String,
    pub solver_backend: String,
    pub solve_time_ms: u64,
    pub total_tri_count: usize,
    pub bvh_node_count: usize,
    pub undercut_tri_count: usize,
    pub undercut_pct: f64,
    pub projected_undercut_area_mm2: f64,
    pub pocket_count: usize,
    pub pockets: Vec<UndercutPocketCluster>,
    pub demold_force_kn: f64,
    pub eject_yield_mpa: f64,
    pub allowable_pin_stress_mpa: f64,
    pub whitening_risk_count: usize,
    pub ejection_pass: bool,
    pub ejector_pins: Vec<EjectorPinSpec>,
}

// =============================================================================
// Phase 2 (v2.3 / v0.9.0): Native OCCT STEP Import, True B-Rep DFM & 3D Structural FEA
// =============================================================================

/// Tool 50: Single solid/part entry extracted from a native STEP B-Rep assembly via OCCT.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct StepPartEntry {
    pub part_id: String,
    pub name: String,
    pub solid_index: usize,
    pub face_count: usize,
    pub edge_count: usize,
    pub triangle_count: usize,
    pub volume_cm3: f64,
    pub bbox_min_mm: [f64; 3],
    pub bbox_max_mm: [f64; 3],
    pub dims_mm: [f64; 3],
    pub brep_valid: bool,
    pub recommended_process: ProcessKind,
    pub stl_path: String,
    pub meshbin_path: String,
    /// Present only for an unambiguous, independently reimported body.
    #[serde(default)]
    pub brep_path: Option<String>,
    #[serde(default)]
    pub brep_sha256: Option<String>,
    #[serde(default)]
    pub step_entity: Option<u64>,
    #[serde(default)]
    pub step_instance_path: Vec<u64>,
}

/// Tool 50: `cad_import_step` response manifest.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CadImportStepReport {
    pub input_path: String,
    #[serde(default)]
    pub input_sha256: String,
    pub out_dir: String,
    pub solver_backend: String,
    pub occt_version: String,
    pub cache_hit: bool,
    pub solve_time_ms: u64,
    pub part_count: usize,
    pub total_volume_cm3: f64,
    pub bbox_min_mm: [f64; 3],
    pub bbox_max_mm: [f64; 3],
    pub bbox_mm: [f64; 3],
    pub meshbin_paths: Vec<String>,
    pub step_assembly_json_path: String,
    pub assembly_graph_path: String,
    pub parts: Vec<StepPartEntry>,
}

/// Tool 51: `cad_apply_dfm_brep` response (OCCT true B-Rep export OR pure-Rust mesh DFM transform).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CadApplyDfmBrepReport {
    #[serde(default,skip_serializing_if="Option::is_none")]
    pub cavity_measurement: Option<solid_geometry::dfm::cavity::Measurement>,
    pub input_path: String,
    pub process: String,
    pub geometry_backend: String,
    pub occt_version: Option<String>,
    pub solve_time_ms: u64,
    pub operations_applied: Vec<String>,
    pub output_step_path: Option<String>,
    pub output_step_sha256: Option<String>,
    pub output_stl_path: String,
    pub output_meshbin_path: String,
    pub spec_json_path: String,
    pub roundtrip_reread_ok: bool,
    pub valid_solid: bool,
    pub before_volume_cm3: f64,
    pub after_volume_cm3: f64,
    pub volume_delta_pct: f64,
    pub before_dims_mm: [f64; 3],
    pub after_dims_mm: [f64; 3],
    pub before_face_count: usize,
    pub after_face_count: usize,
}

/// Tool 52: Single 3D structural FEA stress & displacement sample point for viewport heatmap.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct FeaStressSample {
    pub pos_mm: [f32; 3],
    pub disp_mm: [f32; 3],
    pub von_mises_mpa: f32,
    pub stress_norm: f32,
}

/// Tool 52: `fea_analyze_load` full 3D Hex8 linear elastic structural FEA report.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct FeaLoadReport {
    /// SHA-256 of the exact indexed triangle stream (mm, little-endian f32).
    #[serde(default)]
    pub geometry_sha256:String,
    /// Absent for isotropic materials. For deposited filament, the named
    /// modulus and yield strength are the reference in-plane properties.
    #[serde(default,skip_serializing_if="Option::is_none")]
    pub layer_model: Option<layer_strength::LayerModel>,
    #[serde(default,skip_serializing_if="Option::is_none")]
    pub displacement_check:Option<CalculixComparison>,
    pub part_id: String,
    pub mesh_path: String,
    pub material_id: String,
    pub material_name_zh: String,
    pub recommended_process: String,
    pub solver_backend: String,
    pub solve_time_ms: u64,
    pub hex_element_count: usize,
    pub node_count: usize,
    pub dof_count: usize,
    pub pcg_iterations: usize,
    pub pcg_residual: f64,
    pub load_n: f64,
    pub load_axis: String,
    pub fixed_end: String,
    #[serde(default)] pub load_face:String,
    #[serde(default)] pub fixed_node_count:usize,
    #[serde(default)] pub loaded_node_count:usize,
    #[serde(default)] pub moment_nmm:f64,
    #[serde(default)] pub target_fos:f64,
    #[serde(default)] pub deflection_limit_mm:Option<f64>,
    pub modulus_mpa: f64,
    pub yield_mpa: f64,
    pub mass_g: f64,
    pub max_disp_mm: f64,
    pub max_von_mises_mpa: f64,
    pub min_fos: f64,
    pub verdict: String,
    pub hotspot_mm: [f32; 3],
    pub stress_samples: Vec<FeaStressSample>,
    /// Displacements interpolated at the three vertices of each input
    /// triangle. Optional, in mesh order, with no visual exaggeration.
    #[serde(default,skip_serializing_if="Vec::is_empty")]
    pub vertex_displacements_mm: Vec<[[f32;3];3]>,
    pub calculix_inp_path: Option<String>,
}

/// Tool 53: Single material/process row in `fea_compare_materials`.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct FeaMaterialComparisonRow {
    pub rank: usize,
    pub material_id: String,
    pub material_name_zh: String,
    pub process: String,
    pub max_von_mises_mpa: f64,
    pub max_disp_mm: f64,
    pub min_fos: f64,
    pub mass_g: f64,
    pub est_unit_cost_cny: f64,
    pub verdict: String,
    pub meets_fos_req: bool,
    #[serde(default)]
    pub meets_limits: bool,
    #[serde(default, skip_serializing_if="Option::is_none")]
    pub layer_model: Option<layer_strength::LayerModel>,
}

/// Tool 53: `fea_compare_materials` ranked comparison & lowest-cost passing recommendation.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct FeaCompareMaterialsReport {
    pub part_id: String,
    pub mesh_path: String,
    pub load_n: f64,
    pub load_axis: String,
    pub fixed_end: String,
    pub batch_qty: u32,
    pub min_fos_req: f64,
    #[serde(default)]
    pub load_face: String,
    #[serde(default, skip_serializing_if="Option::is_none")]
    pub deflection_limit_mm: Option<f64>,
    pub solve_time_ms: u64,
    pub recommended_material_id: String,
    pub recommended_process: String,
    pub recommendation_reason_zh: String,
    pub rows: Vec<FeaMaterialComparisonRow>,
}

// =============================================================================
// Phase 3 (v2.4 / v1.0.0): Full 4-Process Deliverables, Printer Queue,
// Autonomous Multi-Step Optimizer & Full Project Lifecycle (Tools 54..57)
// =============================================================================

/// Tool 54: Single validated file record in `export_process_deliverables` manifest.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ProcessDeliverableFile {
    pub relative_path: String,
    pub category: String,
    pub format: String,
    pub size_bytes: u64,
    pub sha256: String,
    pub validated: bool,
    pub validation_note: String,
}

/// Tool 54: `export_process_deliverables` full verified 5-process factory-ready manufacturing pack manifest.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ProcessDeliverablesReport {
    pub assembly_name: String,
    pub batch_qty: u32,
    pub out_dir: String,
    pub manifest_path: String,
    pub manifest_sha256: String,
    pub solve_time_ms: u64,
    pub bom_csv_path: String,
    pub mold_report_md_path: String,
    pub mold_report_html_path: String,
    pub cnc_setup_sheet_path: String,
    pub sla_exposure_spec_path: String,
    pub fdm_gcode_count: usize,
    pub mold_asset_count: usize,
    pub cnc_nc_count: usize,
    pub sla_supported_stl_count: usize,
    #[serde(default)]
    pub cnc_drawing_pdf_count: usize,
    #[serde(default)]
    pub sls_3mf_count: usize,
    #[serde(default)]
    pub sla_ctb_count: usize,
    #[serde(default)]
    pub assembly_guide_pdf_path: Option<String>,
    #[serde(default)]
    pub release_gates_passed: usize,
    #[serde(default)]
    pub release_gates_total: usize,
    pub total_files: usize,
    pub all_validated: bool,
    pub files: Vec<ProcessDeliverableFile>,
}

/// Tool 55: `printer_dispatch_job` queued/dispatched print job telemetry.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PrinterDispatchJobReport {
    pub job_id: String,
    #[serde(default)]
    pub file_sha256: String,
    pub file_path: String,
    pub file_size_bytes: u64,
    pub printer_profile: String,
    pub printer_name: String,
    pub requested_mode: String,
    pub effective_mode: String,
    pub endpoint_reachable: bool,
    pub build_volume_mm: [f64; 3],
    pub part_dims_mm: [f64; 3],
    pub fits_build_volume: bool,
    pub layer_count: u32,
    pub estimated_duration_min: f64,
    pub estimated_material_g: f64,
    pub status: String,
    pub progress_pct: f64,
    pub jobs_db_path: String,
    pub queue_depth: usize,
}

/// Tool 56: Single unit assignment inside an autonomous candidate plan.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct OptimizerUnitAssignment {
    pub unit_id: String,
    pub display_name: String,
    pub process: ProcessKind,
    pub material_id: String,
    pub part_count: usize,
    pub unit_cost_cny: f64,
    pub tooling_cny: f64,
    pub locked: bool,
}

/// Tool 56: Single quantitative candidate plan returned by `octos_optimize_design`.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct OctosCandidatePlan {
    #[serde(default)]
    pub part_assignments: std::collections::BTreeMap<String,ProcessKind>,
    /// Per-part FoS, von Mises stress, effective yield and displacement.
    #[serde(default)]
    pub stress:std::collections::BTreeMap<String,[f64;4]>,
    pub plan_id: String,
    pub title_zh: String,
    pub recommended: bool,
    pub unit_tco_cny: f64,
    pub mold_capex_cny: f64,
    pub min_fos: f64,
    pub meets_cost_target: bool,
    pub meets_fos_target: bool,
    pub dfm_unit_savings_cny: f64,
    pub unit_assignments: Vec<OptimizerUnitAssignment>,
    pub dfm_actions: Vec<String>,
    pub explanation_zh: String,
}

/// Tool 56: `octos_optimize_design` full multi-step autonomous generative optimization report.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct OctosOptimizationReport {
    pub assembly_name: String,
    pub batch_qty: u32,
    pub target_unit_cost_cny: f64,
    pub min_load_kg: f64,
    pub min_fos_req: f64,
    pub locked_part_ids: Vec<String>,
    pub solve_time_ms: u64,
    pub fea_audited_parts: usize,
    pub fea_upgraded_parts: Vec<String>,
    pub recommended_plan_id: String,
    pub summary_zh: String,
    pub plans: Vec<OctosCandidatePlan>,
}

/// Tool 57: Single conversation turn stored in `<project_dir>/chat_history.json`.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ChatHistoryTurn {
    pub turn_id: usize,
    pub timestamp_unix: u64,
    pub role: String,
    pub content: String,
}

/// Tool 57: Summary row for `project_lifecycle_op(action="list")`.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LifecycleProjectSummary {
    pub project_name: String,
    pub project_dir: String,
    pub has_project_json: bool,
    pub chat_turn_count: usize,
}

/// Tool 57: `project_lifecycle_op` unified response.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ProjectLifecycleOpReport {
    pub action: String,
    pub project_dir: Option<String>,
    pub project_name: Option<String>,
    pub project_json_touched: bool,
    pub chat_history_path: Option<String>,
    pub chat_turn_count: usize,
    pub chat_turns: Vec<ChatHistoryTurn>,
    pub projects: Vec<LifecycleProjectSummary>,
}

// =============================================================================
// v2.6 (`v1.1.0`): Pure-Rust True `SLD1` SLA Tile & Laser Hatch Slicer (Tool 58)
// =============================================================================

/// Tool 58: Single unsupported floating island detected on slice `layer` (zero 8-connected overlap with `layer - 1`).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SlaIslandSpot {
    pub layer: usize,
    pub z_mm: f64,
    pub x_mm: f64,
    pub y_mm: f64,
    pub area_mm2: f64,
}

/// Tool 58: `sla_slice_tiles` full pure-Rust SLA Tile + Laser Hatch + Photopolymer DFM report.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SlaSliceTilesReport {
    #[serde(default)]
    pub support_tips_mm:Vec<[f64;3]>,
    #[serde(default)]
    pub support_pixels:usize,
    #[serde(default)]
    pub analysis_pitch_mm:f64,
    #[serde(default)]
    pub peak_force_layer:usize,
    pub part_id: String,
    pub mesh_path: String,
    pub printer_arch: String,
    pub solver_backend: String,
    pub solve_time_ms: u64,
    pub tilt_deg: f64,
    pub layer_height_mm: f64,
    #[serde(default)]
    pub oriented_height_mm: f64,
    pub physical_layer_count: u32,
    pub sliced_layer_count: u32,
    pub grid_nx: u16,
    pub grid_ny: u16,
    pub tile_pitch_mm: f64,
    pub bbox_min_mm: [f32; 3],
    pub bbox_max_mm: [f32; 3],
    pub hollow_enabled: bool,
    pub wall_thickness_mm: f64,
    pub lattice_infill: bool,
    pub drain_holes_enabled: bool,
    pub drain_holes_mm: Vec<[f32; 3]>,
    pub solid_volume_cm3: f64,
    pub hollow_volume_cm3: f64,
    pub resin_savings_pct: f64,
    pub wall_tile_count: usize,
    pub lattice_tile_count: usize,
    pub total_rle_rects: usize,
    pub total_hatch_vectors: usize,
    pub island_count: usize,
    pub islands: Vec<SlaIslandSpot>,
    pub suction_cups_before_drain: usize,
    pub suction_cups_after_drain: usize,
    pub peak_layer: usize,
    pub peak_area_cm2: f64,
    pub peak_peel_force_n: f64,
    pub layer_areas_cm2: Vec<f32>,
    pub sld_path: Option<String>,
    pub sld_size_bytes: u64,
    pub sld_sha256: Option<String>,
}

impl SlaSliceTilesReport {
    /// All cured mask pixels including support structures, in cubic cm.
    /// Net model resin and hollowing savings remain separate fields.
    pub fn cured_resin_cm3(&self) -> f64 {
        let pixels = self.wall_tile_count as f64 + self.lattice_tile_count as f64 + self.support_pixels as f64;
        (pixels * self.tile_pitch_mm.powi(2) * self.layer_height_mm).round() / 1000.
    }
}

// =============================================================================
// v3.0 (`v3.0.0`): ADR-20 .. ADR-24 Universal Multi-Domain Tools (Tools 59..65)
// =============================================================================

/// Tool 59 (`ADR-20`): Auto-eliminated candidate process with plain-Chinese engineering reason.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MdoEliminatedOption {
    pub process: ProcessKind,
    pub material_id: String,
    pub reason_zh: String,
}

/// Tool 59 (`ADR-20`): Per-part 6-dimension MDO process + material allocation.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MdoPartAllocation {
    pub part_id: String,
    pub display_name: String,
    pub locked: bool,
    pub chosen_process: ProcessKind,
    pub chosen_material_id: String,
    pub chosen_material_zh: String,
    pub unit_cost_cny: f64,
    pub tooling_cost_cny: f64,
    pub mass_g: f64,
    pub volume_cm3: f64,
    pub est_wall_mm: f64,
    pub min_feature_mm: f64,
    pub score_strength: f64,
    pub score_detail: f64,
    pub score_tolerance: f64,
    pub score_tco: f64,
    pub score_lead_time: f64,
    pub score_defect_risk: f64,
    pub composite_score: f64,
    pub rationale_zh: String,
    pub eliminated: Vec<MdoEliminatedOption>,
}

/// Tool 59 (`ADR-20`): Closed-sum 6-color process bucket summary.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MdoProcessBucketSummary {
    pub process: ProcessKind,
    pub label_zh: String,
    pub color_hex: String,
    pub rgba: [f32; 4],
    pub part_count: usize,
    pub unit_cost_cny: f64,
    pub cost_share_pct: f64,
    pub tooling_cost_cny: f64,
}

/// Tool 59 (`ADR-20`): Volume ramp scale TCO sample point (`initial_batch -> scale_batch`).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MdoScaleTcoPoint {
    pub batch_qty: u32,
    pub unit_cost_cny: f64,
    pub total_capex_cny: f64,
}

/// Each triple is a polyline on a real feature edge. Displacements are in
/// assembly coordinates and at physical scale. Scaling belongs to the viewer.
#[derive(Debug,Clone,Serialize,Deserialize)]
pub struct MemberTrace {
    pub part_id:String,
    pub process:ProcessKind,
    pub input_edges_mm:Vec<solid_geometry::Triangle>,
    pub alternatives:Vec<TraceAlternative>,
}

#[derive(Debug,Clone,Serialize,Deserialize)]
pub struct TraceAlternative {
    pub process:ProcessKind,
    pub max_disp_mm:f64,
    pub displacements_mm:Vec<solid_geometry::Triangle>,
}

/// Per-member evidence shared by the cost/score and cost/displacement frontiers.
/// Purchased hardware has no simulated load response.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MdoMemberOption {
    pub part_id: String,
    pub process: ProcessKind,
    pub unit_cost_cny: f64,
    pub tooling_cost_cny: f64,
    pub dimensions: [f64;6],
    pub composite_score: f64,
    /// FoS, peak von Mises stress (MPa), yield strength (MPa), peak displacement (mm).
    pub stress: Option<[f64;4]>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MdoTradeoff {
    pub unit_cost_cny: f64,
    pub composite_score: f64,
    pub max_member_disp_mm: Option<f64>,
    /// Ordered as report.parts. Each member has an entry in feasible_options.
    pub processes: Vec<ProcessKind>,
}

/// Tool 59 (`ADR-20`): `mdo_recommend_process_mix` full 6-dimension MDO allocation report.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MdoRecommendProcessMixReport {
    /// Non-dominated [unit cost CNY, mean quality score] pairs, cheapest first.
    #[serde(default)]
    pub frontier:Vec<[f64;2]>,
    /// Budget-feasible cost versus six-dimension utility and peak member
    /// displacement. Neither projection is a coupled assembly deflection.
    #[serde(default)]
    pub quality_frontier:Vec<MdoTradeoff>,
    #[serde(default,skip_serializing_if="Option::is_none")]
    pub critical_member_trace:Option<MemberTrace>,
    #[serde(default)]
    pub stiffness_frontier:Vec<MdoTradeoff>,
    #[serde(default)]
    pub feasible_options:Vec<MdoMemberOption>,
    #[serde(default)]
    pub sampled:bool,
    #[serde(default)]
    pub feasible:bool,
    #[serde(default)]
    pub infeasible_reason:Option<String>,
    pub assembly_name: String,
    pub source_path: String,
    pub initial_batch: u32,
    pub scale_batch: u32,
    pub scenario_template: String,
    pub load_kg: f64,
    pub min_fos: f64,
    pub surface_grade: String,
    pub budget_cap_cny: Option<f64>,
    pub total_parts: usize,
    pub locked_part_count: usize,
    pub unit_cost_cny: f64,
    pub tooling_capex_cny: f64,
    pub budget_pass: bool,
    pub overall_composite_score: f64,
    pub dim_averages_6: [f64; 6],
    pub dim_labels: Vec<String>,
    pub buckets: Vec<MdoProcessBucketSummary>,
    pub scale_tco_curve: Vec<MdoScaleTcoPoint>,
    pub parts: Vec<MdoPartAllocation>,
    pub summary_zh: String,
    pub solve_time_ms: u64,
}

/// Tool 60 (`ADR-21`): Anti-sink structural stiffening rib specification (`rib_thickness <= 0.6 * wall`).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct FeaRibSpec {
    pub count: usize,
    pub thickness_mm: f64,
    pub height_mm: f64,
    pub spacing_mm: f64,
    pub anti_sink_ratio: f64,
}

/// Geometry replay and the static solve on the resulting solid.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct WallVerification {
    pub original_max_disp_mm:f64,
    pub geometry:solid_geometry::dfm::wall::Measurement,
    pub response:FeaLoadReport,
}

/// Tool 60 (`ADR-21`): Reverse-sized process+material wall/rib option under anisotropic/creep constitutive law.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct FeaProcessSizingOption {
    #[serde(default)] pub verification:Option<WallVerification>,
    pub process: ProcessKind,
    pub process_label_zh: String,
    pub material_id: String,
    pub material_label_zh: String,
    pub print_orientation_deg: f64,
    pub orientation_label_zh: String,
    pub constitutive_factor: f64,
    pub min_wall_mm: f64,
    pub recommended_ribs: Option<FeaRibSpec>,
    pub mass_g: f64,
    pub safety_factor: f64,
    pub max_deflection_mm: f64,
    pub max_von_mises_mpa: f64,
    pub unit_cost_cny: f64,
    pub passed: bool,
    pub recommended: bool,
    pub elimination_reason: Option<String>,
    pub rationale_zh: String,
}

/// Tool 60 (`ADR-21`): `fea_size_wall_anisotropic` full reverse wall/rib sizing & single-source dial gauge report.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct FeaSizeWallAnisotropicReport {
    pub part_id: String,
    pub mesh_path: String,
    pub scenario_template: String,
    pub load_n: f64,
    pub target_fos: f64,
    pub max_deflection_mm: f64,
    pub original_est_wall_mm: f64,
    pub original_span_mm: [f64; 3],
    pub fixed_face_used: String,
    pub load_face_used: String,
    #[serde(default)] pub force_axis:String,
    #[serde(default)] pub print_orientation_deg:u16,
    #[serde(default)] pub fixed_node_count:usize,
    #[serde(default)] pub loaded_node_count:usize,
    #[serde(default)] pub moment_nmm:f64,
    #[serde(default)] pub pcg_residual:f64,
    #[serde(default)] pub batch_qty:u32,
    #[serde(default)] pub has_feasible_option:bool,
    pub recommended_process: Option<ProcessKind>,
    pub recommended_material_id: String,
    pub dial_gauge_deflection_mm: f64,
    pub dial_gauge_limit_mm: f64,
    pub dial_gauge_pass: bool,
    /// Both use the input solid and identical boundary conditions.
    #[serde(default)] pub fdm_original_fos:[f64;2],
    #[serde(default)] pub fdm_original_deflection_mm:[f64;2],
    pub fdm_flat_vs_vertical_fos_ratio: f64,
    pub options: Vec<FeaProcessSizingOption>,
    pub summary_zh: String,
    pub solve_time_ms: u64,
}

/// A rectangular hook carried by a panel and the measured opening on
/// the other part. Travel follows the tab from the root to its flat tip.
/// These dimensions do not constitute a force or elasticity result.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SnapWindow {
    pub part_id: String,
    pub receiver_id: String,
    pub root_mm: [f64; 3],
    pub stroke: [i8; 3],
    pub flex: [i8; 3],
    pub length_mm: f64,
    pub width_mm: f64,
    pub thickness_mm: f64,
    pub lip_height_mm: f64,
    pub lip_length_mm: f64,
    pub wall_mm: f64,
    pub gap_mm: f64,
    pub required_flex_mm: f64,
    pub side_gaps_mm: [f64; 2],
    pub end_gaps_mm: [f64; 2],
}

/// Tool 61 (`ADR-22`): Pure-geometry detected locked assembly datum feature (zero URDF prerequisite).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LockedDatumFeature {
    pub datum_id: String,
    pub part_id: String,
    pub feature_kind: String,
    pub axis_dir: [f64; 3],
    pub center_mm: [f64; 3],
    pub nominal_diameter_mm: Option<f64>,
    pub iso_fit_class: String,
    pub upper_tol_mm: f64,
    pub lower_tol_mm: f64,
    pub draft_forbidden: bool,
    pub shell_erosion_forbidden: bool,
    pub heat_set_insert_spec: Option<String>,
    pub pre_bore_diameter_mm: Option<f64>,
    pub source_detector: String,
    pub rationale_zh: String,
}

/// Tool 61 (`ADR-22`): Bilateral cross-process clearance & heat-set conversion rule between mating parts.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CrossProcessOffsetRule {
    pub pair_id: String,
    pub part_a: String,
    pub process_a: ProcessKind,
    pub part_b: String,
    pub process_b: ProcessKind,
    pub mating_kind: String,
    pub nominal_gap_mm: f64,
    pub unilateral_offset_mm: f64,
    pub target_part_to_relieve: String,
    pub heat_set_conversion: Option<String>,
    pub rationale_zh: String,
}

/// Tool 61 (`ADR-22`): 3D click-to-comment spatial pin bound to exact geometry coordinates.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SpatialPinRecord {
    pub pin_id: String,
    pub part_id: String,
    pub xyz: [f64; 3],
    pub comment: String,
    pub tolerance_override: Option<String>,
    pub applied_datum_id: Option<String>,
}

/// Tool 61 (`ADR-22`): `datum_lock_and_offset` full datum lock, tolerance offset, and spatial pin report.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DatumLockAndOffsetReport {
    pub assembly_name: String,
    pub source_path: String,
    pub urdf_hints_used: bool,
    pub datum_count: usize,
    pub offset_rule_count: usize,
    #[serde(default)]
    pub proposed_corrections: std::collections::BTreeMap<String,Vec<solid_geometry::allowance::Rule>>,
    pub heat_set_insert_count: usize,
    pub snap_fit_count: usize,
    #[serde(default)]
    pub snap_windows: Vec<SnapWindow>,
    pub locked_datums: Vec<LockedDatumFeature>,
    pub cross_process_offsets: Vec<CrossProcessOffsetRule>,
    pub spatial_pins: Vec<SpatialPinRecord>,
    pub feature_history_path: Option<String>,
    pub deleted_part_residue_count: usize,
    pub summary_zh: String,
    pub solve_time_ms: u64,
}

/// A candidate is independent of the currently measured assembly. Each
/// plan records the input/output mesh identity and its reversible edits.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct FitProposal {
    pub plans:std::collections::BTreeMap<String,solid_geometry::allowance::Plan>,
    pub after:Box<AssemblyDeformedFitReport>,
    pub sampling:AssemblyMonteCarloYieldReport,
}

/// Tool 62 (ADR-23 L1): Single mating pair as-manufactured deformed static interference & gap audit.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DeformedPairAudit {
    pub nominal_hotspot_mm:[f64;3],
    /// Absolute direction cosines of the closest-point separation.
    pub axis_weights:[f64;3],
    #[serde(default)]
    pub approximate:bool,
    #[serde(default)]
    pub unresolved:bool,
    pub pair_id: String,
    pub part_a: String,
    pub process_a: ProcessKind,
    pub part_b: String,
    pub process_b: ProcessKind,
    pub nominal_clearance_mm: f64,
    pub deformed_clearance_mm: f64,
    pub status: String,
    pub hotspot_mm: [f64; 3],
    pub deformation_a_mm: f64,
    pub deformation_b_mm: f64,
    pub compensated_clearance_mm: f64,
    pub rationale_zh: String,
}

/// Tool 62 (`ADR-23` L1): Minimal single-side non-datum relief offset to eliminate clash.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DeformedCompensationAction {
    pub target_part: String,
    pub non_datum_relief_mm: f64,
    pub pair_id: String,
    pub rationale_zh: String,
}

/// Tool 62 (`ADR-23` L1): `assembly_verify_deformed_fit` full deformed interference & compensation report.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AssemblyDeformedFitReport {
    #[serde(default,skip_serializing_if="Option::is_none")]
    pub proposal:Option<FitProposal>,
    #[serde(default,skip_serializing_if="String::is_empty")]
    pub proposal_note:String,
    pub fields:std::collections::BTreeMap<String,fit_field::ManufacturingField>,
    pub assembly_name: String,
    pub source_path: String,
    pub pair_count: usize,
    pub clash_count_pre: usize,
    pub loose_gap_count_pre: usize,
    pub clash_count_post: usize,
    pub loose_gap_count_post: usize,
    pub worst_interference_mm: f64,
    pub worst_loose_gap_mm: f64,
    pub auto_compensated: bool,
    pub pairs: Vec<DeformedPairAudit>,
    pub compensations: Vec<DeformedCompensationAction>,
    pub summary_zh: String,
    pub solve_time_ms: u64,
}

/// Tool 63 (`ADR-23` L2): Histogram bin for pre-fix vs post-fix clearance distribution.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct YieldHistogramBin {
    pub failed_trials:usize,
    pub center_mm: f64,
    pub pre_fix_count: usize,
    pub post_fix_count: usize,
}

/// Tool 63 (`ADR-23` L2): Dominant mating pair contributor to batch tolerance stackup variance.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ToleranceContributor {
    pub mean_mm:f64,
    pub expected_mm:f64,
    pub measured_sigma_mm:f64,
    pub cpk:f64,
    pub failed_trials:usize,
    pub axis_weights:[f64;3],
    pub pair_id: String,
    pub part_a: String,
    pub process_a: ProcessKind,
    pub part_b: String,
    pub process_b: ProcessKind,
    pub sigma_mm: f64,
    pub variance_share_pct: f64,
    pub pre_fail_rate_pct: f64,
    pub post_fail_rate_pct: f64,
}

/// Tool 63 (`ADR-23` L2): `assembly_monte_carlo_yield` 1,000-trial 3D tolerance stackup batch yield report.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AssemblyMonteCarloYieldReport {
    pub sampling_model:String,
    pub passing_trials:usize,
    pub limiting_pair:Option<String>,
    pub incomplete:bool,
    pub assembly_name: String,
    pub source_path: String,
    pub trials: usize,
    pub seed: u64,
    pub pre_fix_yield_pct: f64,
    pub post_fix_yield_pct: f64,
    pub cpk_pre: f64,
    pub cpk_post: f64,
    pub target_yield_pct: f64,
    pub yield_gate_pass: bool,
    pub histogram_bins: Vec<YieldHistogramBin>,
    pub worst_contributors: Vec<ToleranceContributor>,
    pub summary_zh: String,
    pub solve_time_ms: u64,
}

/// Reaction of the driven part in the direction opposing travel. Negative
/// force indicates the spring assists motion on the far side of the crest.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SnapPose {
    pub withdrawing:bool,
    pub stroke_mm:f64,
    pub flex_mm:f64,
    pub force_n:f64,
    pub contact:bool,
}

/// Tool 64 (`ADR-23` L3): Compliant cantilever snap-fit insertion & retention force audit.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SnapFitForceResult {
    pub counterpart_id:String,
    pub model:String,
    pub material:String,
    pub root_mm:[f64;3],
    pub stroke_axis:[f64;3],
    pub flex_axis:[f64;3],
    pub length_mm:f64,
    pub hook_start_mm:f64,
    pub width_mm:f64,
    pub thickness_mm:f64,
    pub lift_mm:f64,
    pub lead_slope:f64,
    pub return_slope:f64,
    pub elastic_limit_pct:f64,
    pub stiffness_n_mm:f64,
    pub max_flex_error_mm:f64,
    pub trace:Vec<SnapPose>,
    pub feature_id: String,
    pub part_id: String,
    pub insertion_force_n: f64,
    pub retention_force_n: f64,
    pub comfort_band_min_n: f64,
    pub comfort_band_max_n: f64,
    pub in_comfort_band: bool,
    pub max_strain_pct: f64,
}

/// Axis, pivot and visual IDs are in the same world frame as the meshes.
/// Coordinates are millimetres for a prismatic joint and radians otherwise.
#[derive(Debug,Clone,PartialEq,Serialize,Deserialize)]
pub struct MotionJoint {
    pub name:String,
    pub kind:String,
    pub parent:String,
    pub child:String,
    pub pivot_mm:[f64;3],
    pub axis:[f64;3],
    pub lower:f64,
    pub upper:f64,
    pub members:Vec<String>,
}

impl MotionJoint {
    /// Absolute pose relative to the imported zero configuration. A
    /// revolute joint rotates about a line in world coordinates.
    pub fn transform(&self, point:[f64;3], coordinate:f64)->[f64;3]{
        let a=self.axis;
        if self.kind=="prismatic"{
            return std::array::from_fn(|k|point[k]+a[k]*coordinate);
        }
        let p:[f64;3]=std::array::from_fn(|k|point[k]-self.pivot_mm[k]);
        let dp=a[0]*p[0]+a[1]*p[1]+a[2]*p[2];
        let (s,c)=coordinate.sin_cos();
        std::array::from_fn(|k|{
            let u=(k+1)%3;
            let v=(k+2)%3;
            self.pivot_mm[k]+p[k]*c+(a[u]*p[v]-a[v]*p[u])*s+a[k]*dp*(1.-c)
        })
    }
    pub fn coordinate(&self,index:usize,last:usize)->f64{
        if index==0||last<2{return 0.}
        if self.lower==0.{return self.upper*index as f64/last as f64}
        if self.upper==0.{return self.lower*index as f64/last as f64}
        // Pose zero, the lower stop and the upper stop are all explicit
        // frames. No interval crosses a change of direction.
        let steps=((last as f64*(-self.lower)/(self.upper-2.*self.lower)).round() as usize).clamp(1,last-1);
        if index<=steps{self.lower*index as f64/steps as f64}
        else{self.lower+(self.upper-self.lower)*(index-steps) as f64/(last-steps) as f64}
    }
}

#[derive(Debug,Default,Clone,PartialEq,Serialize,Deserialize)]
pub struct MotionCatalog {
    pub available:Vec<MotionJoint>,
    pub unresolved:Vec<String>,
}

/// Tool 64 (`ADR-23` L3): Single frame in assembled / exploded / N=24 insertion-sweep collision audit.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ContactFrameAudit {
    #[serde(default,skip_serializing_if="Option::is_none")]
    pub hotspot_mm:Option<[f64;3]>,
    #[serde(default,skip_serializing_if="Option::is_none")]
    pub pair:Option<[String;2]>,
    #[serde(default)]
    pub approximate:bool,
    #[serde(default,skip_serializing_if="Option::is_none")]
    pub joint_coordinate:Option<f64>,
    #[serde(default)]
    pub unresolved_pairs:usize,
    pub frame_index: usize,
    pub phase: String,
    pub progress_ratio: f64,
    pub min_clearance_mm: f64,
    pub penetration_count: usize,
    pub worst_pair: String,
}

/// Tool 64 (`ADR-23` L3): `assembly_simulate_contact_fit` contact, snap force, every-frame path & tip drift report.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AssemblyContactFitReport {
    /// The outer record always retains the original CAD controls. A
    /// second record tests the identical path on predicted surfaces.
    #[serde(default,skip_serializing_if="Option::is_none")]
    pub manufactured:Option<Box<AssemblyContactFitReport>>,
    #[serde(default)]
    pub unmodeled_members:Vec<String>,
    #[serde(default)]
    pub joints:MotionCatalog,
    #[serde(default,skip_serializing_if="Option::is_none")]
    pub joint:Option<MotionJoint>,
    #[serde(default)]
    pub intermediate_checks:usize,
    /// Adaptive samples belong to the interval following frame_index.
    /// Their ratio and joint coordinate are exact, never rounded to frames.
    #[serde(default)]
    pub intermediate_poses:Vec<ContactFrameAudit>,
    #[serde(default)]
    pub path_unresolved:bool,
    /// True only when the sampled poses and the continuous paths are clear.
    #[serde(default)]
    pub continuous_path_clear: bool,
    #[serde(default)]
    pub first_contact_ratio: Option<f64>,
    #[serde(default)]
    pub first_contact_pair: Option<[String;2]>,
    #[serde(default)]
    pub motion_model:String,
    /// Translation from the assembled pose to the end of the audited linear path.
    #[serde(default)]
    pub translations_mm: std::collections::BTreeMap<String, [f64; 3]>,
    pub assembly_name: String,
    pub source_path: String,
    pub frame_count: usize,
    pub min_clearance_mm: f64,
    pub every_frame_zero_penetration: bool,
    #[serde(default)]
    pub snap_issues:Vec<String>,
    #[serde(default)]
    pub snap_windows: Vec<SnapWindow>,
    pub snap_fits: Vec<SnapFitForceResult>,
    pub mean_insertion_force_n: f64,
    pub snap_comfort_pass: bool,
    pub load_kg: f64,
    pub coupled_tip_drift_mm: Option<f64>,
    #[serde(default)]
    pub drift_model:String,
    #[serde(default)]
    pub drift_members:Vec<String>,
    #[serde(default)]
    pub missing_member_studies:Vec<String>,
    #[serde(default)]
    pub member_displacements_mm:std::collections::BTreeMap<String,f64>,
    pub tip_drift_limit_mm: f64,
    pub tip_drift_pass: bool,
    pub frames: Vec<ContactFrameAudit>,
    pub summary_zh: String,
    pub solve_time_ms: u64,
}

/// Tool 65 (`ADR-24`): Dimension / GD&T / thread / roughness callout placed on the ISO 2D drawing.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DrawingCalloutItem {
    pub kind: String,
    pub label: String,
    pub value_mm: Option<f64>,
    pub tolerance: String,
}

/// Tool 65 (`ADR-24`): `drawing_export_iso_2d_pdf` real vector ISO 128 engineering drawing PDF report.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Iso2dDrawingPdfReport {
    #[serde(default)]
    pub mesh_sha256: String,
    #[serde(default)]
    pub batch_qty: u32,
    #[serde(default)]
    pub process: Option<ProcessKind>,
    pub part_id: String,
    pub source_path: String,
    pub pdf_path: String,
    pub pdf_size_bytes: u64,
    pub pdf_sha256: String,
    pub projection_backend: String,
    pub views_rendered: Vec<String>,
    pub bbox_mm: [f64; 3],
    pub material_label: String,
    pub finish_spec: String,
    pub general_tolerance: String,
    pub callout_count: usize,
    pub callouts: Vec<DrawingCalloutItem>,
    pub vector_segment_count: usize,
    pub hatch_line_count: usize,
    pub valid_pdf_header: bool,
    pub solve_time_ms: u64,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hard_constraints_defaults_match_prd() {
        let c = HardConstraints::default();
        assert!((c.base_spacing_locked_mm - 460.0).abs() < 1e-6);
        assert!(c.exterior_restyling_forbidden);
        assert_eq!(c.servo_model, "STS3250");
        assert!((c.servo_stall_torque_nm - 4.90).abs() < 1e-6);
        assert!((c.min_payload_g - 300.0).abs() < 1e-6);
        assert!((c.max_deflection_mm - 3.5).abs() < 1e-6);
        assert_eq!(c.initial_batch, 200);
        assert_eq!(c.scale_batch_min, 1000);
        assert_eq!(c.scale_batch_max, 5000);
    }

    #[test]
    fn manufacturing_process_loose_parsing_and_display() {
        assert_eq!(
            ManufacturingProcess::from_str_loose("alu_steel_insert"),
            Some(ManufacturingProcess::AluMoldSteelInsert)
        );
        assert_eq!(
            ManufacturingProcess::from_str_loose("718H"),
            Some(ManufacturingProcess::SteelMold718H)
        );
        assert_eq!(
            ManufacturingProcess::from_str_loose("cnc6061"),
            Some(ManufacturingProcess::Cnc6061)
        );
        assert_eq!(
            ManufacturingProcess::from_str_loose("pet-cf"),
            Some(ManufacturingProcess::FdmPetCf)
        );
        assert_eq!(ManufacturingProcess::from_str_loose("unknown_proc"), None);
        assert_eq!(ManufacturingProcess::AluMoldSteelInsert.display_zh(), "铝模+钢镶件");
    }

    #[test]
    fn default_spatial_zones_cover_all_three_semantics() {
        let zones = default_spatial_zones();
        assert_eq!(zones.len(), 3);
        assert!(zones.iter().any(|z| z.kind == ZoneKind::Preserve && z.locked));
        assert!(zones.iter().any(|z| z.kind == ZoneKind::Avoid && z.locked));
        assert!(zones.iter().any(|z| z.kind == ZoneKind::Grow && !z.locked));
    }

    #[test]
    fn design_brief_serde_json_roundtrip() {
        let brief = DesignBrief::default();
        let json = serde_json::to_string(&brief).unwrap();
        let decoded: DesignBrief = serde_json::from_str(&json).unwrap();
        assert_eq!(decoded.project_name, brief.project_name);
        assert_eq!(decoded.enabled_processes.len(), 4);
    }
}

pub mod resins;

pub mod coolant;
mod cooling_evidence;
pub mod fit_evidence;
pub mod fit_field;
