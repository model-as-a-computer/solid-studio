//! Fixed Adora Nano comparison fixture. The dimensions, component
//! catalog and costs describe only this example. Its results cannot
//! establish release evidence for an imported model.
use crate::zoom;
use solid_domain::{
    BomGroup, BomLedger, BomLineItem, CandidatePlan, CostRampPoint, DfmFinding,
    DfmInspectionReport, DfmOption, DfmSeverity, GateCheck, HardConstraints, ManufacturingProcess,
    MetricDelta, ProposalSnapshot, ProposalStatus, Stage, ZoomLevel, ZoomScopeState,
};
use solid_physics::adora_reference::solve_variant_physics;
use std::collections::BTreeMap;
use thiserror::Error;

pub const INFLECTION_VOLUME: u32 = 2400;
pub const ALU_MOLD_SHOT_LIFE: u32 = 3000;
pub const BASELINE_STEEL_MOLD_COUNT: u32 = 17;
pub const BASELINE_STEEL_UPFRONT_CNY: f64 = 520_000.0;
pub const TOTAL_M3X8_INSERTS: u32 = 78;
pub const TOTAL_M2X6_INSERTS: u32 = 18;

#[derive(Debug, Error)]
pub enum DfmTcoError {
    #[error("Unknown DFM finding id: {0}")]
    UnknownFinding(String),
    #[error("Unknown DFM option '{option}' for finding '{finding}'")]
    UnknownOption { finding: String, option: String },
    #[error("Unknown BOM group or line id: {0}")]
    UnknownBomGroup(String),
    #[error("Process '{process:?}' is not allowed for BOM line '{line_id}'")]
    DisallowedProcess {
        line_id: String,
        process: ManufacturingProcess,
    },
    #[error("Batch volume {0} out of supported range [20..=10000]")]
    InvalidBatchVolume(u32),
}

pub type Result<T> = std::result::Result<T, DfmTcoError>;

/// Stateful single-source-of-truth DFM & TCO configuration for interactive UI / MCP mutations.
#[derive(Debug, Clone)]
pub struct DfmTcoModel {
    pub constraints: HardConstraints,
    pub batch_volume: u32,
    pub m02_decision: String, // "alu_steel_insert" | "steel_718h"
    pub m02_confirmed: bool,
    pub m04_draft_fixed: bool,
    /// Active ADR-10 Moldflow gate decision ("G0" baseline, "G1" 4-pt hot runner, "G2" 2-pt valve, "G3" five-point hot runner).
    pub moldflow_gate_id: Option<String>,
    pub m02_piece_cost_override_cny: Option<f64>,
    pub m02_alu_mold_life_override: Option<u32>,
    /// Per-line process overrides (`m02_bottom_shell`, `m01_m04_shells`, `cnc_arm_links`,
    /// `base_plate_reuse`, `fdm_internal_brackets`, `inserts_bearings_std`).
    pub process_overrides: BTreeMap<String, ManufacturingProcess>,
}

impl Default for DfmTcoModel {
    fn default() -> Self {
        let mut overrides = BTreeMap::new();
        overrides.insert(
            "m02_bottom_shell".to_string(),
            ManufacturingProcess::AluMoldSteelInsert,
        );
        overrides.insert(
            "m01_m04_shells".to_string(),
            ManufacturingProcess::AluMold7075,
        );
        overrides.insert("cnc_arm_links".to_string(), ManufacturingProcess::Cnc6061);
        overrides.insert(
            "base_plate_reuse".to_string(),
            ManufacturingProcess::ReuseOriginal,
        );
        overrides.insert(
            "fdm_internal_brackets".to_string(),
            ManufacturingProcess::FdmPetCf,
        );
        overrides.insert(
            "inserts_bearings_std".to_string(),
            ManufacturingProcess::StandardFastener,
        );
        Self {
            constraints: solid_domain::adora_reference::constraints(),
            batch_volume: 200,
            m02_decision: "alu_steel_insert".to_string(),
            m02_confirmed: false,
            m04_draft_fixed: false,
            moldflow_gate_id: None,
            m02_piece_cost_override_cny: None,
            m02_alu_mold_life_override: None,
            process_overrides: overrides,
        }
    }
}

impl DfmTcoModel {
    /// Compatibility data for a non-reference session. No example BOM lines,
    /// shoulder constraints or approved decisions belong to an imported design.
    pub fn inactive(constraints: HardConstraints, batch_volume: u32) -> Self {
        Self {
            constraints,
            batch_volume,
            m02_decision: String::new(),
            m02_confirmed: false,
            m04_draft_fixed: false,
            moldflow_gate_id: None,
            m02_piece_cost_override_cny: None,
            m02_alu_mold_life_override: None,
            process_overrides: BTreeMap::new(),
        }
    }

    pub fn with_batch(batch_volume: u32) -> Result<Self> {
        validate_batch(batch_volume)?;
        let mut m = Self::default();
        m.set_batch_volume(batch_volume)?;
        Ok(m)
    }

    pub fn set_batch_volume(&mut self, batch_volume: u32) -> Result<()> {
        validate_batch(batch_volume)?;
        self.batch_volume = batch_volume;
        Ok(())
    }

    /// Populate a reference fixture for demonstrations and tests.
    pub fn apply_example_choices(&mut self) {
        let _ = self.dfm_apply_decision("m02_sliders", "alu_steel_insert");
        let _ = self.dfm_apply_decision("m04_draft", "auto_draft_2deg");
    }

    /// ADR-10 Part B linkage: adopt a Moldflow gate candidate (`G0`, `G1`, `G2`, `G3`),
    /// updating M02 piece cost (`¥68 -> ¥54` for G1), 7075 Alu mold shot life (`2,200 -> 3,500`),
    /// whole-robot TCO (`¥1,680 -> ¥1,666`), and Gate G7 status.
    pub fn apply_moldflow_gate_decision(&mut self, gate_id: &str) -> Result<BomLedger> {
        let gid = gate_id.trim().to_ascii_uppercase();
        let (shots,unit)=solid_domain::m02_reference_quote(&gid).ok_or_else(|| DfmTcoError::UnknownOption{
            finding:"m02_moldflow_gate".to_string(),
            option:gate_id.to_string(),
        })?;
        // Selecting a budget changes neither the DFM finding nor its approval.
        self.moldflow_gate_id=Some(gid);
        self.m02_piece_cost_override_cny=Some(unit);
        self.m02_alu_mold_life_override=Some(shots);
        Ok(self.compute_bom_ledger())
    }

    /// Build ADR-09 multi-level Semantic Zoom scope reconciled with current TCO ledger.
    pub fn zoom_scope(
        &self,
        level: ZoomLevel,
        target_id: &str,
        fullscreen: bool,
        selected_variant_id: Option<&str>,
    ) -> ZoomScopeState {
        let bom = self.compute_bom_ledger();
        zoom::build_zoom_scope(level, target_id, fullscreen, selected_variant_id, bom.unit_tco_cny)
    }

