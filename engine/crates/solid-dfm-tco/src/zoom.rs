use solid_domain::{
    BubbleUpLedger, FrozenInterface, LocalVariant, ManufacturingProcess, ZoomBreadcrumb,
    ZoomLevel, ZoomScopeState, ZoneKind,
};

/// Build the ADR-09 4-tier single-source Semantic Zoom scope state (`L0 -> L1 -> L2 -> L3`)
/// reconciled cleanly against `base_robot_tco_cny` (`¥1,680` at N=200, or `¥1,666` after G1 Moldflow).
pub fn build_zoom_scope(
    level: ZoomLevel,
    target_id: &str,
    fullscreen: bool,
    selected_variant_id: Option<&str>,
    base_robot_tco_cny: f64,
) -> ZoomScopeState {
    let tid = if target_id.trim().is_empty() {
        default_target_for_level(level)
    } else {
        target_id.trim()
    };

    let ghost_opacity: f32 = match level {
        ZoomLevel::L0System => 0.0,
        ZoomLevel::L1Module | ZoomLevel::L2SubAssembly | ZoomLevel::L3Part => 0.15,
    };

    // Special Moldflow L3 branch: M02 bottom shell (ADR-10)
    if level == ZoomLevel::L3Part
        && (tid.eq_ignore_ascii_case("m02")
            || tid.eq_ignore_ascii_case("m02_bottom_shell")
            || tid.eq_ignore_ascii_case("m02_shell"))
    {
        return build_m02_moldflow_zoom_scope(fullscreen, selected_variant_id, base_robot_tco_cny);
    }

    match level {
        ZoomLevel::L0System => {
            let variants = vec![
                LocalVariant {
                    id: "plan_b".into(),
                    code: "Plan B".into(),
                    name: "肩肘 CNC + 内部 FDM + 3 套铝模（推荐）".into(),
                    process: ManufacturingProcess::Cnc6061,
                    local_cost_cny: base_robot_tco_cny,
                    local_mass_g: Some(12_850.0),
                    local_metric_label: "满载挠度 / 安全系数".into(),
                    local_metric_value: "1.91 mm · SF 3.08×".into(),
                    safety_factor: Some(3.08),
                    deflection_mm: Some(1.91),
                    bubble_up_robot_tco_cny: base_robot_tco_cny,
                    bubble_up_delta_cny: 0.0,
                    recommended: true,
                    feasible: true,
                },
                LocalVariant {
                    id: "plan_c".into(),
                    code: "Plan C".into(),
                    name: "全 6 轴 CNC 6061 旗舰刚性（= 1680 - 460 + 1230）".into(),
                    process: ManufacturingProcess::Cnc6061,
                    local_cost_cny: round_cny(base_robot_tco_cny - 460.0 + 1230.0),
                    local_mass_g: Some(13_180.0),
                    local_metric_label: "满载挠度 / 安全系数".into(),
                    local_metric_value: "1.09 mm · SF 4.77×".into(),
                    safety_factor: Some(4.77),
                    deflection_mm: Some(1.09),
                    bubble_up_robot_tco_cny: round_cny(base_robot_tco_cny - 460.0 + 1230.0),
                    bubble_up_delta_cny: 770.0,
                    recommended: false,
                    feasible: true,
                },
                LocalVariant {
                    id: "plan_d".into(),
                    code: "Plan D".into(),
                    name: "17 套传统全钢模方案（基线）".into(),
                    process: ManufacturingProcess::SteelMold718H,
                    local_cost_cny: 3250.0,
                    local_mass_g: Some(12_620.0),
                    local_metric_label: "满载挠度 / 安全系数".into(),
                    local_metric_value: "2.43 mm · SF 2.50×".into(),
                    safety_factor: Some(2.50),
                    deflection_mm: Some(2.43),
                    bubble_up_robot_tco_cny: 3250.0,
                    bubble_up_delta_cny: round_cny(3250.0 - base_robot_tco_cny),
                    recommended: false,
                    feasible: true,
                },
            ];
            let sel = pick_variant(&variants, selected_variant_id, "plan_b");
            let chain = BubbleUpLedger {
                l3_part_name: "肩部 CNC 大臂连杆 (P1)".into(),
                l3_part_cost_cny: 74.0,
                l2_subassembly_name: "左肩关节总成 (V1)".into(),
                l2_per_side_cost_cny: 148.0,
                l2_dual_arm_cost_cny: 296.0,
                l1_module_name: "双臂核心金属件组 (5 件 CNC)".into(),
                l1_module_cost_cny: if sel.id == "plan_c" { 1230.0 } else { 460.0 },
                l0_whole_robot_tco_cny: sel.bubble_up_robot_tco_cny,
                delta_vs_baseline_plan_b_cny: sel.bubble_up_delta_cny,
                symmetric_dual_arm: true,
                reconciled: true,
            };
            ZoomScopeState {
                current_level: ZoomLevel::L0System,
                target_id: "adora_nano_robot".into(),
                target_label: "L0 整机 · Adora Nano".into(),
                fullscreen,
                ghost_opacity,
                breadcrumbs: vec![ZoomBreadcrumb {
                    level: ZoomLevel::L0System,
                    target_id: "adora_nano_robot".into(),
                    label: "L0 整机".into(),
                }],
                frozen_interfaces: base_frozen_interfaces(),
                selected_variant_id: sel.id.clone(),
                local_variants: variants,
                bubble_up_chain: chain,
            }
        }
        ZoomLevel::L1Module => {
            let variants = vec![
                LocalVariant {
                    id: "m1_core_5cnc".into(),
                    code: "M1".into(),
                    name: "5 件核心 CNC 6061（肩座+大臂+SO-102 轴承环）".into(),
                    process: ManufacturingProcess::Cnc6061,
                    local_cost_cny: 460.0,
                    local_mass_g: Some(636.0),
                    local_metric_label: "满载挠度 / 安全系数".into(),
                    local_metric_value: "1.91 mm · SF 3.08×".into(),
                    safety_factor: Some(3.08),
                    deflection_mm: Some(1.91),
                    bubble_up_robot_tco_cny: base_robot_tco_cny,
                    bubble_up_delta_cny: 0.0,
                    recommended: true,
                    feasible: true,
                },
                LocalVariant {
                    id: "m2_full_6axis_cnc".into(),
                    code: "M2".into(),
                    name: "全 6 轴全连杆 CNC 6061 旗舰构型".into(),
                    process: ManufacturingProcess::Cnc6061,
                    local_cost_cny: 1230.0,
                    local_mass_g: Some(960.0),
                    local_metric_label: "满载挠度 / 安全系数".into(),
                    local_metric_value: "1.09 mm · SF 4.77×".into(),
                    safety_factor: Some(4.77),
                    deflection_mm: Some(1.09),
                    bubble_up_robot_tco_cny: round_cny(base_robot_tco_cny - 460.0 + 1230.0),
                    bubble_up_delta_cny: 770.0,
                    recommended: false,
                    feasible: true,
                },
                LocalVariant {
                    id: "m3_petcf_metal_shoulder".into(),
                    code: "M3".into(),
                    name: "PET-CF 打印远端 + 局部金属肩衬".into(),
                    process: ManufacturingProcess::FdmPetCf,
                    local_cost_cny: 310.0,
                    local_mass_g: Some(510.0),
                    local_metric_label: "满载挠度 / 安全系数".into(),
                    local_metric_value: "3.65 mm (超标) · SF 2.10×".into(),
                    safety_factor: Some(2.10),
                    deflection_mm: Some(3.65),
                    bubble_up_robot_tco_cny: round_cny(base_robot_tco_cny - 460.0 + 310.0),
                    bubble_up_delta_cny: -150.0,
                    recommended: false,
                    feasible: false,
                },
            ];
            let sel = pick_variant(&variants, selected_variant_id, "m1_core_5cnc");
            let chain = BubbleUpLedger {
                l3_part_name: "肩部 CNC 大臂连杆 (P1)".into(),
                l3_part_cost_cny: 74.0,
                l2_subassembly_name: "左肩关节总成 (V1)".into(),
                l2_per_side_cost_cny: 148.0,
                l2_dual_arm_cost_cny: 296.0,
                l1_module_name: sel.name.clone(),
                l1_module_cost_cny: sel.local_cost_cny,
                l0_whole_robot_tco_cny: sel.bubble_up_robot_tco_cny,
                delta_vs_baseline_plan_b_cny: sel.bubble_up_delta_cny,
                symmetric_dual_arm: true,
                reconciled: (base_robot_tco_cny - 460.0 + sel.local_cost_cny
                    - sel.bubble_up_robot_tco_cny)
                    .abs()
                    < 0.01,
            };
            ZoomScopeState {
                current_level: ZoomLevel::L1Module,
                target_id: "left_arm_module".into(),
                target_label: "L1 组件 · 左机械臂组件".into(),
                fullscreen,
                ghost_opacity,
                breadcrumbs: vec![
                    ZoomBreadcrumb {
                        level: ZoomLevel::L0System,
                        target_id: "adora_nano_robot".into(),
                        label: "L0 整机".into(),
                    },
                    ZoomBreadcrumb {
                        level: ZoomLevel::L1Module,
                        target_id: "left_arm_module".into(),
                        label: "L1 左机械臂".into(),
                    },
                ],
                frozen_interfaces: l1_frozen_interfaces(),
                selected_variant_id: sel.id.clone(),
                local_variants: variants,
                bubble_up_chain: chain,
            }
        }
        ZoomLevel::L2SubAssembly => {
            // Exact symmetric dual-arm bubble-up:
            // V1 ¥148/side -> L0 ¥1,680 (Δ ¥0)
            // V2 ¥265/side -> +¥117 × 2 = +¥234 -> L0 ¥1,914 (+¥234)
            // V3 ¥54/side  -> -¥94  × 2 = -¥188 -> L0 ¥1,492 (-¥188)
            let variants = vec![
                LocalVariant {
                    id: "v1_cnc_so102_ring".into(),
                    code: "V1".into(),
                    name: "CNC 6061 肩座 + SO-102 双侧轴承环（推荐）".into(),
                    process: ManufacturingProcess::Cnc6061,
                    local_cost_cny: 148.0,
                    local_mass_g: Some(256.0),
                    local_metric_label: "关节安全系数 / 整机挠度".into(),
                    local_metric_value: "SF 3.1× · 1.91 mm".into(),
                    safety_factor: Some(3.1),
                    deflection_mm: Some(1.91),
                    bubble_up_robot_tco_cny: base_robot_tco_cny,
                    bubble_up_delta_cny: 0.0,
                    recommended: true,
                    feasible: true,
                },
                LocalVariant {
                    id: "v2_5axis_crossed_roller".into(),
                    code: "V2".into(),
                    name: "一体 5 轴 CNC 叉架 + 交叉滚子轴承".into(),
                    process: ManufacturingProcess::Cnc6061,
                    local_cost_cny: 265.0,
                    local_mass_g: Some(292.0),
                    local_metric_label: "关节安全系数 / 整机挠度".into(),
                    local_metric_value: "SF 3.6× · 1.45 mm".into(),
                    safety_factor: Some(3.6),
                    deflection_mm: Some(1.45),
                    bubble_up_robot_tco_cny: round_cny(base_robot_tco_cny + 2.0 * (265.0 - 148.0)),
                    bubble_up_delta_cny: 234.0,
                    recommended: false,
                    feasible: true,
                },
                LocalVariant {
                    id: "v3_petcf_bushing".into(),
                    code: "V3".into(),
                    name: "PET-CF 打印肩座 + 金属轴套".into(),
                    process: ManufacturingProcess::FdmPetCf,
                    local_cost_cny: 54.0,
                    local_mass_g: Some(142.0),
                    local_metric_label: "关节安全系数 / 整机挠度".into(),
                    local_metric_value: "SF 1.6× · 3.75 mm (超标)".into(),
                    safety_factor: Some(1.6),
                    deflection_mm: Some(3.75),
                    bubble_up_robot_tco_cny: round_cny(base_robot_tco_cny + 2.0 * (54.0 - 148.0)),
                    bubble_up_delta_cny: -188.0,
                    recommended: false,
                    feasible: false,
                },
            ];
            let sel = pick_variant(&variants, selected_variant_id, "v1_cnc_so102_ring");
            let dual_cost = round_cny(sel.local_cost_cny * 2.0);
            let l1_cost = round_cny(460.0 + sel.bubble_up_delta_cny);
            let chain = BubbleUpLedger {
                l3_part_name: "肩部 CNC 大臂连杆 (P1)".into(),
                l3_part_cost_cny: round_cny(sel.local_cost_cny * 0.5),
                l2_subassembly_name: sel.name.clone(),
                l2_per_side_cost_cny: sel.local_cost_cny,
                l2_dual_arm_cost_cny: dual_cost,
                l1_module_name: "双臂核心金属件组 (对称联动 ×2)".into(),
                l1_module_cost_cny: l1_cost,
                l0_whole_robot_tco_cny: sel.bubble_up_robot_tco_cny,
                delta_vs_baseline_plan_b_cny: sel.bubble_up_delta_cny,
                symmetric_dual_arm: true,
                reconciled: (base_robot_tco_cny + 2.0 * (sel.local_cost_cny - 148.0)
                    - sel.bubble_up_robot_tco_cny)
                    .abs()
                    < 0.01,
            };
            ZoomScopeState {
                current_level: ZoomLevel::L2SubAssembly,
                target_id: "left_shoulder_assembly".into(),
                target_label: "L2 部件 · 左肩关节总成".into(),
                fullscreen,
                ghost_opacity,
                breadcrumbs: vec![
                    ZoomBreadcrumb {
                        level: ZoomLevel::L0System,
                        target_id: "adora_nano_robot".into(),
                        label: "L0 整机".into(),
                    },
                    ZoomBreadcrumb {
                        level: ZoomLevel::L1Module,
                        target_id: "left_arm_module".into(),
                        label: "L1 左机械臂".into(),
                    },
                    ZoomBreadcrumb {
                        level: ZoomLevel::L2SubAssembly,
                        target_id: "left_shoulder_assembly".into(),
                        label: "L2 左肩关节总成".into(),
                    },
                ],
                frozen_interfaces: l2_frozen_interfaces(),
                selected_variant_id: sel.id.clone(),
                local_variants: variants,
                bubble_up_chain: chain,
            }
        }
        ZoomLevel::L3Part => {
            // Exact L3 Shoulder CNC Upper Arm:
            // P1 ¥74 / 128g -> +¥74 clevis = ¥148/side -> L0 ¥1,680 (Δ ¥0)
            // P2 ¥98 / 96g  -> +¥24/side × 2 = +¥48   -> L0 ¥1,728 (+¥48)
            // P3 ¥62 / 164g -> -¥12/side × 2 = -¥24   -> L0 ¥1,656 (-¥24)
            let variants = vec![
                LocalVariant {
                    id: "p1_3axis_pocket".into(),
                    code: "P1".into(),
                    name: "3 轴减重掏槽 CNC 6061（推荐）".into(),
                    process: ManufacturingProcess::Cnc6061,
                    local_cost_cny: 74.0,
                    local_mass_g: Some(128.0),
                    local_metric_label: "单件重量 / 3 轴可达".into(),
                    local_metric_value: "128 g · R2.5 清根 PASS".into(),
                    safety_factor: Some(3.1),
                    deflection_mm: Some(1.91),
                    bubble_up_robot_tco_cny: base_robot_tco_cny,
                    bubble_up_delta_cny: 0.0,
                    recommended: true,
                    feasible: true,
                },
                LocalVariant {
                    id: "p2_5axis_bionic".into(),
                    code: "P2".into(),
                    name: "5 轴仿生拓扑极致轻量化 6061".into(),
                    process: ManufacturingProcess::Cnc6061,
                    local_cost_cny: 98.0,
                    local_mass_g: Some(96.0),
                    local_metric_label: "单件重量 / 减重幅度".into(),
                    local_metric_value: "96 g (-25% 重量)".into(),
                    safety_factor: Some(3.2),
                    deflection_mm: Some(1.88),
                    bubble_up_robot_tco_cny: round_cny(base_robot_tco_cny + 2.0 * (98.0 - 74.0)),
                    bubble_up_delta_cny: 48.0,
                    recommended: false,
                    feasible: true,
                },
                LocalVariant {
                    id: "p3_simple_thick_wall".into(),
                    code: "P3".into(),
                    name: "简版厚壁直槽方梁 CNC 6061".into(),
                    process: ManufacturingProcess::Cnc6061,
                    local_cost_cny: 62.0,
                    local_mass_g: Some(164.0),
                    local_metric_label: "单件重量 / 成本节省".into(),
                    local_metric_value: "164 g (+28% 惯量)".into(),
                    safety_factor: Some(3.4),
                    deflection_mm: Some(1.95),
                    bubble_up_robot_tco_cny: round_cny(base_robot_tco_cny + 2.0 * (62.0 - 74.0)),
                    bubble_up_delta_cny: -24.0,
                    recommended: false,
                    feasible: true,
                },
            ];
            let sel = pick_variant(&variants, selected_variant_id, "p1_3axis_pocket");
            let l2_per_side = round_cny(74.0 + sel.local_cost_cny); // ¥74 clevis + L3 upper arm
            let l2_dual = round_cny(l2_per_side * 2.0);
            let l1_cost = round_cny(460.0 + sel.bubble_up_delta_cny);
            let chain = BubbleUpLedger {
                l3_part_name: sel.name.clone(),
                l3_part_cost_cny: sel.local_cost_cny,
                l2_subassembly_name: "左肩关节总成 (肩座 ¥74 + 大臂)".into(),
                l2_per_side_cost_cny: l2_per_side,
                l2_dual_arm_cost_cny: l2_dual,
                l1_module_name: "双臂核心金属件组 (5 件 CNC)".into(),
                l1_module_cost_cny: l1_cost,
                l0_whole_robot_tco_cny: sel.bubble_up_robot_tco_cny,
                delta_vs_baseline_plan_b_cny: sel.bubble_up_delta_cny,
                symmetric_dual_arm: true,
                reconciled: (l2_per_side - 74.0 - sel.local_cost_cny).abs() < 0.01
                    && (base_robot_tco_cny + 2.0 * (sel.local_cost_cny - 74.0)
                        - sel.bubble_up_robot_tco_cny)
                        .abs()
                        < 0.01,
            };
            ZoomScopeState {
                current_level: ZoomLevel::L3Part,
                target_id: "shoulder_upper_arm_cnc".into(),
                target_label: "L3 单零件 · 肩部大臂连杆 (6061-T6)".into(),
                fullscreen,
                ghost_opacity,
                breadcrumbs: vec![
                    ZoomBreadcrumb {
                        level: ZoomLevel::L0System,
                        target_id: "adora_nano_robot".into(),
                        label: "L0 整机".into(),
                    },
                    ZoomBreadcrumb {
                        level: ZoomLevel::L1Module,
                        target_id: "left_arm_module".into(),
                        label: "L1 左机械臂".into(),
                    },
                    ZoomBreadcrumb {
                        level: ZoomLevel::L2SubAssembly,
                        target_id: "left_shoulder_assembly".into(),
                        label: "L2 左肩关节总成".into(),
                    },
                    ZoomBreadcrumb {
                        level: ZoomLevel::L3Part,
                        target_id: "shoulder_upper_arm_cnc".into(),
                        label: "L3 肩部大臂连杆".into(),
                    },
                ],
                frozen_interfaces: l3_frozen_interfaces(),
                selected_variant_id: sel.id.clone(),
                local_variants: variants,
                bubble_up_chain: chain,
            }
        }
    }
}

