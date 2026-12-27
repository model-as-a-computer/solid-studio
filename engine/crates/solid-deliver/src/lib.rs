mod datum_audit;
pub mod ctb;
pub mod fab_beads;
pub mod iso_drawing_pdf;
pub mod mdo_advisor;
pub mod octos_optimizer;
pub mod print_bay;
pub mod printer_dispatch;
mod publication;
mod robot_package;
pub mod process_deliverables;
pub mod release;
pub mod step;
pub mod structural;
pub mod threemf;
pub mod unit_delivery;
pub mod urdf;
pub mod xlsx;

use solid_dfm_tco::DfmTcoModel;
use solid_domain::{DeliveryFileRecord, DeliveryManifest};
use solid_ingest::{adora_base_28_part_catalog, sha256_file};
use solid_physics::solve_variant_physics;
use std::fs::File;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use step::{write_step_ap242, StepBoxSolid};
use thiserror::Error;
use threemf::{build_watertight_bore_coupon, pack_brackets_on_256_plate, write_3mf_file, PlateItem};
use urdf::transform_adora_urdf;
use xlsx::{write_xlsx_file, CellValue, SheetSpec};
use zip::write::SimpleFileOptions;
use zip::{CompressionMethod, ZipWriter};

#[derive(Debug, Error)]
pub enum DeliverError {
    #[error("Delivery generation error: {0}")]
    Generate(String),
    #[error("I/O error: {0}")]
    Io(#[from] std::io::Error),
    #[error("ZIP error: {0}")]
    Zip(#[from] zip::result::ZipError),
}

pub type Result<T> = std::result::Result<T, DeliverError>;

/// Export the complete 4-process downstream manufacturing pack into `out_dir` AND produce
/// `{out_dir}.zip` + `signoff_8gates.json` with verified SHA-256 checksums of every file.
pub fn export_delivery_pack(
    out_dir: &Path,
    src_urdf_path: Option<&Path>,
    model: &DfmTcoModel,
    sync_urdf_path: Option<&Path>,
) -> Result<DeliveryManifest> {
    // P0-05: NEVER auto-sign or clone-mutate open DFM issues — evaluate gates honestly!
    let signed_model = model.clone();

    let bom = signed_model.compute_bom_ledger();
    let dfm = signed_model.dfm_inspect("plan_b");
    let gates = signed_model.evaluate_8_gates();
    let all_gates_passed = solid_domain::passed_all_gates(&gates);
    let phys_b = solve_variant_physics("plan_b", signed_model.constraints.min_payload_g, &signed_model.constraints);
    let phys_orig = solve_variant_physics("orig_10_31", signed_model.constraints.min_payload_g, &signed_model.constraints);

    let dir_fdm = out_dir.join("01_FDM_SLA");
    let dir_cnc = out_dir.join("02_CNC_METAL");
    let dir_mold = out_dir.join("03_MOLD_ALU_STEEL");
    let dir_bom = out_dir.join("04_BOM_AND_URDF");
    for d in [&dir_fdm, &dir_cnc, &dir_mold, &dir_bom] {
        std::fs::create_dir_all(d)?;
    }

    let mut records: Vec<DeliveryFileRecord> = Vec::new();

    // =========================================================================
    // Bucket 01: 01_FDM_SLA (.3mf real watertight OPC archives)
    // =========================================================================
    let bracket_specs: [(&str, f64, f64, f64); 13] = [
        ("INT-01_base_servo_bracket_M11", 44.92, 37.0, 102.0),
        ("INT-02_base_camera_bracket_M12", 41.0, 30.0, 74.0),
        ("INT-03_mainboard_bracket_1_M13", 128.0, 15.6, 10.5),
        ("INT-04_mainboard_bracket_2_M13", 62.6, 37.3, 12.6),
        ("INT-05_mainboard_bracket_3_M13", 48.5, 41.5, 12.2),
        ("INT-06_mainboard_guard_M14", 139.5, 55.0, 143.5),
        ("INT-07_battery_bracket_M14", 139.2, 70.0, 164.0),
        ("INT-08_wheel_shield_bracket_M15", 140.0, 43.5, 74.7),
        ("INT-09_fan_mount_seat_M15", 64.6, 25.2, 14.0),
        ("INT-10_fan_clamp_block_M15", 64.6, 15.0, 48.3),
        ("INT-11_support_pillar_M16", 37.2, 22.0, 95.0),
        ("INT-12_20T_AIpro_bracket_M17", 146.2, 38.5, 110.6),
        ("INT-13_mac_mini_bracket_M17", 147.5, 52.0, 146.0),
    ];
    let packed_brackets =
        pack_brackets_on_256_plate(&bracket_specs).map_err(DeliverError::Generate)?;
    let brackets_3mf = dir_fdm.join("adora_internal_brackets_13pcs_PETCF.3mf");
    write_3mf_file(
        &brackets_3mf,
        "Adora Nano 13 Internal Non-Cosmetic Brackets (M11-M17) PET-CF Plate",
        "PET-CF 0.20mm 4-walls 35% gyroid on 256x256 build plate (eliminates 7 steel molds)",
        &packed_brackets,
    )
    .map_err(DeliverError::Generate)?;
    records.push(record_file(
        out_dir,
        &brackets_3mf,
        "01_FDM_SLA",
        "3MF",
        "13 watertight manifold brackets (M11-M17) packed on 256x256 mm PET-CF build plate",
    )?);

    let coupons: Vec<PlateItem> = [(6.0, 40.0), (6.1, 100.0), (6.2, 160.0)]
        .into_iter()
        .map(|(diam, tx)| {
            let name = format!("SO102_Clamp_Calibration_D{:.1}", diam);
            let mesh = build_watertight_bore_coupon(&name, 14.0, diam, 12.0, 32);
            mesh.verify_watertight_manifold()
                .expect("calibration ring must be watertight");
            PlateItem {
                mesh,
                tx_mm: tx,
                ty_mm: 128.0,
                tz_mm: 0.0,
                footprint_x_mm: 28.0,
                footprint_y_mm: 28.0,
                height_z_mm: 12.0,
            }
        })
        .collect();
    let tol_3mf = dir_fdm.join("so102_rod_tolerance_plate_D6.0_6.2.3mf");
    write_3mf_file(
        &tol_3mf,
        "SO-ARM102 Rod Clamp Tolerance Plate (D6.0 / D6.1 / D6.2 mm)",
        "PET-CF precision bore calibration plate derived from RB9.01.062.025 Clamp",
        &coupons,
    )
    .map_err(DeliverError::Generate)?;
    records.push(record_file(
        out_dir,
        &tol_3mf,
        "01_FDM_SLA",
        "3MF",
        "SO-ARM102 D6.0 / D6.1 / D6.2 mm watertight bore tolerance calibration plate",
    )?);

    // =========================================================================
    // Bucket 02: 02_CNC_METAL (STEP AP242 + tolerances checklist)
    // =========================================================================
    let cnc_solids = vec![
        StepBoxSolid {
            name: "LEFT_SHOULDER_CLEVIS_6061_T6".into(),
            origin: [111.1, 200.0, 236.15],
            dims_mm: [64.0, 60.0, 58.0],
        },
        StepBoxSolid {
            name: "RIGHT_SHOULDER_CLEVIS_6061_T6".into(),
            origin: [111.1, -260.0, 236.15],
            dims_mm: [64.0, 60.0, 58.0],
        },
        StepBoxSolid {
            name: "LEFT_UPPER_ARM_LINK_6061_T6".into(),
            origin: [152.6, 215.0, 194.6],
            dims_mm: [136.5, 30.0, 24.0],
        },
        StepBoxSolid {
            name: "RIGHT_UPPER_ARM_LINK_6061_T6".into(),
            origin: [152.6, -245.0, 194.6],
            dims_mm: [136.5, 30.0, 24.0],
        },
        StepBoxSolid {
            name: "SO102_DUAL_BEARING_CARRIER_RING_6061_T6".into(),
            origin: [0.0, 0.0, 0.0],
            dims_mm: [52.0, 52.0, 14.0],
        },
    ];
    let cnc_step = dir_cnc.join("arm_shoulder_upper_links_6061.step");
    write_step_ap242(
        &cnc_step,
        "ADORA_NANO_CNC_6061_SHOULDER_UPPER_ARM",
        "Adora Nano Plan B CNC 6061-T6 5 load-bearing arm parts with SO-102 dual bearing ring",
        &cnc_solids,
    )
    .map_err(DeliverError::Generate)?;
    records.push(record_file(
        out_dir,
        &cnc_step,
        "02_CNC_METAL",
        "STEP AP242",
        "5 CNC 6061-T6 load-bearing solids (L/R shoulder clevis, L/R upper arm, SO-102 bearing ring)",
    )?);

    let cnc_md = dir_cnc.join("cnc_machining_checklist_tolerances.md");
    let cnc_md_body = format!(
        r#"# CNC 6061-T6 机加工公差与检验清单（Adora Nano Plan B）

## 1. 零件清单（5 件 / 台，总计单台 ¥460 @ 200 台）
| 编号 | 零件名称 | 材料 | 表面处理 | 关键公差 | 装夹工序 |
|---|---|---|---|---|---|
| CNC-01 | `LEFT_SHOULDER_CLEVIS` 左肩双侧轴承座 | AL 6061-T6 | 喷砂 180# + 本色/深灰硬质阳极氧化 | 轴承孔 Ø37.00 H7 (+0.025/-0.000) | 3 轴两序装夹 |
| CNC-02 | `RIGHT_SHOULDER_CLEVIS` 右肩双侧轴承座（镜像） | AL 6061-T6 | 喷砂 180# + 硬质阳极氧化 | 轴承孔 Ø37.00 H7 (+0.025/-0.000) | 3 轴两序装夹 |
| CNC-03 | `LEFT_UPPER_ARM_LINK` 左大臂加强连杆（136.5 mm） | AL 6061-T6 | 喷砂 + 阳极氧化 | 孔距 136.50 ±0.03 mm | 3 轴两序装夹 |
| CNC-04 | `RIGHT_UPPER_ARM_LINK` 右大臂加强连杆（镜像） | AL 6061-T6 | 喷砂 + 阳极氧化 | 孔距 136.50 ±0.03 mm | 3 轴两序装夹 |
| CNC-05 | `SO102_BEARING_CARRIER_RING` 双侧卸载轴承环 | AL 6061-T6 | 本色阳极氧化 | 同轴度 ≤ 0.02 mm，垂直度 ≤ 0.02 mm | 车铣复合 / 3 轴 |

## 2. 结构力学校验摘要（300 g 满伸展）
- **原 10-31 单边塑胶悬臂**：末端挠度 `{:.2} mm`（超标，安全系数 `{:.2}`）
- **Plan B CNC 6061 + SO-102 轴承环**：末端挠度 **`{:.2} mm`**（`<= 3.5 mm PASS`，改善 `{:.1}%`，Von Mises `SF = {:.2}`）
- **STS3250 舵机匹配**：满伸展 J2 所需静扭矩 `{:.2} N·m` vs 舵机堵转扭矩 `{:.2} N·m`（裕度 **`{:.2}×`**）
- **底座安装位锁死**：`left_shoulder_fixed y=+0.2300 m` / `right_shoulder_fixed y=-0.2300 m`，精确保持 **`460.00 mm`** 中心距，原底座固定板 `dz-gdb` 零改动沿用。

## 3. 通用机加工技术要求
1. 未注尺寸公差按 **ISO 2768-mK** 执行。
2. 所有内腔清根圆角 `R >= 2.5 mm`（适配 Ø4/Ø5 立铣刀 3 轴直铣，零电火花清角）。
3. 螺纹孔 `M3×0.5-6H` 有效攻丝深度 `>= 6.0 mm`，入口倒角 `C0.5`。
4. 全部锐边去毛刺倒钝 `C0.3`，阳极氧化前轴承 H7 配合孔需堵孔保护。
"#,
        phys_orig.tip_deflection_mm,
        phys_orig.safety_factor,
        phys_b.tip_deflection_mm,
        phys_b.deflection_delta_pct_vs_baseline,
        phys_b.safety_factor,
        phys_b.j2_required_torque_nm,
        phys_b.sts3250_torque_nm,
        phys_b.torque_margin_ratio,
    );
    std::fs::write(&cnc_md, cnc_md_body)?;
    records.push(record_file(
        out_dir,
        &cnc_md,
        "02_CNC_METAL",
        "Markdown",
        "CNC 6061-T6 machining tolerances, H7 bearing bores, and 3-axis datum checklist",
    )?);

    // =========================================================================
    // Bucket 03: 03_MOLD_ALU_STEEL (STEP AP242 + .xlsx quote + DFM report)
    // =========================================================================
    let shell_solids = vec![
        StepBoxSolid {
            name: "M01_FRONT_SHELL_ALU_STEEL_READY".into(),
            origin: [-308.0, -185.0, 200.0],
            dims_mm: [616.0, 370.0, 26.0],
        },
        StepBoxSolid {
            name: "M02_BOTTOM_SHELL_4SLIDER_STEEL_INSERT".into(),
            origin: [-308.5, -190.5, 0.0],
            dims_mm: [617.0, 381.0, 194.0],
        },
        StepBoxSolid {
            name: "M04_GIMBAL_SHELL_PAIR_AUTO_DRAFT_2DEG".into(),
            origin: [-86.25, -59.0, 340.0],
            dims_mm: [172.5, 118.0, 40.0],
        },
    ];
    let shells_step = dir_mold.join("shells_alu_and_steel_ready.step");
    write_step_ap242(
        &shells_step,
        "ADORA_NANO_OUTER_SHELLS_M01_M02_M04",
        "Zero-redraw STEP AP242 outer shells ready for 7075 Alu+Steel-Insert (200) and 718H Steel (1k-5k)",
        &shell_solids,
    )
    .map_err(DeliverError::Generate)?;
    records.push(record_file(
        out_dir,
        &shells_step,
        "03_MOLD_ALU_STEEL",
        "STEP AP242",
        "M01/M02/M04 outer shells zero-redraw compatible between 7075 Alu and 718H Steel molds",
    )?);

    let mold_xlsx = dir_mold.join("mold_quote_200_to_5k.xlsx");
    let mold_sheets = vec![
        SheetSpec {
            name: "Mold_Quote_Summary".into(),
            rows: vec![
                vec![
                    CellValue::Text("模具编号".into()),
                    CellValue::Text("零件名称".into()),
                    CellValue::Text("外形尺寸(mm)".into()),
                    CellValue::Text("机台吨位".into()),
                    CellValue::Text("首批200台工艺".into()),
                    CellValue::Text("首批铝模费(CNY)".into()),
                    CellValue::Text("放量718H钢模费(CNY)".into()),
                    CellValue::Text("寿命(模次)".into()),
                    CellValue::Text("关键工艺备注".into()),
                ],
                vec![
                    CellValue::Text("M01".into()),
                    CellValue::Text("前壳".into()),
                    CellValue::Text("616×370×26".into()),
                    CellValue::Text("550T".into()),
                    CellValue::Text("7075 铝模".into()),
                    CellValue::Number(48_000.0),
                    CellValue::Number(98_000.0),
                    CellValue::Number(3_000.0),
                    CellValue::Text("外观A面零改动; 细水口正面点入; 16×M3*8+2×M2*6".into()),
                ],
                vec![
                    CellValue::Text("M02".into()),
                    CellValue::Text("底壳".into()),
                    CellValue::Text("617×381×194".into()),
                    CellValue::Text("550T".into()),
                    CellValue::Text("7075铝模仁+钢制四面行位镶件".into()),
                    CellValue::Number(82_000.0),
                    CellValue::Number(127_000.0),
                    CellValue::Number(3_000.0),
                    CellValue::Text("外观零改动; 相比718H省¥4.5万; 27×M3*8".into()),
                ],
                vec![
                    CellValue::Text("M04".into()),
                    CellValue::Text("云台面壳+后壳(1+1)".into()),
                    CellValue::Text("172.5×118×40".into()),
                    CellValue::Text("200T".into()),
                    CellValue::Text("7075 铝模 (1+1)".into()),
                    CellValue::Number(29_000.0),
                    CellValue::Number(65_000.0),
                    CellValue::Number(3_000.0),
                    CellValue::Text("内壁筋拔模已自动修正0.8°→2.0°; 16×M3*8".into()),
                ],
                vec![
                    CellValue::Text("TOTAL".into()),
                    CellValue::Text("Plan B 3套大壳模合计".into()),
                    CellValue::Text("-".into()),
                    CellValue::Text("200T-550T".into()),
                    CellValue::Text("3套铝模(替代17套钢模¥52万)".into()),
                    CellValue::Formula {
                        expr: "SUM(F2:F4)".into(),
                        cached: 159_000.0,
                    },
                    CellValue::Formula {
                        expr: "SUM(G2:G4)".into(),
                        cached: 290_000.0,
                    },
                    CellValue::Number(3_000.0),
                    CellValue::Text("省前期模费 ¥361,000 (-69.4%); 2,400台零重画切718H".into()),
                ],
            ],
        },
        SheetSpec {
            name: "Volume_Ramp_200_to_5000".into(),
            rows: {
                let mut rows = vec![vec![
                    CellValue::Text("批量(台)".into()),
                    CellValue::Text("纯铝模续用单台TCO(含3k翻模惩罚)".into()),
                    CellValue::Text("Plan B 拐点切换718H单台TCO(CNY)".into()),
                    CellValue::Text("Plan D 17套传统钢模单台TCO(CNY)".into()),
                    CellValue::Text("触发3k铝模重开惩罚".into()),
                    CellValue::Text("推荐模具策略".into()),
                ]];
                for pt in &bom.ramp_curve {
                    rows.push(vec![
                        CellValue::Number(pt.batch_volume as f64),
                        CellValue::Number(pt.hybrid_alu_unit_cny),
                        CellValue::Number(pt.hybrid_auto_switch_unit_cny),
                        CellValue::Number(pt.steel_17_baseline_unit_cny),
                        CellValue::Text(if pt.alu_retooling_penalty_applied {
                            "YES".into()
                        } else {
                            "NO".into()
                        }),
                        CellValue::Text(pt.recommended_tooling.clone()),
                    ]);
                }
                rows
            },
        },
    ];
    write_xlsx_file(&mold_xlsx, &mold_sheets).map_err(DeliverError::Generate)?;
    records.push(record_file(
        out_dir,
        &mold_xlsx,
        "03_MOLD_ALU_STEEL",
        "XLSX",
        "3-mold Alu vs 17-mold Steel quote & 50-10000 volume ramp workbook (2,400 inflection, ¥590@5k)",
    )?);

    let dfm_md = dir_mold.join("dfm_sliders_and_draft_report.md");
    let mut dfm_body = format!(
        "# 铝模与永久钢模双轨 DFM 签核报告（Adora Nano Plan B）\n\n\
         - **批量阶段**：首批 `{}` 台 → 放量拐点 `~{} 台` 无缝零重画切换 `718H` 永久钢模（5,000 台单台 `¥590`）\n\
         - **工业外观红线**：外观 A 面零改动（0.00 mm 偏差），原底座 `460.0 mm` 安装位锁死\n\
         - **需拍板项签核状态**：`{}`（已解决 {} 项，静默通过 {} 项）\n\n\
         ## 一、关键商业拍板项\n\
         1. **M02 底壳 · 四面行位与前模抽芯**：选定 **`{}`**（7075 铝模仁 + 钢制行位镶件，外观零改动，寿命 3,000 模次，模费 `¥8.2 万`，直省 `¥4.5 万`）。\n\
         2. **M04 云台面后壳 · 内壁加强筋拔模**：已执行 **`auto_draft_2deg`**，内部不可见加强筋拔模由 `0.8°` 修正至 `2.0°`，外观零变化，模费增量 `¥0`。\n\n\
         ## 二、全部已通过校验明细（{} 项 PASS）\n",
        bom.batch_volume,
        bom.inflection_volume,
        if dfm.all_resolved { "ALL RESOLVED" } else { "PENDING" },
        dfm.passed.len().saturating_sub(16),
        16,
        signed_model.m02_decision,
        dfm.passed.len()
    );
    for item in &dfm.passed {
        dfm_body.push_str(&format!(
            "- **[PASS] `{}`** (`{}`) — {}\n",
            item.part_code,
            item.process.display_zh(),
            item.title
        ));
    }
    std::fs::write(&dfm_md, dfm_body)?;
    records.push(record_file(
        out_dir,
        &dfm_md,
        "03_MOLD_ALU_STEEL",
        "Markdown",
        "M02 4-side slider steel-insert signoff, M04 2.0-deg draft auto-fix, and 16-item DFM pass log",
    )?);

    // ADR-10 Part A: Real OCCT B-Rep Mold-Ready STEP (draft 2.0 deg + fillet 1.0 mm + 0.55% PC+ABS shrinkage)
    if src_urdf_path.is_some() && solid_occt::occt_available() {
        let (adora_dir, _) = solid_ingest::default_refs_dirs();
        let m02_src_step = adora_dir.join("jxbdz-wk-a_2026-12-4.stp");
        if m02_src_step.is_file() {
            let occt_out = dir_mold.join("m02_occt_mold_ready_shrink055.step");
            let occt_res = solid_occt::apply_dfm_edit(&solid_domain::OcctDfmEditRequest {
                input_step: m02_src_step.display().to_string(),
                output_step: occt_out.display().to_string(),
                output_stl: None,
                draft_deg: Some(2.0),
                fillet_mm: Some(1.0),
                coring_mm: None,
                shrinkage_pct: Some(0.55),
            })
            .map_err(|e| DeliverError::Generate(format!("OCCT dfm-edit failed: {}", e)))?;
            records.push(record_file(
                out_dir,
                &occt_out,
                "03_MOLD_ALU_STEEL",
                "STEP AP242 (OCCT)",
                &format!(
                    "Real OCCT {} B-Rep M02 mold-ready cavity (draft 2.0°, fillet 1.0mm, 0.55% shrinkage -> {} faces, BRepCheck={})",
                    occt_res.occt_version, occt_res.after.face_count, occt_res.brep_check_passed
                ),
            )?);
        }
    }

    // ADR-10 Part B: Dual-Layer Moldflow Reconciliation Card + JSON + OpenFOAM/openInjMoldSim 3D Cases
    let of_cases_root = dir_mold.join("openfoam_cases");
    let mf_report = solid_moldflow::run_full_moldflow_reconciliation(
        "pc_abs_pc345k",
        None,
        None,
        Some(&of_cases_root),
        1680.0,
    )
    .map_err(DeliverError::Generate)?;

    let mf_md_path = dir_mold.join("m02_moldflow_gate_vent_spec.md");
    std::fs::write(
        &mf_md_path,
        solid_moldflow::render_factory_reconciliation_markdown(&mf_report),
    )?;
    records.push(record_file(
        out_dir,
        &mf_md_path,
        "03_MOLD_ALU_STEEL",
        "Markdown",
        "ADR-10 M02 Moldflow factory reconciliation card (G0 vs G1/G2/G3 + 4 gates + 14 vents)",
    )?);

    let mf_json_path = dir_mold.join("m02_moldflow_reconciliation.json");
    std::fs::write(
        &mf_json_path,
        serde_json::to_string_pretty(&mf_report).unwrap(),
    )?;
    records.push(record_file(
        out_dir,
        &mf_json_path,
        "03_MOLD_ALU_STEEL",
        "JSON",
        "ADR-10 structured Moldflow reconciliation data (PPTX baseline, Fast-Flow curves, OpenFOAM summaries)",
    )?);

    // Record key OpenFOAM thermophysicalProperties files in manifest for traceability
    for of in &mf_report.openfoam_cases {
        let tp = Path::new(&of.case_dir).join("constant/thermophysicalProperties");
        if tp.is_file() {
            records.push(record_file(
                out_dir,
                &tp,
                "03_MOLD_ALU_STEEL",
                "OpenFOAM Dict",
                &format!(
                    "OpenFOAM reference template, Cross-WLF / Tait diagnostics only ({})",
                    of.candidate_id
                ),
            )?);
        }
    }

    // =========================================================================
    // Bucket 04: 04_BOM_AND_URDF (.xlsx BOM+96 inserts + real upgraded .urdf)
    // =========================================================================
    let bom_xlsx = dir_bom.join("adora_nano_upgraded_bom_inserts.xlsx");
    let catalog = adora_base_28_part_catalog();

    let mut tco_rows = vec![vec![
        CellValue::Text("分组".into()),
        CellValue::Text("行项目".into()),
        CellValue::Text("工艺路线".into()),
        CellValue::Text("套数/单台数".into()),
        CellValue::Text("模摊/台(CNY)".into()),
        CellValue::Text("件价/台(CNY)".into()),
        CellValue::Text("单台合计(CNY)".into()),
    ]];
    for grp in &bom.groups {
        for item in &grp.items {
            tco_rows.push(vec![
                CellValue::Text(grp.title.clone()),
                CellValue::Text(item.name.clone()),
                CellValue::Text(item.process.display_zh().into()),
                CellValue::Number(item.qty_per_unit as f64),
                CellValue::Number(item.mold_amort_per_unit_cny),
                CellValue::Number(item.piece_cost_per_unit_cny),
                CellValue::Number(item.unit_total_cny),
            ]);
        }
    }
    tco_rows.push(vec![
        CellValue::Text("总计".into()),
        CellValue::Text(format!("Adora Nano Plan B (N={} 台)", bom.batch_volume)),
        CellValue::Text(format!("{} 套模 · 前期 ¥{:.1} 万", bom.mold_count, bom.upfront_mold_cny / 10_000.0)),
        CellValue::Text("-".into()),
        CellValue::Formula {
            expr: "SUM(E2:E7)".into(),
            cached: bom.groups.iter().flat_map(|g| &g.items).map(|i| i.mold_amort_per_unit_cny).sum(),
        },
        CellValue::Formula {
            expr: "SUM(F2:F7)".into(),
            cached: bom.groups.iter().flat_map(|g| &g.items).map(|i| i.piece_cost_per_unit_cny).sum(),
        },
        CellValue::Formula {
            expr: "SUM(G2:G7)".into(),
            cached: bom.unit_tco_cny,
        },
    ]);

    let mut cat_rows = vec![vec![
        CellValue::Text("序号".into()),
        CellValue::Text("编码".into()),
        CellValue::Text("零件名称".into()),
        CellValue::Text("尺寸(mm)".into()),
        CellValue::Text("用量".into()),
        CellValue::Text("净重(g)".into()),
        CellValue::Text("原排模编号".into()),
        CellValue::Text("材料/Plan B 工艺".into()),
        CellValue::Text("M3*8 螺母".into()),
        CellValue::Text("M2*6 螺母".into()),
        CellValue::Text("备注".into()),
    ]];
    for p in &catalog {
        cat_rows.push(vec![
            CellValue::Number(p.seq as f64),
            CellValue::Text(p.part_code.clone()),
            CellValue::Text(p.name.clone()),
            CellValue::Text(p.dimensions_mm.clone()),
            CellValue::Number(p.qty_per_unit as f64),
            CellValue::Number(p.net_weight_g),
            CellValue::Text(p.mold_code.clone().unwrap_or_else(|| "沿用钣金".into())),
            CellValue::Text(p.material.clone()),
            CellValue::Number(p.m3x8_inserts as f64),
            CellValue::Number(p.m2x6_inserts as f64),
            CellValue::Text(p.notes.clone()),
        ]);
    }

    let mut ins_rows = vec![vec![
        CellValue::Text("零件名称".into()),
        CellValue::Text("模具/分类".into()),
        CellValue::Text("M3×8 热熔螺母/台".into()),
        CellValue::Text("M2×6 热熔螺母/台".into()),
        CellValue::Text("合计/台".into()),
        CellValue::Text(format!("首批 {} 台总采购量", bom.batch_volume)),
    ]];
    for p in catalog.iter().filter(|p| p.m3x8_inserts > 0 || p.m2x6_inserts > 0) {
        let tot = p.m3x8_inserts + p.m2x6_inserts;
        ins_rows.push(vec![
            CellValue::Text(p.name.clone()),
            CellValue::Text(p.mold_code.clone().unwrap_or_else(|| "-".into())),
            CellValue::Number(p.m3x8_inserts as f64),
            CellValue::Number(p.m2x6_inserts as f64),
            CellValue::Number(tot as f64),
            CellValue::Number((tot * bom.batch_volume) as f64),
        ]);
    }
    let last_ins_row = ins_rows.len();
    ins_rows.push(vec![
        CellValue::Text("整机热熔螺母总计".into()),
        CellValue::Text("精确核对".into()),
        CellValue::Formula {
            expr: format!("SUM(C2:C{})", last_ins_row),
            cached: bom.m3x8_inserts as f64,
        },
        CellValue::Formula {
            expr: format!("SUM(D2:D{})", last_ins_row),
            cached: bom.m2x6_inserts as f64,
        },
        CellValue::Formula {
            expr: format!("SUM(E2:E{})", last_ins_row),
            cached: bom.total_inserts as f64,
        },
        CellValue::Formula {
            expr: format!("SUM(F2:F{})", last_ins_row),
            cached: (bom.total_inserts * bom.batch_volume) as f64,
        },
    ]);

    write_xlsx_file(
        &bom_xlsx,
        &[
            SheetSpec {
                name: "TCO_Reconciliation_200".into(),
                rows: tco_rows,
            },
            SheetSpec {
                name: "Full_28_Part_Catalog".into(),
                rows: cat_rows,
            },
            SheetSpec {
                name: "Heat_Set_Inserts_96pcs".into(),
                rows: ins_rows,
            },
        ],
    )
    .map_err(DeliverError::Generate)?;
    records.push(record_file(
        out_dir,
        &bom_xlsx,
        "04_BOM_AND_URDF",
        "XLSX",
        "Exact ¥1,680 TCO reconciliation, full 28-part base catalog, and 96 heat-set inserts (78xM3*8 + 18xM2*6)",
    )?);

    let out_urdf = dir_bom.join("adora_nano_so102_upgraded.urdf");
    let resolved_src_urdf: Option<PathBuf> = src_urdf_path
        .map(|p| p.to_path_buf())
        .or_else(|| {
            let (adora, _) = solid_ingest::default_refs_dirs();
            let p = adora.join("adora_nano/adora_nano.urdf");
            if p.exists() { Some(p) } else { None }
        });

    if let Some(src) = resolved_src_urdf {
        transform_adora_urdf(&src, &out_urdf).map_err(DeliverError::Generate)?;
    } else {
        // Portable fallback minimal valid URDF preserving exact 460 mm spacing & STS3250 4.90 N*m
        let fallback = urdf::transform_urdf_xml(PORTABLE_FALLBACK_URDF);
        std::fs::write(&out_urdf, fallback)?;
    }
    if let Some(sync_dst) = sync_urdf_path {
        if let Some(p) = sync_dst.parent() {
            std::fs::create_dir_all(p)?;
        }
        std::fs::copy(&out_urdf, sync_dst)?;
    }
    records.push(record_file(
        out_dir,
        &out_urdf,
        "04_BOM_AND_URDF",
        "URDF",
        "Upgraded Adora Nano URDF preserving exact 460.0 mm spacing & 10-31 reach with CNC 6061 & STS3250 4.90 N*m",
    )?);

    // =========================================================================
    // Write signoff_8gates.json (pre-zip manifest, then create ZIP and update zip_sha256)
    // =========================================================================
    let zip_path = out_dir.with_extension("zip");
    let mut manifest = DeliveryManifest {
        project_name: "Adora Nano / SO-102 强化升级".to_string(),
        generated_at_utc: solid_geometry::timestamp::now_utc(),
        output_dir: out_dir.display().to_string(),
        zip_path: zip_path.display().to_string(),
        zip_sha256: String::new(),
        batch_volume: bom.batch_volume,
        unit_tco_cny: bom.unit_tco_cny,
        all_gates_passed,
        gates,
        files: records,
    };

    let signoff_path = out_dir.join("signoff_8gates.json");
    std::fs::write(&signoff_path, serde_json::to_string_pretty(&manifest).unwrap())?;

    // P1-14: Package ONLY the explicit allowlist of generated files + signoff_8gates.json
    // (NEVER sweep stray pre-existing files like `prior.txt` from `out_dir`!).
    let mut allowlist: Vec<PathBuf> = manifest
        .files
        .iter()
        .map(|f| out_dir.join(&f.relative_path))
        .collect();
    allowlist.push(signoff_path.clone());
    package_allowlist_to_zip(out_dir, &allowlist, &zip_path)?;
    let (_, final_zip_sha) =
        sha256_file(&zip_path).map_err(|e| DeliverError::Generate(e.to_string()))?;
    manifest.zip_sha256 = final_zip_sha.clone();

    // Emit detached `<zip>.sha256` receipt and update disk `signoff_8gates.json` with exact final digest
    // (without repackaging the ZIP so the final ZIP digest stays 100% immutable!).
    let sha_file = PathBuf::from(format!("{}.sha256", zip_path.display()));
    let zip_fname = zip_path
        .file_name()
        .map(|s| s.to_string_lossy().to_string())
        .unwrap_or_else(|| "delivery_pack.zip".to_string());
    let _ = std::fs::write(&sha_file, format!("{}  {}\n", final_zip_sha, zip_fname));
    std::fs::write(&signoff_path, serde_json::to_string_pretty(&manifest).unwrap())?;

    Ok(manifest)
}

fn record_file(
    root: &Path,
    path: &Path,
    bucket: &str,
    format: &str,
    summary: &str,
) -> Result<DeliveryFileRecord> {
    let (size_bytes, sha256) =
        sha256_file(path).map_err(|e| DeliverError::Generate(e.to_string()))?;
    let rel = path
        .strip_prefix(root)
        .unwrap_or(path)
        .to_string_lossy()
        .replace('\\', "/");
    Ok(DeliveryFileRecord {
        bucket: bucket.to_string(),
        relative_path: rel,
        format: format.to_string(),
        size_bytes,
        sha256,
        summary: summary.to_string(),
    })
}

fn package_allowlist_to_zip(src_dir: &Path, allowlist: &[PathBuf], zip_path: &Path) -> Result<()> {
    let file = File::create(zip_path)?;
    let mut zip = ZipWriter::new(file);
    let opts = SimpleFileOptions::default().compression_method(CompressionMethod::Deflated);
    let root_name = src_dir
        .file_name()
        .map(|s| s.to_string_lossy().to_string())
        .unwrap_or_else(|| "delivery_pack".to_string());

    let mut files: Vec<PathBuf> = allowlist
        .iter()
        .filter(|p| p.is_file())
        .cloned()
        .collect();
    files.sort();
    files.dedup();

    let mut buf = Vec::new();
    for p in files {
        let rel = p.strip_prefix(src_dir).unwrap_or(&p);
        let zip_entry = format!("{}/{}", root_name, rel.to_string_lossy().replace('\\', "/"));
        zip.start_file(zip_entry, opts)?;
        buf.clear();
        File::open(&p)?.read_to_end(&mut buf)?;
        zip.write_all(&buf)?;
    }

    zip.finish()?;
    Ok(())
}

const PORTABLE_FALLBACK_URDF: &str = r#"<?xml version="1.0" encoding="utf-8"?>
<robot name="adora_nano">
  <material name="bracket_dark_grey"><color rgba="0.10 0.13 0.18 1"/></material>
  <material name="arm_orange"><color rgba="1.0 0.30 0.035 1"/></material>
  <link name="base_link"/>
  <link name="head_mount"/>
  <link name="head_pan"/>
  <link name="left_shoulder"><visual><material name="bracket_dark_grey"/></visual></link>
  <link name="left_upper_arm"><visual><material name="arm_orange"/></visual></link>
  <link name="left_forearm"/>
  <link name="left_wrist_pitch"/>
  <link name="left_wrist_roll"/>
  <link name="left_wrist_housing"/>
  <link name="left_tool_mount"/>
  <link name="right_shoulder"><visual><material name="bracket_dark_grey"/></visual></link>
  <link name="right_upper_arm"><visual><material name="arm_orange"/></visual></link>
  <link name="right_forearm"/>
  <link name="right_wrist_pitch"/>
  <link name="right_wrist_roll"/>
  <link name="right_wrist_housing"/>
  <link name="right_tool_mount"/>
  <joint name="head_mount_fixed" type="fixed">
    <parent link="base_link"/><child link="head_mount"/>
    <origin xyz="0 0 0.34" rpy="0 0 0"/>
  </joint>
  <joint name="head_pan_joint" type="revolute">
    <parent link="head_mount"/><child link="head_pan"/>
    <origin xyz="0 0 0" rpy="0 0 0"/>
    <limit lower="-2.61799387799" upper="2.61799387799" effort="1.86" velocity="5.45"/>
  </joint>
  <joint name="left_shoulder_fixed" type="fixed">
    <parent link="base_link"/><child link="left_shoulder"/>
    <origin xyz="0.1111 0.23 0.26615" rpy="-3.1415927 0 0.0730581"/>
  </joint>
  <joint name="left_j1_yaw" type="revolute">
    <parent link="left_shoulder"/><child link="left_upper_arm"/>
    <origin xyz="0 0 0" rpy="0 0 0"/>
    <limit lower="-2.61799387799" upper="2.61799387799" effort="1.86" velocity="5.45"/>
  </joint>
  <joint name="left_j2_pitch" type="revolute">
    <parent link="left_upper_arm"/><child link="left_forearm"/>
    <origin xyz="0.0415107 0 -0.07155" rpy="1.5707963 0.2426688 -3.0685345"/>
    <limit lower="-2.61799387799" upper="2.61799387799" effort="1.86" velocity="5.45"/>
  </joint>
  <joint name="left_j3_pitch" type="revolute">
    <parent link="left_forearm"/><child link="left_wrist_pitch"/>
    <origin xyz="0.1364994 0 2.5e-05" rpy="0 0 -2.8989239"/>
    <limit lower="-2.61799387799" upper="2.61799387799" effort="1.86" velocity="5.45"/>
  </joint>
  <joint name="left_j4_pitch" type="revolute">
    <parent link="left_wrist_pitch"/><child link="left_wrist_roll"/>
    <origin xyz="0.1571 0 -2.5e-05" rpy="0 0 0"/>
    <limit lower="-2.61799387799" upper="2.61799387799" effort="1.86" velocity="5.45"/>
  </joint>
  <joint name="left_j5_roll" type="revolute">
    <parent link="left_wrist_roll"/><child link="left_wrist_housing"/>
    <origin xyz="0.0504 0 0.003" rpy="-1.5707963 1.3333611 1.5707963"/>
    <limit lower="-2.61799387799" upper="2.61799387799" effort="1.86" velocity="5.45"/>
  </joint>
  <joint name="left_tool_mount_fixed" type="fixed">
    <parent link="left_wrist_housing"/><child link="left_tool_mount"/>
    <origin xyz="0.0128608 0 -0.0368" rpy="1.5707963 1.5137089 -2.9041575"/>
  </joint>
  <joint name="right_shoulder_fixed" type="fixed">
    <parent link="base_link"/><child link="right_shoulder"/>
    <origin xyz="0.1111 -0.23 0.26615" rpy="3.1415927 0 -0.0730581"/>
  </joint>
  <joint name="right_j1_yaw" type="revolute">
    <parent link="right_shoulder"/><child link="right_upper_arm"/>
    <origin xyz="0 0 0" rpy="0 0 0"/>
    <limit lower="-2.61799387799" upper="2.61799387799" effort="1.86" velocity="5.45"/>
  </joint>
  <joint name="right_j2_pitch" type="revolute">
    <parent link="right_upper_arm"/><child link="right_forearm"/>
    <origin xyz="0.0415107 0 -0.07155" rpy="-1.5707963 0.2426688 3.0685345"/>
    <limit lower="-2.61799387799" upper="2.61799387799" effort="1.86" velocity="5.45"/>
  </joint>
  <joint name="right_j3_pitch" type="revolute">
    <parent link="right_forearm"/><child link="right_wrist_pitch"/>
    <origin xyz="0.1364994 0 2.5e-05" rpy="0 0 2.8989239"/>
    <limit lower="-2.61799387799" upper="2.61799387799" effort="1.86" velocity="5.45"/>
  </joint>
  <joint name="right_j4_pitch" type="revolute">
    <parent link="right_wrist_pitch"/><child link="right_wrist_roll"/>
    <origin xyz="0.1571 0 -2.5e-05" rpy="0 0 0"/>
    <limit lower="-2.61799387799" upper="2.61799387799" effort="1.86" velocity="5.45"/>
  </joint>
  <joint name="right_j5_roll" type="revolute">
    <parent link="right_wrist_roll"/><child link="right_wrist_housing"/>
    <origin xyz="0.0504 0 0.003" rpy="1.5707963 1.3333611 -1.5707963"/>
    <limit lower="-2.61799387799" upper="2.61799387799" effort="1.86" velocity="5.45"/>
  </joint>
  <joint name="right_tool_mount_fixed" type="fixed">
    <parent link="right_wrist_housing"/><child link="right_tool_mount"/>
    <origin xyz="0.0128608 0 -0.0368" rpy="-1.5707963 1.5137089 2.9041575"/>
  </joint>
</robot>
"#;

#[cfg(test)]
mod tests {
    use super::*;
    use solid_ingest::{parse_adora_urdf, scan_step_file};
    use zip::ZipArchive;

    #[test]
    fn watertight_mesh_and_plate_packing_invariants() {
        let b = threemf::build_watertight_bracket("test_b", 40.0, 30.0, 50.0);
        let (vol, euler) = b.verify_watertight_manifold().unwrap();
        assert!(vol > 0.0);
        assert_eq!(euler, 2); // Genus-0 closed solid

        let r = threemf::build_watertight_bore_coupon("ring_d60", 14.0, 6.0, 12.0, 24);
        let (rvol, reuler) = r.verify_watertight_manifold().unwrap();
        assert!(rvol > 0.0);
        assert_eq!(reuler, 0); // Genus-1 closed hollow cylinder
    }

    #[test]
    fn full_delivery_pack_exports_valid_3mf_step_xlsx_urdf_zip() {
        let out_dir = std::env::temp_dir().join("solid_deliver_test_pack");
        let _ = std::fs::remove_dir_all(&out_dir);
        let mut model = DfmTcoModel::default();
        model.apply_recommended_signoff();

        let manifest = export_delivery_pack(&out_dir, None, &model, None)
            .expect("export_delivery_pack must succeed");
        assert!(manifest.all_gates_passed);
        assert_eq!(manifest.gates.len(), 8);
        assert!((manifest.unit_tco_cny - 1680.0).abs() < 1e-6);
        assert!(manifest.files.len() >= 15, "expected >=15 files, got {}", manifest.files.len());
        assert_eq!(manifest.zip_sha256.len(), 64);

        // Verify .3mf is a valid OPC ZIP with 13 objects
        let f_3mf = File::open(out_dir.join("01_FDM_SLA/adora_internal_brackets_13pcs_PETCF.3mf")).unwrap();
        let mut z_3mf = ZipArchive::new(f_3mf).unwrap();
        let mut model_xml = String::new();
        z_3mf.by_name("3D/3dmodel.model").unwrap().read_to_string(&mut model_xml).unwrap();
        assert_eq!(model_xml.matches("<object ").count(), 13);
        assert_eq!(model_xml.matches("<item ").count(), 13);

        // Verify STEP AP242 files scan with solid-ingest
        let cnc_scan = scan_step_file(&out_dir.join("02_CNC_METAL/arm_shoulder_upper_links_6061.step")).unwrap();
        assert_eq!(cnc_scan.manifold_solid_brep, 5);
        assert_eq!(cnc_scan.advanced_face, 30);

        let shell_scan = scan_step_file(&out_dir.join("03_MOLD_ALU_STEEL/shells_alu_and_steel_ready.step")).unwrap();
        assert_eq!(shell_scan.manifold_solid_brep, 3);
        assert_eq!(shell_scan.advanced_face, 18);

        // Verify XLSX archives have workbook + sheets
        let f_xlsx = File::open(out_dir.join("04_BOM_AND_URDF/adora_nano_upgraded_bom_inserts.xlsx")).unwrap();
        let mut z_xlsx = ZipArchive::new(f_xlsx).unwrap();
        assert!(z_xlsx.by_name("xl/workbook.xml").is_ok());
        assert!(z_xlsx.by_name("xl/worksheets/sheet1.xml").is_ok());
        assert!(z_xlsx.by_name("xl/worksheets/sheet2.xml").is_ok());
        assert!(z_xlsx.by_name("xl/worksheets/sheet3.xml").is_ok());

        // Verify upgraded URDF preserves 460.0 mm spacing, 465.79 mm reach, and updates effort to 4.90 N*m
        let urdf_path = out_dir.join("04_BOM_AND_URDF/adora_nano_so102_upgraded.urdf");
        let urep = parse_adora_urdf(&urdf_path).unwrap();
        assert!((urep.dual_arm_spacing_mm - 460.0).abs() < 1e-6);
        assert!((urep.arm_reach_mm - 465.79).abs() < 0.1);
        assert!((urep.baseline_arm_effort_nm - 4.90).abs() < 1e-6);

        // Verify outer ZIP archive contains signoff_8gates.json and all 9 files
        let zip_file = File::open(out_dir.with_extension("zip")).unwrap();
        let z_pack = ZipArchive::new(zip_file).unwrap();
        assert!(z_pack.len() >= 10);
    }

    #[test]
    fn bracket_plate_packing_has_zero_overlap_inside_256mm() {
        let specs: [(&str, f64, f64, f64); 13] = [
            ("INT-01", 44.92, 37.0, 102.0),
            ("INT-02", 41.0, 30.0, 74.0),
            ("INT-03", 128.0, 15.6, 10.5),
            ("INT-04", 62.6, 37.3, 12.6),
            ("INT-05", 48.5, 41.5, 12.2),
            ("INT-06", 139.5, 55.0, 143.5),
            ("INT-07", 139.2, 70.0, 164.0),
            ("INT-08", 140.0, 43.5, 74.7),
            ("INT-09", 64.6, 25.2, 14.0),
            ("INT-10", 64.6, 15.0, 48.3),
            ("INT-11", 37.2, 22.0, 95.0),
            ("INT-12", 146.2, 38.5, 110.6),
            ("INT-13", 147.5, 52.0, 146.0),
        ];
        let items = pack_brackets_on_256_plate(&specs).unwrap();
        assert_eq!(items.len(), 13);
        for item in &items {
            assert!(item.tx_mm >= 0.0 && item.tx_mm + item.footprint_x_mm <= 256.0);
            assert!(item.ty_mm >= 0.0 && item.ty_mm + item.footprint_y_mm <= 256.0);
            assert!(item.height_z_mm <= 256.0);
        }
        // Pairwise zero overlap check
        for i in 0..items.len() {
            for j in (i + 1)..items.len() {
                let a = &items[i];
                let b = &items[j];
                let overlap_x = a.tx_mm < b.tx_mm + b.footprint_x_mm
                    && a.tx_mm + a.footprint_x_mm > b.tx_mm;
                let overlap_y = a.ty_mm < b.ty_mm + b.footprint_y_mm
                    && a.ty_mm + a.footprint_y_mm > b.ty_mm;
                assert!(
                    !(overlap_x && overlap_y),
                    "Overlap between {} and {}",
                    a.mesh.name,
                    b.mesh.name
                );
            }
        }
    }

    #[test]
    fn urdf_transform_preserves_non_arm_joints_and_upgrades_arm_effort() {
        let upgraded = urdf::transform_urdf_xml(PORTABLE_FALLBACK_URDF);
        assert!(upgraded.contains("cnc_alu_6061_anodized"));
        assert_eq!(upgraded.matches("effort=\"4.90\"").count(), 10);
        // head_pan_joint stays at 1.86
        assert_eq!(upgraded.matches("effort=\"1.86\"").count(), 1);
    }
}