    /// Interactive DFM decision mutation matching ADR-06 & `HD_DESIGN_SPEC.md`.
    pub fn dfm_apply_decision(
        &mut self,
        finding_id: &str,
        option_id: &str,
    ) -> Result<DfmInspectionReport> {
        match finding_id {
            "m02_sliders" | "m02_bottom_shell" => match option_id {
                "alu_steel_insert" | "m02_alu_steel_insert" => {
                    self.m02_decision = "alu_steel_insert".to_string();
                    self.m02_confirmed = true;
                    self.process_overrides.insert(
                        "m02_bottom_shell".to_string(),
                        ManufacturingProcess::AluMoldSteelInsert,
                    );
                }
                "steel_718h" | "m02_steel_718h" => {
                    self.m02_decision = "steel_718h".to_string();
                    self.m02_confirmed = true;
                    self.process_overrides.insert(
                        "m02_bottom_shell".to_string(),
                        ManufacturingProcess::SteelMold718H,
                    );
                }
                _ => {
                    return Err(DfmTcoError::UnknownOption {
                        finding: finding_id.to_string(),
                        option: option_id.to_string(),
                    });
                }
            },
            "m04_draft" | "m04_gimbal_shell" => match option_id {
                "auto_draft_2deg" | "m04_auto_draft_2deg" => {
                    self.m04_draft_fixed = true;
                }
                _ => {
                    return Err(DfmTcoError::UnknownOption {
                        finding: finding_id.to_string(),
                        option: option_id.to_string(),
                    });
                }
            },
            _ => return Err(DfmTcoError::UnknownFinding(finding_id.to_string())),
        }
        Ok(self.dfm_inspect("plan_b"))
    }

    /// Interactive BOM process switcher matching ADR-07 & `HD_DESIGN_SPEC.md`.
    pub fn bom_switch_process(
        &mut self,
        group_or_line_id: &str,
        process: ManufacturingProcess,
    ) -> Result<BomLedger> {
        let target_key = match group_or_line_id {
            "m02_bottom_shell" | "m02" => "m02_bottom_shell",
            "m01_m04_shells" | "m01_m04" | "outer_shells" => "m01_m04_shells",
            "cnc_arm_links" | "metal_load_bearing" | "arm_links" => "cnc_arm_links",
            "base_plate_reuse" | "dz_gdb" => "base_plate_reuse",
            "fdm_internal_brackets" | "internal_brackets" | "internal_brackets_std" => {
                "fdm_internal_brackets"
            }
            "inserts_bearings_std" | "fasteners" => "inserts_bearings_std",
            _ => return Err(DfmTcoError::UnknownBomGroup(group_or_line_id.to_string())),
        };

        let allowed = allowed_processes_for(target_key);
        if !allowed.contains(&process) {
            return Err(DfmTcoError::DisallowedProcess {
                line_id: target_key.to_string(),
                process,
            });
        }

        self.process_overrides.insert(target_key.to_string(), process);
        if target_key == "m02_bottom_shell" {
            self.m02_confirmed = true;
            self.m02_decision = if process == ManufacturingProcess::SteelMold718H {
                "steel_718h".to_string()
            } else {
                "alu_steel_insert".to_string()
            };
        }
        Ok(self.compute_bom_ledger())
    }

    /// Compute exact 3-group, 6-line BOM ledger + 200→5k volume ramp curve.
    pub fn compute_bom_ledger(&self) -> BomLedger {
        let n = self.batch_volume;
        let auto_steel_active = n >= INFLECTION_VOLUME;

        let mut line1 = build_line_item(
            "m02_bottom_shell",
            "outer_shells",
            "M02 底壳（四面行位）",
            "617×381×194 mm · 1186 g · 550T · 27×M3×8",
            1,
            self.effective_process("m02_bottom_shell", auto_steel_active),
            n,
        );
        if line1.process == ManufacturingProcess::AluMoldSteelInsert
            || line1.process == ManufacturingProcess::SteelMold718H
        {
            if let Some(piece_ov) = self.m02_piece_cost_override_cny {
                if n == 200 && line1.process == ManufacturingProcess::AluMoldSteelInsert {
                    line1.piece_cost_per_unit_cny = round_cny(piece_ov);
                } else {
                    // Carry the nominal runner budget difference across batch sizes.
                    let delta = piece_ov - 68.0;
                    line1.piece_cost_per_unit_cny =
                        round_cny((line1.piece_cost_per_unit_cny + delta).max(18.0));
                }
                line1.unit_total_cny =
                    round_cny(line1.mold_amort_per_unit_cny + line1.piece_cost_per_unit_cny);
            }
            if line1.process == ManufacturingProcess::AluMoldSteelInsert {
                if let Some(life_ov) = self.m02_alu_mold_life_override {
                    line1.mold_life_shots = Some(life_ov);
                }
            }
            if let Some(gid) = &self.moldflow_gate_id {
                line1.part_summary = format!("617×381×194 mm · 1186 g · {gid} 参考预算 · 27×M3×8");
            }
        }
        let line2 = build_line_item(
            "m01_m04_shells",
            "outer_shells",
            "M01 前壳 + M04 云台面后壳（1+1）",
            "前壳 652 g (550T) + 云台面后壳 183 g (200T)",
            3,
            self.effective_process("m01_m04_shells", auto_steel_active),
            n,
        );
        let g1_sub = round_cny(line1.unit_total_cny + line2.unit_total_cny);
        let group1 = BomGroup {
            id: "outer_shells".to_string(),
            title: "一、外观大壳".to_string(),
            subtotal_unit_cny: g1_sub,
            items: vec![line1, line2],
        };

        let line3 = build_line_item(
            "cnc_arm_links",
            "metal_load_bearing",
            "肩座/大臂/轴承强化环（5 件 CNC 6061）",
            "左右肩座 + 左右大臂 + SO-102 轴承强化环",
            5,
            self.effective_process("cnc_arm_links", auto_steel_active),
            n,
        );
        let line4 = build_line_item(
            "base_plate_reuse",
            "metal_load_bearing",
            "原底座安装板 dz-gdb（460 mm 锁死沿用）",
            "AL5052/Q235 原有钣金底板零改动沿用",
            1,
            self.effective_process("base_plate_reuse", auto_steel_active),
            n,
        );
        let g2_sub = round_cny(line3.unit_total_cny + line4.unit_total_cny);
        let group2 = BomGroup {
            id: "metal_load_bearing".to_string(),
            title: "二、高受力金属件".to_string(),
            subtotal_unit_cny: g2_sub,
            items: vec![line3, line4],
        };

        let line5 = build_line_item(
            "fdm_internal_brackets",
            "internal_brackets_std",
            "13 种内部免模支架（M11–M17 砍掉 7 套模）",
            "底座舵机/摄像头/主板/电池/风扇/Mac mini 内部支架",
            13,
            self.effective_process("fdm_internal_brackets", auto_steel_active),
            n,
        );
        let line6 = build_line_item(
            "inserts_bearings_std",
            "internal_brackets_std",
            "96 颗热熔螺母与 SO-102 双侧轴承套件",
            "78× M3×8 + 18× M2×6 黄铜热熔螺母 + 6805/6704 轴承",
            96,
            self.effective_process("inserts_bearings_std", auto_steel_active),
            n,
        );
        let g3_sub = round_cny(line5.unit_total_cny + line6.unit_total_cny);
        let group3 = BomGroup {
            id: "internal_brackets_std".to_string(),
            title: "三、内部支架与标准件".to_string(),
            subtotal_unit_cny: g3_sub,
            items: vec![line5, line6],
        };

        let groups = vec![group1, group2, group3];
        let unit_tco_cny = round_cny(groups.iter().map(|g| g.subtotal_unit_cny).sum());
        let mold_count: u32 = groups
            .iter()
            .flat_map(|g| g.items.iter())
            .map(|i| i.mold_count)
            .sum();
        let upfront_mold_cny: f64 = groups
            .iter()
            .flat_map(|g| g.items.iter())
            .map(|i| i.upfront_mold_cny)
            .sum();

        let baseline_steel_unit_tco_cny = plan_d_steel_17_unit_tco(n);
        let unit_savings_pct = round_1(
            ((baseline_steel_unit_tco_cny - unit_tco_cny) / baseline_steel_unit_tco_cny) * 100.0,
        );
        let upfront_savings_cny = BASELINE_STEEL_UPFRONT_CNY - upfront_mold_cny;
        let upfront_savings_pct =
            round_1((upfront_savings_cny / BASELINE_STEEL_UPFRONT_CNY) * 100.0);

        let ramp_curve = build_cost_ramp_curve();

        BomLedger {
            batch_volume: n,
            groups,
            unit_tco_cny,
            baseline_steel_unit_tco_cny,
            unit_savings_pct,
            mold_count,
            upfront_mold_cny,
            baseline_steel_mold_count: BASELINE_STEEL_MOLD_COUNT,
            baseline_steel_upfront_cny: BASELINE_STEEL_UPFRONT_CNY,
            upfront_savings_cny,
            upfront_savings_pct,
            m3x8_inserts: TOTAL_M3X8_INSERTS,
            m2x6_inserts: TOTAL_M2X6_INSERTS,
            total_inserts: TOTAL_M3X8_INSERTS + TOTAL_M2X6_INSERTS,
            inflection_volume: INFLECTION_VOLUME,
            ramp_curve,
        }
    }