fn build_m02_moldflow_zoom_scope(
    fullscreen: bool,
    selected_variant_id: Option<&str>,
    base_robot_tco_cny: f64,
) -> ZoomScopeState {
    // Baseline M02 piece cost is ¥68 (robot ¥1,680). G1 drops piece to ¥54 (robot ¥1,666).
    let baseline_without_m02_delta = if (base_robot_tco_cny - 1666.0).abs() < 0.5 {
        1680.0
    } else {
        base_robot_tco_cny
    };
    let variants = vec![
        LocalVariant {
            id: "G1".into(),
            code: "G1".into(),
            name: "4 点平衡热流道（前内/后内/两翼根 · 推荐）".into(),
            process: ManufacturingProcess::AluMoldSteelInsert,
            local_cost_cny: 54.0,
            local_mass_g: Some(1186.0),
            local_metric_label: "锁模力 / 周期 / 铝模寿命".into(),
            local_metric_value: "285T (450T机) · 38s · 3.5k 次".into(),
            safety_factor: None,
            deflection_mm: None,
            bubble_up_robot_tco_cny: round_cny(baseline_without_m02_delta - 14.0),
            bubble_up_delta_cny: -14.0,
            recommended: true,
            feasible: true,
        },
        LocalVariant {
            id: "G2".into(),
            code: "G2".into(),
            name: "2 点顺序阀针热流道".into(),
            process: ManufacturingProcess::AluMoldSteelInsert,
            local_cost_cny: 59.0,
            local_mass_g: Some(1186.0),
            local_metric_label: "锁模力 / 周期 / 铝模寿命".into(),
            local_metric_value: "318T (450T机) · 44s · 3.1k 次".into(),
            safety_factor: None,
            deflection_mm: None,
            bubble_up_robot_tco_cny: round_cny(baseline_without_m02_delta - 9.0),
            bubble_up_delta_cny: -9.0,
            recommended: false,
            feasible: true,
        },
        LocalVariant {
            id: "G0".into(),
            code: "G0".into(),
            name: "原厂 3 点中心冷流道（模厂基线）".into(),
            process: ManufacturingProcess::AluMoldSteelInsert,
            local_cost_cny: 68.0,
            local_mass_g: Some(1186.0),
            local_metric_label: "锁模力 / 周期 / 风险".into(),
            local_metric_value: "402T (650T机) · 105s · 312°C 降解".into(),
            safety_factor: None,
            deflection_mm: None,
            bubble_up_robot_tco_cny: baseline_without_m02_delta,
            bubble_up_delta_cny: 0.0,
            recommended: false,
            feasible: false,
        },
    ];
    let sel = pick_variant(&variants, selected_variant_id, "G1");
    let chain = BubbleUpLedger {
        l3_part_name: "M02 主体底壳 (617×381×194 mm)".into(),
        l3_part_cost_cny: sel.local_cost_cny,
        l2_subassembly_name: "底壳总成 (模摊 ¥410 + 件费)".into(),
        l2_per_side_cost_cny: round_cny(410.0 + sel.local_cost_cny),
        l2_dual_arm_cost_cny: round_cny(410.0 + sel.local_cost_cny),
        l1_module_name: "外观大壳组 (M01 + M02 + M04)".into(),
        l1_module_cost_cny: round_cny(937.0 + sel.bubble_up_delta_cny),
        l0_whole_robot_tco_cny: sel.bubble_up_robot_tco_cny,
        delta_vs_baseline_plan_b_cny: sel.bubble_up_delta_cny,
        symmetric_dual_arm: false,
        reconciled: true,
    };
    ZoomScopeState {
        current_level: ZoomLevel::L3Part,
        target_id: "m02_bottom_shell".into(),
        target_label: "L3 单零件 · M02 主体底壳（模流寻优）".into(),
        fullscreen,
        ghost_opacity: 0.15,
        breadcrumbs: vec![
            ZoomBreadcrumb {
                level: ZoomLevel::L0System,
                target_id: "adora_nano_robot".into(),
                label: "L0 整机".into(),
            },
            ZoomBreadcrumb {
                level: ZoomLevel::L1Module,
                target_id: "outer_shells_module".into(),
                label: "L1 外观壳组".into(),
            },
            ZoomBreadcrumb {
                level: ZoomLevel::L2SubAssembly,
                target_id: "bottom_shell_assembly".into(),
                label: "L2 底壳总成".into(),
            },
            ZoomBreadcrumb {
                level: ZoomLevel::L3Part,
                target_id: "m02_bottom_shell".into(),
                label: "L3 M02 主体底壳".into(),
            },
        ],
        frozen_interfaces: vec![
            FrozenInterface {
                id: "if_m02_exterior_a".into(),
                name: "M02 外部工业外观 A 面与菱形散热格栅".into(),
                anchor: "@m02_exterior_surface".into(),
                constraint_rule: "外观零改动，仅允许调整内壁浇口与 14 处分型面排气槽".into(),
                tolerance_spec: "ΔA-Surface = 0.00 mm".into(),
                zone_kind: ZoneKind::Preserve,
            },
            FrozenInterface {
                id: "if_m02_27_inserts".into(),
                name: "底壳 27 颗 M3×8 热熔螺母柱孔位".into(),
                anchor: "@m02_heatset_bosses".into(),
                constraint_rule: "保持螺母柱壁厚 ≥ 2.2 mm 与原底座安装位对齐".into(),
                tolerance_spec: "±0.10 mm".into(),
                zone_kind: ZoneKind::Preserve,
            },
        ],
        selected_variant_id: sel.id.clone(),
        local_variants: variants,
        bubble_up_chain: chain,
    }
}