    fn effective_process(&self, key: &str, auto_steel_active: bool) -> ManufacturingProcess {
        let base = self
            .process_overrides
            .get(key)
            .copied()
            .unwrap_or(ManufacturingProcess::FdmPetCf);
        // Above inflection (~2,400 units), default Alu molds seamlessly upgrade to 718H steel via zero-redraw STEP
        if auto_steel_active {
            match (key, base) {
                ("m02_bottom_shell", ManufacturingProcess::AluMoldSteelInsert) => {
                    return ManufacturingProcess::SteelMold718H;
                }
                ("m01_m04_shells", ManufacturingProcess::AluMold7075) => {
                    return ManufacturingProcess::SteelMold718H;
                }
                ("fdm_internal_brackets", ManufacturingProcess::FdmPetCf) => {
                    return ManufacturingProcess::SteelMold718H;
                }
                _ => {}
            }
        }
        base
    }

    /// Generate the 4 Pareto candidate plans (A / B / C / D) at current batch volume & payload.
    pub fn explore_pareto(&self, payload_g: f64, max_deflection_mm: f64) -> Vec<CandidatePlan> {
        let mut c = self.constraints.clone();
        c.min_payload_g = payload_g;
        c.max_deflection_mm = max_deflection_mm;

        let n = self.batch_volume;
        let ledger_b = self.compute_bom_ledger();

        let phys_a = solve_variant_physics("plan_a", payload_g, &c);
        let phys_b = solve_variant_physics("plan_b", payload_g, &c);
        let phys_c = solve_variant_physics("plan_c", payload_g, &c);
        let phys_d = solve_variant_physics("plan_d", payload_g, &c);

        let tco_a = plan_a_petcf_unit_tco(n);
        let tco_b = ledger_b.unit_tco_cny;
        let tco_c = round_cny(tco_b + plan_c_extra_cnc_delta(n));
        let tco_d = plan_d_steel_17_unit_tco(n);

        let b_badge = if n >= INFLECTION_VOLUME {
            Some("推荐 · 已平滑切换 718H 钢模".to_string())
        } else {
            Some("首批推荐 · 省模费 69%".to_string())
        };

        let mut cands = vec![
            CandidatePlan {
                id: "plan_a".to_string(),
                code: "A".to_string(),
                name: "方案 A · 全 PET-CF 打印轻量化".to_string(),
                summary: "零开模成本，但 300 g 满伸展挠度 3.8 mm 略超 3.5 mm 红线".to_string(),
                batch_volume: n,
                unit_tco_cny: tco_a,
                upfront_mold_cny: 0.0,
                mold_count: 0,
                physics: phys_a,
                recommended: false,
                pareto_optimal: false,
                badge: Some("刚度未达标".to_string()),
            },
            CandidatePlan {
                id: "plan_b".to_string(),
                code: "B".to_string(),
                name: "方案 B · 肩肘 CNC + 内部 FDM + 3 套铝模".to_string(),
                summary: "肩座/大臂 CNC 6061 + SO-102 轴承环 + 3 套大壳铝模 + 13 件 FDM 内部支架"
                    .to_string(),
                batch_volume: n,
                unit_tco_cny: tco_b,
                upfront_mold_cny: ledger_b.upfront_mold_cny,
                mold_count: ledger_b.mold_count,
                physics: phys_b,
                recommended: false,
                pareto_optimal: true,
                badge: b_badge,
            },
            CandidatePlan {
                id: "plan_c".to_string(),
                code: "C".to_string(),
                name: "方案 C · 全臂 CNC 6061 旗舰刚性".to_string(),
                summary: "全连杆 CNC 6061-T6，末端挠度 1.1 mm，安全系数 4.8，单台成本较高"
                    .to_string(),
                batch_volume: n,
                unit_tco_cny: tco_c,
                upfront_mold_cny: ledger_b.upfront_mold_cny,
                mold_count: ledger_b.mold_count,
                physics: phys_c,
                recommended: false,
                pareto_optimal: true,
                badge: Some("极致刚性".to_string()),
            },
            CandidatePlan {
                id: "plan_d".to_string(),
                code: "D".to_string(),
                name: "方案 D · 17 套传统全钢模方案".to_string(),
                summary: "沿用原 17 套 S136HH/718H 钢模方案，前期模费 ¥52.0 万，首批摊销过重"
                    .to_string(),
                batch_volume: n,
                unit_tco_cny: tco_d,
                upfront_mold_cny: BASELINE_STEEL_UPFRONT_CNY,
                mold_count: BASELINE_STEEL_MOLD_COUNT,
                physics: phys_d,
                recommended: false,
                pareto_optimal: false,
                badge: Some("传统基线".to_string()),
            },
        ];

        // P1-11: NEVER recommend an infeasible candidate (`!deflection_pass || torque_margin < 1.0`)!
        let best_feasible = cands
            .iter()
            .enumerate()
            .filter(|(_, p)| p.physics.deflection_pass && p.physics.torque_margin_ratio >= 1.0)
            .min_by(|(_, a), (_, b)| {
                a.unit_tco_cny
                    .partial_cmp(&b.unit_tco_cny)
                    .unwrap_or(std::cmp::Ordering::Equal)
            })
            .map(|(i, _)| i);
        if let Some(bi) = best_feasible {
            cands[bi].recommended = true;
        } else {
            for p in &mut cands {
                p.recommended = false;
                p.pareto_optimal = false;
                p.badge = Some("全部候选不满足物理/扭矩红线".to_string());
            }
        }
        cands
    }

    /// Plain-language 4-process DFM inspection report (2 action-required + 16 quiet pass).
    pub fn dfm_inspect(&self, plan_id: &str) -> DfmInspectionReport {
        let m02_finding = DfmFinding {
            id: "m02_sliders".to_string(),
            part_code: "M02".to_string(),
            title: "M02 底壳 · 四面行位铝模寿命风险".to_string(),
            process: if self.m02_decision == "steel_718h" {
                ManufacturingProcess::SteelMold718H
            } else {
                ManufacturingProcess::AluMoldSteelInsert
            },
            severity: if self.m02_confirmed {
                DfmSeverity::Pass
            } else {
                DfmSeverity::Error
            },
            action_required: !self.m02_confirmed,
            resolved: self.m02_confirmed,
            selected_option: if self.m02_confirmed {
                Some(self.m02_decision.clone())
            } else {
                None
            },
            plain_explanation: "底壳两侧菱形散热格栅与底面接口需要四面行位+前模抽芯。严禁改动工业外观，纯 7075 铝滑块在 500 模次后易拉伤卡滞。".to_string(),
            business_impact: "首批 200 台采用「7075 铝模仁 + 钢制行位镶件」可在外观零改动下达成 3,000 模次寿命，并比 718H 永久钢模直省 ¥4.5 万前期模费。".to_string(),
            world_pos_mm: [18.0, 0.0, 95.0],
            options: vec![
                DfmOption {
                    id: "alu_steel_insert".to_string(),
                    label: "7075 铝模仁 + 钢制行位镶件（200 台推荐）".to_string(),
                    summary: "外观零改动，寿命 3,000 模次，模费 ¥8.2 万，比全钢模省 ¥4.5 万".to_string(),
                    recommended_for_batch: "50-2400 台".to_string(),
                    upfront_delta_cny: -45_000.0,
                    mold_life_shots: 3000,
                    exterior_unchanged: true,
                },
                DfmOption {
                    id: "steel_718h".to_string(),
                    label: "718H 永久钢模（1k-5k 一步到位）".to_string(),
                    summary: "外观零改动，寿命 100,000 模次，模费 ¥12.7 万，免去放量二次开模".to_string(),
                    recommended_for_batch: "2400-5000+ 台".to_string(),
                    upfront_delta_cny: 45_000.0,
                    mold_life_shots: 100_000,
                    exterior_unchanged: true,
                },
            ],
        };

        let m04_finding = DfmFinding {
            id: "m04_draft".to_string(),
            part_code: "M04".to_string(),
            title: "M04 云台面后壳 · 内壁加强筋拔模 0.8° 偏小".to_string(),
            process: ManufacturingProcess::AluMold7075,
            severity: if self.m04_draft_fixed {
                DfmSeverity::Pass
            } else {
                DfmSeverity::Warning
            },
            action_required: !self.m04_draft_fixed,
            resolved: self.m04_draft_fixed,
            selected_option: if self.m04_draft_fixed {
                Some("auto_draft_2deg".to_string())
            } else {
                None
            },
            plain_explanation: "云台面后壳内部不可见加强筋当前拔模角仅 0.8°，晒纹脱模易拉白粘模。仅调整内壁筋位至 2.0°，外观 A 面零变动。".to_string(),
            business_impact: "一键修复零额外模具成本，不良率可从 ~6% 降至 <0.5%，且完全兼容未来 718H 钢模零重画切换。".to_string(),
            world_pos_mm: [75.0, 0.0, 382.0],
            options: vec![DfmOption {
                id: "auto_draft_2deg".to_string(),
                label: "一键微调内壁筋拔模 0.8° → 2.0°".to_string(),
                summary: "仅调整内部加强筋拔模角，外部工业造型零变化，模费增量 ¥0".to_string(),
                recommended_for_batch: "全批量推荐".to_string(),
                upfront_delta_cny: 0.0,
                mold_life_shots: 100_000,
                exterior_unchanged: true,
            }],
        };

        let mut action_required = Vec::new();
        let mut passed = build_16_quiet_pass_checks();

        for f in [m02_finding, m04_finding] {
            if f.action_required {
                action_required.push(f);
            } else {
                passed.insert(0, f);
            }
        }

        let all_resolved = action_required.is_empty();
        DfmInspectionReport {
            plan_id: plan_id.to_string(),
            batch_volume: self.batch_volume,
            action_required,
            passed,
            all_resolved,
        }
    }

    /// Reference checklist only. Printing and machining require measured geometry.
    pub fn reference_checks(&self) -> Vec<GateCheck> {
        let phys = solve_variant_physics("plan_b", self.constraints.min_payload_g, &self.constraints);
        let dfm = self.dfm_inspect("plan_b");
        let bom = self.compute_bom_ledger();

        let sum_check: f64 = bom.groups.iter().map(|g| g.subtotal_unit_cny).sum();
        let bom_reconciled = (sum_check - bom.unit_tco_cny).abs() < 0.01 && bom.total_inserts == 96;

        vec![
            GateCheck {
                id: "G1".to_string(),
                code: "BASE_EXTERIOR_LOCK".to_string(),
                title: "原底座 460 mm 与外观零改动".to_string(),
                passed: self.constraints.exterior_restyling_forbidden
                    && (self.constraints.base_spacing_locked_mm - 460.0).abs() < 0.01,
                detail: "left/right_shoulder_fixed = ±0.2300 m (精确 460.0 mm), 外观 A 面零偏差"
                    .to_string(),
                remediation_stage: Stage::Brief,
            },
            GateCheck {
                id: "G2".to_string(),
                code: "ARM_REACH_STS3250".to_string(),
                title: "10-31 臂长保留与 STS3250 匹配".to_string(),
                passed: phys.torque_margin_ratio >= 1.5
                    && (self.constraints.servo_stall_torque_nm - 4.90).abs() < 0.05,
                detail: format!(
                    "臂展 {:.2} mm 锁死保留, STS3250 4.90 N·m 扭矩裕度 {:.2}× (需 {:.2} N·m)",
                    phys.arm_reach_mm, phys.torque_margin_ratio, phys.j2_required_torque_nm
                ),
                remediation_stage: Stage::Brief,
            },
            GateCheck {
                id: "G3".to_string(),
                code: "PAYLOAD_300G_STIFFNESS".to_string(),
                title: "300 g 满载挠度 ≤ 3.5 mm".to_string(),
                passed: phys.deflection_pass && phys.safety_factor >= 2.0,
                detail: format!(
                    "方案 B 末端挠度 {:.2} mm (≤ 3.5 mm, 较原机 {:.1}%), Von Mises SF = {:.2}",
                    phys.tip_deflection_mm, phys.deflection_delta_pct_vs_baseline, phys.safety_factor
                ),
                remediation_stage: Stage::Explore,
            },
            GateCheck {
                id: "G4".to_string(),
                code: "GIMBAL_352_CLEARANCE".to_string(),
                title: "352° 云台与双臂运动零干涉".to_string(),
                passed: phys.gimbal_clear,
                detail: format!(
                    "352° 全扫掠最小包络间隙 {:.2} mm (> 15 mm 安全余量)",
                    phys.gimbal_clearance_mm
                ),
                remediation_stage: Stage::Brief,
            },
            GateCheck {
                id: "G5".to_string(),
                code: "FDM_WATERTIGHT_PLATE".to_string(),
                title: "3D 打印支架水密与 256×256 排盘".to_string(),
                passed: false,
                detail: "参考模型未核验实际零件水密性、切片及排盘，请在当前装配体交付页核验".into(),
                remediation_stage: Stage::Tune,
            },
            GateCheck {
                id: "G6".to_string(),
                code: "CNC_3AXIS_REACHABLE".to_string(),
                title: "CNC 6061 3 轴可达与内角 R≥2.0".to_string(),
                passed: false,
                detail: "参考模型未核验实际刀具、圆角及装夹可达性，请按零件运行 CNC 检查".into(),
                remediation_stage: Stage::Tune,
            },
            GateCheck {
                id: "G7".to_string(),
                code: "MOLD_DUAL_TRACK_DFM".to_string(),
                title: "铝模/钢模双工艺 DFM 拍板签核".to_string(),
                passed: dfm.all_resolved,
                detail: if dfm.all_resolved {
                    if let Some(ref gid) = self.moldflow_gate_id {
                        format!(
                            "M02 已拍板 ({}, 模流浇口 {} -> 铝模寿命 {} 次) 且 M04 内壁拔模已修正至 2.0°",
                            self.m02_decision,
                            gid,
                            self.m02_alu_mold_life_override.unwrap_or(ALU_MOLD_SHOT_LIFE)
                        )
                    } else {
                        format!(
                            "M02 已拍板 ({}) 且 M04 内壁拔模已自动修正至 2.0°",
                            self.m02_decision
                        )
                    }
                } else {
                    format!(
                        "尚有 {} 项需拍板（M02 行位方案 / M04 内壁拔模角）",
                        dfm.action_required.len()
                    )
                },
                remediation_stage: Stage::Tune,
            },
            GateCheck {
                id: "G8".to_string(),
                code: "BOM_96_INSERTS_TCO".to_string(),
                title: "96 颗热熔螺母与 TCO 账本闭合".to_string(),
                passed: bom_reconciled,
                detail: format!(
                    "N={} 台单台 TCO ¥{:.0} ({} 套模 ¥{:.1} 万), 78×M3×8 + 18×M2×6 = 96 颗精确核对",
                    bom.batch_volume,
                    bom.unit_tco_cny,
                    bom.mold_count,
                    bom.upfront_mold_cny / 10_000.0
                ),
                remediation_stage: Stage::Tune,
            },
        ]
    }
}