fn default_target_for_level(level: ZoomLevel) -> &'static str {
    match level {
        ZoomLevel::L0System => "adora_nano_robot",
        ZoomLevel::L1Module => "left_arm_module",
        ZoomLevel::L2SubAssembly => "left_shoulder_assembly",
        ZoomLevel::L3Part => "shoulder_upper_arm_cnc",
    }
}

fn pick_variant<'a>(
    variants: &'a [LocalVariant],
    requested: Option<&str>,
    fallback_id: &str,
) -> &'a LocalVariant {
    if let Some(req) = requested {
        if let Some(found) = variants.iter().find(|v| {
            v.id.eq_ignore_ascii_case(req) || v.code.eq_ignore_ascii_case(req)
        }) {
            return found;
        }
    }
    variants
        .iter()
        .find(|v| v.id == fallback_id)
        .unwrap_or(&variants[0])
}

fn base_frozen_interfaces() -> Vec<FrozenInterface> {
    vec![
        FrozenInterface {
            id: "if_base_460".into(),
            name: "原底座 460.0 mm 双臂中心距".into(),
            anchor: "@base_mount_460mm".into(),
            constraint_rule: "left/right_shoulder_fixed y=±0.2300 m 严格锁死".into(),
            tolerance_spec: "460.00 ±0.05 mm".into(),
            zone_kind: ZoneKind::Preserve,
        },
        FrozenInterface {
            id: "if_exterior_a".into(),
            name: "现有工业外观 A 面".into(),
            anchor: "@exterior_a_surface".into(),
            constraint_rule: "零外观重设计，仅在内部结构与材料/工艺层强化".into(),
            tolerance_spec: "0.00 mm".into(),
            zone_kind: ZoneKind::Preserve,
        },
    ]
}