pub fn default_proposal_snapshot() -> ProposalSnapshot {
    ProposalSnapshot {
        proposal_id: "prop_so102_shoulder_v4".to_string(),
        version: 4,
        title: "左/右肩 CNC 6061 强化 + SO-102 双侧轴承环移植".to_string(),
        status: ProposalStatus::Pending,
        ghost_enabled: true,
        temp_tab_active: false,
        camera_follow_anchor: "@left_shoulder_mount".to_string(),
        deltas: vec![
            MetricDelta {
                label: "300 g 末端挠度".to_string(),
                before: "7.5 mm".to_string(),
                after: "1.9 mm (-75%)".to_string(),
                improved: true,
            },
            MetricDelta {
                label: "前期开模套数".to_string(),
                before: "17 套钢模 (¥52.0 万)".to_string(),
                after: "3 套铝模 (¥15.9 万)".to_string(),
                improved: true,
            },
            MetricDelta {
                label: "首批 200 台单台 TCO".to_string(),
                before: "¥3,250".to_string(),
                after: "¥1,680 (-48%)".to_string(),
                improved: true,
            },
        ],
    }
}

fn validate_batch(batch_volume: u32) -> Result<()> {
    if !(20..=10_000).contains(&batch_volume) {
        return Err(DfmTcoError::InvalidBatchVolume(batch_volume));
    }
    Ok(())
}

fn allowed_processes_for(key: &str) -> Vec<ManufacturingProcess> {
    match key {
        "m02_bottom_shell" => vec![
            ManufacturingProcess::AluMoldSteelInsert,
            ManufacturingProcess::SteelMold718H,
            ManufacturingProcess::SlaTough,
        ],
        "m01_m04_shells" => vec![
            ManufacturingProcess::AluMold7075,
            ManufacturingProcess::SteelMold718H,
            ManufacturingProcess::SlaTough,
        ],
        "cnc_arm_links" => vec![
            ManufacturingProcess::Cnc6061,
            ManufacturingProcess::FdmPetCf,
            ManufacturingProcess::SteelMold718H,
        ],
        "base_plate_reuse" => vec![
            ManufacturingProcess::ReuseOriginal,
            ManufacturingProcess::Cnc6061,
        ],
        "fdm_internal_brackets" => vec![
            ManufacturingProcess::FdmPetCf,
            ManufacturingProcess::SlaTough,
            ManufacturingProcess::AluMold7075,
            ManufacturingProcess::SteelMold718H,
        ],
        "inserts_bearings_std" => vec![ManufacturingProcess::StandardFastener],
        _ => vec![ManufacturingProcess::FdmPetCf],
    }
}

/// Piece-cost volume discount factor anchored cleanly at 200, 1k, 2k, 5k.
fn lerp_piece(n: u32, p200: f64, p1k: f64, p2k: f64, p5k: f64) -> f64 {
    let nf = n as f64;
    if nf <= 200.0 {
        p200
    } else if nf <= 1000.0 {
        p200 + (p1k - p200) * ((nf - 200.0) / 800.0)
    } else if nf <= 2000.0 {
        p1k + (p2k - p1k) * ((nf - 1000.0) / 1000.0)
    } else if nf <= 5000.0 {
        p2k + (p5k - p2k) * ((nf - 2000.0) / 3000.0)
    } else {
        // Gentle additional learning curve 5k..10k (up to 6% cheaper)
        p5k * (1.0 - 0.06 * ((nf - 5000.0) / 5000.0).min(1.0))
    }
}

fn build_line_item(
    id: &str,
    group_id: &str,
    name: &str,
    part_summary: &str,
    qty_per_unit: u32,
    process: ManufacturingProcess,
    n: u32,
) -> BomLineItem {
    let nf = n as f64;
    let alu_sets_needed = n.div_ceil(ALU_MOLD_SHOT_LIFE).max(1) as f64;

    let (mold_count, upfront_mold_cny, piece_cost, mold_life) = match (id, process) {
        // 1. M02 Bottom Shell
        ("m02_bottom_shell", ManufacturingProcess::AluMoldSteelInsert) => (
            1,
            82_000.0 * alu_sets_needed,
            lerp_piece(n, 68.0, 63.0, 60.5, 58.0),
            Some(ALU_MOLD_SHOT_LIFE),
        ),
        ("m02_bottom_shell", ManufacturingProcess::SteelMold718H) => (
            1,
            127_000.0, // Exact +¥4.5万 vs Alu+Steel-Insert (¥8.2万)
            lerp_piece(n, 56.0, 49.0, 45.0, 42.0),
            Some(100_000),
        ),
        ("m02_bottom_shell", ManufacturingProcess::SlaTough) => {
            (0, 0.0, lerp_piece(n, 580.0, 520.0, 490.0, 460.0), None)
        }

        // 2. M01 Front Shell + M04 Gimbal Shells (1+1)
        ("m01_m04_shells", ManufacturingProcess::AluMold7075) => (
            2,
            (48_000.0 + 29_000.0) * alu_sets_needed, // ¥77,000 -> ¥385/unit at N=200
            lerp_piece(n, 74.0, 69.0, 66.0, 62.0),
            Some(ALU_MOLD_SHOT_LIFE),
        ),
        ("m01_m04_shells", ManufacturingProcess::SteelMold718H) => (
            2,
            98_000.0 + 65_000.0, // ¥163,000 (total 3 steel shell molds = ¥290,000)
            lerp_piece(n, 60.0, 53.0, 49.0, 46.0),
            Some(100_000),
        ),
        ("m01_m04_shells", ManufacturingProcess::SlaTough) => {
            (0, 0.0, lerp_piece(n, 520.0, 470.0, 440.0, 410.0), None)
        }

        // 3. 5 CNC 6061 Load-Bearing Arm Parts
        ("cnc_arm_links", ManufacturingProcess::Cnc6061) => {
            (0, 0.0, lerp_piece(n, 460.0, 446.0, 412.0, 240.0), None)
        }
        ("cnc_arm_links", ManufacturingProcess::FdmPetCf) => {
            (0, 0.0, lerp_piece(n, 165.0, 152.0, 145.0, 138.0), None)
        }
        ("cnc_arm_links", ManufacturingProcess::SteelMold718H) => (
            2,
            110_000.0,
            lerp_piece(n, 95.0, 82.0, 76.0, 68.0),
            Some(100_000),
        ),

        // 4. Reused Base Plate dz-gdb
        ("base_plate_reuse", ManufacturingProcess::ReuseOriginal) => (0, 0.0, 0.0, None),
        ("base_plate_reuse", ManufacturingProcess::Cnc6061) => {
            (0, 0.0, lerp_piece(n, 185.0, 150.0, 132.0, 110.0), None)
        }

        // 5. 13 Internal Non-Cosmetic Brackets (M11..M17)
        ("fdm_internal_brackets", ManufacturingProcess::FdmPetCf) => {
            (0, 0.0, lerp_piece(n, 132.0, 132.0, 126.0, 118.0), None)
        }
        ("fdm_internal_brackets", ManufacturingProcess::SlaTough) => {
            (0, 0.0, lerp_piece(n, 178.0, 166.0, 156.0, 145.0), None)
        }
        ("fdm_internal_brackets", ManufacturingProcess::AluMold7075) => (
            7,
            78_000.0 * alu_sets_needed,
            lerp_piece(n, 58.0, 52.0, 48.0, 44.0),
            Some(ALU_MOLD_SHOT_LIFE),
        ),
        ("fdm_internal_brackets", ManufacturingProcess::SteelMold718H) => (
            7,
            110_000.0,
            lerp_piece(n, 92.0, 82.0, 76.0, 72.0),
            Some(100_000),
        ),

        // 6. 96 Heat-Set Inserts + SO-102 Bearings
        ("inserts_bearings_std", _) => {
            (0, 0.0, lerp_piece(n, 151.0, 151.0, 146.0, 110.0), None)
        }
        _ => (0, 0.0, 100.0, None),
    };

    let mold_amort = round_cny(upfront_mold_cny / nf);
    let piece = round_cny(piece_cost);
    let unit_total = round_cny(mold_amort + piece);

    BomLineItem {
        id: id.to_string(),
        group_id: group_id.to_string(),
        name: name.to_string(),
        part_summary: part_summary.to_string(),
        qty_per_unit,
        process,
        allowed_processes: allowed_processes_for(id),
        mold_count,
        upfront_mold_cny,
        mold_amort_per_unit_cny: mold_amort,
        piece_cost_per_unit_cny: piece,
        unit_total_cny: unit_total,
        mold_life_shots: mold_life,
    }
}