fn l1_frozen_interfaces() -> Vec<FrozenInterface> {
    let mut v = base_frozen_interfaces();
    v.push(FrozenInterface {
        id: "if_1031_reach".into(),
        name: "10-31 加长臂展总长".into(),
        anchor: "@arm_reach_465mm".into(),
        constraint_rule: "保留 J1→TCP 465.79 mm 原臂展与双臂对称镜像".into(),
        tolerance_spec: "465.79 ±0.10 mm".into(),
        zone_kind: ZoneKind::Preserve,
    });
    v
}

fn l2_frozen_interfaces() -> Vec<FrozenInterface> {
    vec![
        FrozenInterface {
            id: "if_shoulder_flange".into(),
            name: "460 mm 底座肩部安装法兰".into(),
            anchor: "@left_shoulder_mount".into(),
            constraint_rule: "自动标绿冻结：与原底座 dz-gdb 4×M4 螺孔 100% 对齐".into(),
            tolerance_spec: "±0.05 mm".into(),
            zone_kind: ZoneKind::Preserve,
        },
        FrozenInterface {
            id: "if_sts3250_bolt".into(),
            name: "STS3250 舵机安装孔位与出轴基准".into(),
            anchor: "@sts3250_j2_axis".into(),
            constraint_rule: "适配 4.90 N·m STS3250 机身与 SO-102 6805 双侧轴承环".into(),
            tolerance_spec: "Ø37.00 H7 (+0.025/-0.000)".into(),
            zone_kind: ZoneKind::Preserve,
        },
    ]
}

fn l3_frozen_interfaces() -> Vec<FrozenInterface> {
    vec![
        FrozenInterface {
            id: "if_j2_j3_pitch".into(),
            name: "J2→J3 大臂孔距 136.50 mm".into(),
            anchor: "@upper_arm_j2_j3".into(),
            constraint_rule: "锁死上下轴承孔距与 6061-T6 3 轴可达内角 R≥2.5 mm".into(),
            tolerance_spec: "136.50 ±0.03 mm".into(),
            zone_kind: ZoneKind::Preserve,
        },
        FrozenInterface {
            id: "if_bearing_bore".into(),
            name: "SO-102 双侧支撑轴承止口".into(),
            anchor: "@so102_bearing_seat".into(),
            constraint_rule: "同轴度 ≤ 0.02 mm，严禁减重掏槽侵入轴承座环 3 mm 壁厚".into(),
            tolerance_spec: "H7 / ⊥0.02".into(),
            zone_kind: ZoneKind::Preserve,
        },
    ]
}

fn round_cny(v: f64) -> f64 {
    (v * 100.0).round() / 100.0
}