/// Plan A (All PET-CF FDM) unit TCO curve.
pub fn plan_a_petcf_unit_tco(n: u32) -> f64 {
    round_cny(lerp_piece(n, 1180.0, 1090.0, 1040.0, 980.0))
}

/// Additional CNC 6061 arm link cost for Plan C (Full 6-axis CNC ¥1,230 vs 5-part CNC ¥460 = +¥770 at N=200 -> ¥2,450).
pub fn plan_c_extra_cnc_delta(n: u32) -> f64 {
    round_cny(lerp_piece(n, 770.0, 600.0, 500.0, 340.0))
}

/// Plan D (17 baseline steel molds, ¥52.0万 upfront) unit TCO curve: exact ¥3,250 at N=200.
pub fn plan_d_steel_17_unit_tco(n: u32) -> f64 {
    let amort = BASELINE_STEEL_UPFRONT_CNY / (n as f64);
    let piece_and_std = lerp_piece(n, 650.0, 590.0, 555.0, 520.0);
    round_cny(amort + piece_and_std)
}

/// Pure aluminum-mold stay-on curve (explicitly shows 3,000-shot re-tooling step jump at N > 3,000).
pub fn hybrid_stay_on_alu_unit_tco(n: u32) -> f64 {
    let sets = n.div_ceil(ALU_MOLD_SHOT_LIFE).max(1) as f64;
    let alu_upfront = 159_000.0 * sets;
    let nf = n as f64;
    let shells_piece = lerp_piece(n, 142.0, 132.0, 126.5, 120.0);
    let cnc = lerp_piece(n, 460.0, 446.0, 412.0, 240.0);
    let fdm = lerp_piece(n, 132.0, 132.0, 126.0, 118.0);
    let std = lerp_piece(n, 151.0, 151.0, 146.0, 110.0);
    // Progressive core maintenance surcharge as shot count nears 3,000 limit
    let wear_surcharge = if n > 1800 {
        ((n.min(3000) - 1800) as f64 / 1200.0) * 38.0
    } else {
        0.0
    };
    round_cny(alu_upfront / nf + shells_piece + cnc + fdm + std + wear_surcharge)
}

/// Seamless zero-redraw transition curve: Alu molds up to ~2,400 units, then 718H permanent steel
/// molds reaching exact ¥590/unit at N = 5,000.
pub fn hybrid_steel_718h_unit_tco(n: u32) -> f64 {
    let nf = n as f64;
    // 3 large shell 718H molds (¥290k) + family steel molds for 13 internal brackets (¥110k) = ¥400k
    let molds_718h = 290_000.0 + 110_000.0;
    let shells_piece = lerp_piece(n, 116.0, 102.0, 94.0, 88.0);
    let cnc = lerp_piece(n, 460.0, 446.0, 412.0, 240.0);
    let internal_piece = lerp_piece(n, 92.0, 82.0, 76.0, 72.0);
    let std = lerp_piece(n, 151.0, 151.0, 146.0, 110.0);
    // Check N=5000: 400000/5000 (80) + 88 + 240 + 72 + 110 = 590.0 EXACT!
    round_cny(molds_718h / nf + shells_piece + cnc + internal_piece + std)
}

pub fn build_cost_ramp_curve() -> Vec<CostRampPoint> {
    let volumes = [50, 100, 200, 500, 1000, 1500, 2000, 2400, 3000, 3500, 5000, 10_000];
    volumes
        .into_iter()
        .map(|v| {
            let alu = hybrid_stay_on_alu_unit_tco(v);
            let steel_auto = if v < INFLECTION_VOLUME {
                alu
            } else {
                hybrid_steel_718h_unit_tco(v)
            };
            let steel_17 = plan_d_steel_17_unit_tco(v);
            let penalty = v > ALU_MOLD_SHOT_LIFE;
            let rec = if v < INFLECTION_VOLUME {
                "3 套铝模+钢镶件 + 13 件 FDM"
            } else {
                "同 STEP 零重画切换 718H 永久钢模"
            };
            CostRampPoint {
                batch_volume: v,
                hybrid_alu_unit_cny: alu,
                hybrid_auto_switch_unit_cny: steel_auto,
                steel_17_baseline_unit_cny: steel_17,
                alu_retooling_penalty_applied: penalty,
                recommended_tooling: rec.to_string(),
            }
        })
        .collect()
}

fn build_16_quiet_pass_checks() -> Vec<DfmFinding> {
    let items: [(&str, &str, &str, ManufacturingProcess); 16] = [
        ("pass_fdm_watertight", "INT-01..13", "13 件内部支架闭合流形水密校验通过", ManufacturingProcess::FdmPetCf),
        ("pass_fdm_plate", "PLATE-256", "256×256 mm 打印平台自动排盘间隙 ≥ 6 mm", ManufacturingProcess::FdmPetCf),
        ("pass_fdm_boss", "BOSS-M3/M2", "热熔螺母柱壁厚 ≥ 2.2 mm（适配 M3×8 / M2×6）", ManufacturingProcess::FdmPetCf),
        ("pass_fdm_overhang", "INT-OVERHANG", "悬垂倾角 ≤ 45°，免支撑稳定打印", ManufacturingProcess::FdmPetCf),
        ("pass_so102_clamp", "SO102-D6", "SO-102 拉杆夹具 D6.0 / D6.1 / D6.2 公差测试片就绪", ManufacturingProcess::FdmPetCf),
        ("pass_cnc_3axis", "ARM-SH-L/R", "CNC 6061 左右肩座与大臂 3 轴装夹完全可达", ManufacturingProcess::Cnc6061),
        ("pass_cnc_fillet", "ARM-FILLET", "CNC 内腔转角圆角全部 R ≥ 2.5 mm，无清根死角", ManufacturingProcess::Cnc6061),
        ("pass_cnc_wall", "ARM-WALL", "6061-T6 最小结构壁厚 3.0 mm（≥ 2.0 mm 振刀安全线）", ManufacturingProcess::Cnc6061),
        ("pass_cnc_bearing", "SO102-BRG", "双侧轴承孔 H7 精密铰孔（Ø37.00 +0.025/-0.000）", ManufacturingProcess::Cnc6061),
        ("pass_m01_draft", "M01", "M01 前壳拔模角 ≥ 2.0° 且外观 A 面晒纹均匀", ManufacturingProcess::AluMold7075),
        ("pass_m01_wall", "M01-WALL", "M01 前壳主壁厚 2.8 mm 均匀过渡，无缩水风险", ManufacturingProcess::AluMold7075),
        ("pass_steel_compat", "STEP-SYNC", "M01/M02/M04 分型面兼容 7075 铝模与 718H 钢模零重画", ManufacturingProcess::SteelMold718H),
        ("pass_base_460", "DZ-GDB", "460.0 mm 原底座双臂安装孔距锁死零偏差", ManufacturingProcess::ReuseOriginal),
        ("pass_exterior_zero", "EXT-A-SURF", "工业设计外观 A 面偏差 0.00 mm（严守红线）", ManufacturingProcess::AluMoldSteelInsert),
        ("pass_gimbal_352", "HEAD-352", "352° 云台全扫掠与强化双肩保持 > 25 mm 净空", ManufacturingProcess::Cnc6061),
        ("pass_inserts_96", "STD-96", "96 颗热熔螺母（78×M3×8 + 18×M2×6）与 BOM 精确对齐", ManufacturingProcess::StandardFastener),
    ];

    items
        .into_iter()
        .map(|(id, part, title, proc)| DfmFinding {
            id: id.to_string(),
            part_code: part.to_string(),
            title: title.to_string(),
            process: proc,
            severity: DfmSeverity::Pass,
            action_required: false,
            resolved: true,
            selected_option: None,
            plain_explanation: "自动化工艺规则核验已静默通过。".to_string(),
            business_impact: "无需人工干预，可直接进入工厂直发包。".to_string(),
            world_pos_mm: [0.0, 0.0, 200.0],
            options: Vec::new(),
        })
        .collect()
}

fn round_cny(v: f64) -> f64 {
    (v * 100.0).round() / 100.0
}

fn round_1(v: f64) -> f64 {
    (v * 10.0).round() / 10.0
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn exact_1680_tco_and_reconciliation_at_batch_200() {
        let model = DfmTcoModel::default();
        let bom = model.compute_bom_ledger();

        assert_eq!(bom.batch_volume, 200);
        assert_eq!(bom.groups.len(), 3);
        assert!((bom.groups[0].subtotal_unit_cny - 937.0).abs() < 1e-6);
        assert!((bom.groups[1].subtotal_unit_cny - 460.0).abs() < 1e-6);
        assert!((bom.groups[2].subtotal_unit_cny - 283.0).abs() < 1e-6);
        assert!((bom.unit_tco_cny - 1680.0).abs() < 1e-6);

        // Exact line breakdown
        assert!((bom.groups[0].items[0].mold_amort_per_unit_cny - 410.0).abs() < 1e-6);
        assert!((bom.groups[0].items[0].piece_cost_per_unit_cny - 68.0).abs() < 1e-6);
        assert!((bom.groups[0].items[0].unit_total_cny - 478.0).abs() < 1e-6);
        assert!((bom.groups[0].items[1].mold_amort_per_unit_cny - 385.0).abs() < 1e-6);
        assert!((bom.groups[0].items[1].piece_cost_per_unit_cny - 74.0).abs() < 1e-6);
        assert!((bom.groups[0].items[1].unit_total_cny - 459.0).abs() < 1e-6);
        assert!((bom.groups[1].items[0].unit_total_cny - 460.0).abs() < 1e-6);
        assert!((bom.groups[1].items[1].unit_total_cny - 0.0).abs() < 1e-6);
        assert!((bom.groups[2].items[0].unit_total_cny - 132.0).abs() < 1e-6);
        assert!((bom.groups[2].items[1].unit_total_cny - 151.0).abs() < 1e-6);

        // Tooling & baseline comparison
        assert_eq!(bom.mold_count, 3);
        assert!((bom.upfront_mold_cny - 159_000.0).abs() < 1e-6);
        assert_eq!(bom.baseline_steel_mold_count, 17);
        assert!((bom.baseline_steel_upfront_cny - 520_000.0).abs() < 1e-6);
        assert!((bom.upfront_savings_cny - 361_000.0).abs() < 1e-6);
        assert!((bom.upfront_savings_pct - 69.4).abs() < 0.2);
        assert!((bom.baseline_steel_unit_tco_cny - 3250.0).abs() < 1e-6);
        assert!((bom.unit_savings_pct - 48.3).abs() < 0.2);
        assert_eq!(bom.m3x8_inserts, 78);
        assert_eq!(bom.m2x6_inserts, 18);
        assert_eq!(bom.total_inserts, 96);
    }

    #[test]
    fn volume_ramp_inflection_5k_590_and_alu_3000_retooling_penalty() {
        let model_1k = DfmTcoModel::with_batch(1000).unwrap();
        let model_2k = DfmTcoModel::with_batch(2000).unwrap();
        let model_5k = DfmTcoModel::with_batch(5000).unwrap();

        assert!((model_1k.compute_bom_ledger().unit_tco_cny - 1020.0).abs() < 1.0);
        assert!((model_2k.compute_bom_ledger().unit_tco_cny - 890.0).abs() < 1.0);
        assert!((model_5k.compute_bom_ledger().unit_tco_cny - 590.0).abs() < 1e-6);

        // Verify 3,000-shot Alu re-tooling penalty jump between 3,000 and 3,500
        let alu_3000 = hybrid_stay_on_alu_unit_tco(3000);
        let alu_3500 = hybrid_stay_on_alu_unit_tco(3500);
        assert!(
            alu_3500 > alu_3000,
            "3,000-shot Alu re-tooling penalty must cause upward jump: 3000={} vs 3500={}",
            alu_3000,
            alu_3500
        );

        // Verify 718H steel beats staying on Alu after inflection (2400 -> 5000)
        assert!(hybrid_steel_718h_unit_tco(5000) < hybrid_stay_on_alu_unit_tco(5000));
        assert!((hybrid_steel_718h_unit_tco(5000) - 590.0).abs() < 1e-6);
    }

    #[test]
    fn interactive_dfm_and_bom_mutations_update_8_gates() {
        let mut model = DfmTcoModel::default();
        // Two unmeasured geometry controls and one unresolved DFM decision.
        let gates_before = model.reference_checks();
        assert_eq!(gates_before.iter().filter(|g| g.passed).count(), 5);
        assert!(!gates_before[6].passed);

        // Switch M02 to 718H permanent steel -> upfront rises by +¥45,000
        model
            .dfm_apply_decision("m02_sliders", "steel_718h")
            .unwrap();
        let bom_steel_m02 = model.compute_bom_ledger();
        assert!((bom_steel_m02.upfront_mold_cny - 204_000.0).abs() < 1e-6);

        // A reference decision cannot supply geometry evidence for G5 or G6.
        model
            .dfm_apply_decision("m02_sliders", "alu_steel_insert")
            .unwrap();
        model
            .dfm_apply_decision("m04_draft", "auto_draft_2deg")
            .unwrap();
        let gates_after = model.reference_checks();
        assert_eq!(gates_after.iter().filter(|g| g.passed).count(), 6);
        assert!(!gates_after[4].passed && !gates_after[5].passed && gates_after[6].passed);

        // Switch internal 13 brackets from FDM to 718H steel molds -> adds 7 molds (+¥110k)
        let bom_switched = model
            .bom_switch_process("fdm_internal_brackets", ManufacturingProcess::SteelMold718H)
            .unwrap();
        assert_eq!(bom_switched.mold_count, 10);
        assert!((bom_switched.upfront_mold_cny - 269_000.0).abs() < 1e-6);
    }

    #[test]
    fn pareto_explore_returns_four_plans_with_plan_b_recommended() {
        let model = DfmTcoModel::default();
        let plans = model.explore_pareto(300.0, 3.5);
        assert_eq!(plans.len(), 4);
        assert_eq!(plans[0].code, "A");
        assert!(!plans[0].physics.deflection_pass);
        assert_eq!(plans[1].code, "B");
        assert!(plans[1].recommended);
        assert!((plans[1].unit_tco_cny - 1680.0).abs() < 1e-6);
        assert_eq!(plans[2].code, "C");
        assert!(plans[2].pareto_optimal);
        assert_eq!(plans[3].code, "D");
        assert!((plans[3].unit_tco_cny - 3250.0).abs() < 1e-6);
    }

    #[test]
    fn invalid_batch_and_dfm_errors_are_rejected() {
        assert!(DfmTcoModel::with_batch(10).is_err());
        assert!(DfmTcoModel::with_batch(50_000).is_err());
        let mut model = DfmTcoModel::default();
        assert!(model.dfm_apply_decision("unknown_finding", "x").is_err());
        assert!(model.dfm_apply_decision("m02_sliders", "bogus_opt").is_err());
        assert!(model
            .bom_switch_process("inserts_bearings_std", ManufacturingProcess::Cnc6061)
            .is_err());
    }

    #[test]
    fn cost_ramp_curve_covers_50_to_10000_monotonically_for_auto_switch() {
        let curve = build_cost_ramp_curve();
        assert_eq!(curve.first().unwrap().batch_volume, 50);
        assert_eq!(curve.last().unwrap().batch_volume, 10_000);
        for w in curve.windows(2) {
            assert!(
                w[1].hybrid_auto_switch_unit_cny <= w[0].hybrid_auto_switch_unit_cny + 1e-6,
                "Auto-switch TCO should decline monotonically: {} ({}) -> {} ({})",
                w[0].batch_volume,
                w[0].hybrid_auto_switch_unit_cny,
                w[1].batch_volume,
                w[1].hybrid_auto_switch_unit_cny
            );
        }
    }

    #[test]
    fn adr09_four_tier_semantic_zoom_exact_reconciliation() {
        let model = DfmTcoModel::default();

        // L0: Plan B 1680, Plan C 2450 (= 1680 - 460 + 1230), Plan D 3250
        let z0 = model.zoom_scope(ZoomLevel::L0System, "adora_nano_robot", false, None);
        assert_eq!(z0.ghost_opacity, 0.0);
        assert!(!z0.fullscreen);
        assert!((z0.local_variants[0].bubble_up_robot_tco_cny - 1680.0).abs() < 1e-6);
        assert!((z0.local_variants[1].bubble_up_robot_tco_cny - 2450.0).abs() < 1e-6);
        assert!((z0.local_variants[2].bubble_up_robot_tco_cny - 3250.0).abs() < 1e-6);

        // L1: 5 CNC parts 460, Full 6-axis CNC 1230 (-> 2450), PET-CF + metal shoulder 310 (-> 1530)
        let z1 = model.zoom_scope(ZoomLevel::L1Module, "left_arm_module", true, Some("M2"));
        assert!(z1.fullscreen);
        assert!((z1.ghost_opacity - 0.15).abs() < 1e-6);
        assert!((z1.local_variants[0].local_cost_cny - 460.0).abs() < 1e-6);
        assert!((z1.local_variants[1].local_cost_cny - 1230.0).abs() < 1e-6);
        assert!((z1.local_variants[2].local_cost_cny - 310.0).abs() < 1e-6);
        assert!((z1.bubble_up_chain.l0_whole_robot_tco_cny - 2450.0).abs() < 1e-6);
        assert!(z1.bubble_up_chain.reconciled);

        // L2: V1 148/side -> 1680, V2 265/side -> 1914 (+234), V3 54/side -> 1492 (-188)
        let z2 = model.zoom_scope(ZoomLevel::L2SubAssembly, "left_shoulder_assembly", false, Some("V2"));
        assert!((z2.local_variants[0].bubble_up_robot_tco_cny - 1680.0).abs() < 1e-6);
        assert!((z2.local_variants[1].bubble_up_robot_tco_cny - 1914.0).abs() < 1e-6);
        assert!((z2.local_variants[1].bubble_up_delta_cny - 234.0).abs() < 1e-6);
        assert!((z2.local_variants[2].bubble_up_robot_tco_cny - 1492.0).abs() < 1e-6);
        assert!((z2.local_variants[2].bubble_up_delta_cny - (-188.0)).abs() < 1e-6);
        assert!(z2.bubble_up_chain.reconciled);

        // L3: P1 74/128g, P2 98/96g, P3 62/164g
        let z3 = model.zoom_scope(ZoomLevel::L3Part, "shoulder_upper_arm_cnc", true, Some("P1"));
        assert!((z3.local_variants[0].local_cost_cny - 74.0).abs() < 1e-6);
        assert_eq!(z3.local_variants[0].local_mass_g, Some(128.0));
        assert!((z3.local_variants[1].local_cost_cny - 98.0).abs() < 1e-6);
        assert_eq!(z3.local_variants[1].local_mass_g, Some(96.0));
        assert!((z3.local_variants[2].local_cost_cny - 62.0).abs() < 1e-6);
        assert_eq!(z3.local_variants[2].local_mass_g, Some(164.0));
        assert!((z3.bubble_up_chain.l2_per_side_cost_cny - 148.0).abs() < 1e-6);
        assert!(z3.bubble_up_chain.reconciled);
    }

    #[test]
    fn adr10_moldflow_g1_decision_updates_m02_tco_and_alu_life() {
        let mut model = DfmTcoModel::default();
        model.apply_example_choices();
        assert!((model.compute_bom_ledger().unit_tco_cny - 1680.0).abs() < 1e-6);

        let bom_g1 = model.apply_moldflow_gate_decision("G1").unwrap();
        assert!((bom_g1.groups[0].items[0].piece_cost_per_unit_cny - 54.0).abs() < 1e-6);
        assert_eq!(bom_g1.groups[0].items[0].mold_life_shots, Some(3500));
        assert!((bom_g1.unit_tco_cny - 1666.0).abs() < 1e-6);
        let gates = model.reference_checks();
        assert!(!solid_domain::passed_all_gates(&gates));
        assert!(!gates[4].passed && !gates[5].passed && gates[6].passed);
        assert!(gates[6].detail.contains("G1"));
    }
}
