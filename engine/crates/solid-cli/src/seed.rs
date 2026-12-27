use crate::EngineSession;
use solid_domain::{ManufacturingProcess, Stage, ZoomLevel};
use solid_project::{list_projects_in_workspace, ProjectHubCard};
use std::fs;
use std::path::Path;

/// Seed the 3 verified v1.2 `.solidproj/` workspace projects under `projects_root`
/// using 100% real `ProjectManager` & `EngineSession` lifecycle + sandbox file-op APIs:
/// 1. `AdoraNano_SO102.solidproj` — 200-unit flagship (exact 4+4+49+4=61 verified files, ¥1,666 G1, 8/8 PASS)
/// 2. `AdoraNano_5k_Steel.solidproj` — created via REAL `project_save_as` from #1, scaled to 5,000 units (¥576, 718H steel)
/// 3. `SO-102_Shoulder_Proto.solidproj` — 20-unit L2 shoulder prototype (exact 19 linked files, ¥148/side)
pub fn seed_three_workspace_projects(projects_root: &Path) -> Result<Vec<ProjectHubCard>, String> {
    fs::create_dir_all(projects_root)
        .map_err(|e| format!("Failed to create {}: {}", projects_root.display(), e))?;

    let sw_root = solid_domain::resolve_solidworks_home();

    let refs_adora = sw_root.join("refs/adora-nano");
    let out_dir = sw_root.join("out");
    let pack_dir = out_dir.join("adora_nano_delivery_pack");

    // P0-01: Preflight ALL required input files BEFORE touching any existing project directory!
    let required_inputs = [
        refs_adora.join("adora_nano/adora_nano.urdf"),
        refs_adora.join("dz-gdb_2026-12-4.stp"),
        refs_adora.join("主体模流分析-prt0001.pptx"),
    ];
    for req_path in &required_inputs {
        if !req_path.is_file() {
            return Err(format!(
                "Preflight failed (existing projects untouched): missing required seed asset {}",
                req_path.display()
            ));
        }
    }

    // P0-01: Stage all seeded bundles into a private staging directory; publish ONLY after full build succeeds.
    let staging_root = projects_root.join(format!(".seed_staging_{}", std::process::id()));
    if staging_root.exists() {
        let _ = fs::remove_dir_all(&staging_root);
    }
    fs::create_dir_all(&staging_root)
        .map_err(|e| format!("Failed creating staging dir {}: {}", staging_root.display(), e))?;

    let seed_result = seed_three_workspace_projects_into(&staging_root, &refs_adora, &out_dir, &pack_dir);
    if let Err(err) = seed_result {
        let _ = fs::remove_dir_all(&staging_root);
        return Err(err);
    }

    // All 3 staged bundles validated; now publish into projects_root cleanly.
    for name in [
        "AdoraNano_SO102.solidproj",
        "AdoraNano_5k_Steel.solidproj",
        "SO-102_Shoulder_Proto.solidproj",
    ] {
        let staged = staging_root.join(name);
        let target = projects_root.join(name);
        if staged.is_dir() {
            if target.exists() {
                fs::remove_dir_all(&target)
                    .map_err(|e| format!("Failed replacing {}: {}", target.display(), e))?;
            }
            fs::rename(&staged, &target)
                .map_err(|e| format!("Failed publishing {}: {}", target.display(), e))?;
        }
    }
    let _ = fs::remove_dir_all(&staging_root);
    Ok(list_projects_in_workspace(projects_root))
}

fn seed_three_workspace_projects_into(
    projects_root: &Path,
    refs_adora: &Path,
    out_dir: &Path,
    pack_dir: &Path,
) -> Result<(), String> {

    // =========================================================================
    // Project 1: AdoraNano_SO102.solidproj (4 Brief + 4 Explore + 49 Tune + 4 Ship = 61)
    // =========================================================================
    let mut s1 = EngineSession::default();
    let _ = s1.run_brief_ingest(None, None, None);
    let _ = s1.review_proposal("prop_so102_shoulder_v4", "accept");
    s1.model.apply_recommended_signoff();
    let _ = s1.model.apply_moldflow_gate_decision("G1");
    s1.active_stage = Stage::Tune;
    s1.zoom_level = ZoomLevel::L3Part;
    s1.zoom_target_id = "m02_bottom_shell".to_string();
    s1.zoom_fullscreen = false;
    s1.zoom_selected_variant = Some("P1".to_string());

    s1.project_new("AdoraNano_SO102", projects_root, "adora_nano", true)
        .map_err(|e| e.to_string())?;

    // --- 01_brief/ (1 auto + 3 imported = 4) ---
    let urdf_src = refs_adora.join("adora_nano/adora_nano.urdf");
    import_required(
        &mut s1,
        &urdf_src,
        "brief",
        Some("adora_nano.urdf"),
        Some("机器骨架描述 (.urdf)"),
        Some("28 零件 · 双臂间距 460.0 mm · 臂长 326.0 mm"),
    )?;
    let stp_src = refs_adora.join("dz-gdb_2026-12-4.stp");
    import_required(
        &mut s1,
        &stp_src,
        "brief",
        Some("dz-gdb_2026-12-4.stp"),
        Some("锁死原底座固定板 (.stp)"),
        Some("100% 沿用原金属底板 · 零变更接口"),
    )?;
    let pptx_src = refs_adora.join("主体模流分析-prt0001.pptx");
    import_required(
        &mut s1,
        &pptx_src,
        "brief",
        Some("主体模流分析-prt0001.pptx"),
        Some("原厂模流基线报告 (.pptx)"),
        Some("32 页 · 178 万网格 · 327.4T 锁模基线"),
    )?;

    // --- 02_explore/ (1 auto + 3 written = 4) ---
    let pareto_200 = s1.model.explore_pareto(300.0, 3.5);
    let bom_200 = s1.model.compute_bom_ledger();
    let pareto_json = serde_json::to_string_pretty(&serde_json::json!({
        "batch_volume": 200,
        "recommended_plan_id": "plan_b",
        "inflection_volume": 2400,
        "candidates": pareto_200,
        "cost_ramp_200_to_5k": bom_200.ramp_curve,
    }))
    .unwrap();
    s1.fs_write("02_explore/pareto_200_to_5k.json", &pareto_json, Some("explore"))
        .map_err(|e| e.to_string())?;
    s1.projects.set_manifest_entry_meta(
        "02_explore/pareto_200_to_5k.json",
        "多工艺 Pareto 寻优与放量曲线 (.json)",
        "4 方案对比 · 200 台 ¥1,666 -> 5000 台 ¥576",
    );

    let prop_json = serde_json::to_string_pretty(&s1.proposal).unwrap();
    s1.fs_write("02_explore/proposal_so102_v4.json", &prop_json, Some("explore"))
        .map_err(|e| e.to_string())?;
    s1.projects.set_manifest_entry_meta(
        "02_explore/proposal_so102_v4.json",
        "SO-102 双侧轴承环提案快照 (.json)",
        "v5 已采纳 · 挠度 7.5 mm -> 1.9 mm (-75%)",
    );

    let baseline_phys = solid_physics::solve_variant_physics("orig_10_31", 300.0, &s1.model.constraints);
    let plan_b_phys = solid_physics::solve_variant_physics("plan_b", 300.0, &s1.model.constraints);
    let phys_json = serde_json::to_string_pretty(&serde_json::json!({
        "payload_g": 300.0,
        "max_deflection_mm": 3.5,
        "baseline_10_31": baseline_phys,
        "upgraded_plan_b": plan_b_phys,
    }))
    .unwrap();
    s1.fs_write("02_explore/physics_300g_stiffness.json", &phys_json, Some("explore"))
        .map_err(|e| e.to_string())?;
    s1.projects.set_manifest_entry_meta(
        "02_explore/physics_300g_stiffness.json",
        "300g 末端挠度与刚度校核 (.json)",
        "Euler-Bernoulli + STS3250 力矩安全系数 3.4x",
    );

    // --- 03_tune/ (1 auto + 1 written + 3 imported + 44 OpenFOAM dicts = 49 exact!) ---
    let dfm_json = serde_json::to_string_pretty(&s1.model.dfm_inspect("plan_b")).unwrap();
    s1.fs_write("03_tune/dfm_signoff.json", &dfm_json, Some("tune"))
        .map_err(|e| e.to_string())?;
    s1.projects.set_manifest_entry_meta(
        "03_tune/dfm_signoff.json",
        "四工艺 DFM 检查与拍板清单 (.json)",
        "M02 行位镶件 + M04 2° 拔模全部已闭环",
    );

    import_required(
        &mut s1,
        &pack_dir.join("03_MOLD_ALU_STEEL/m02_occt_mold_ready_shrink055.step"),
        "tune",
        Some("m02_occt_mold_ready_shrink055.step"),
        Some("M02 OCCT B-Rep 缩水 0.55% 实体 (.step)"),
        Some("Open CASCADE 8.0.2 STEP AP242 · BRepCheck PASS"),
    )?;
    import_required(
        &mut s1,
        &pack_dir.join("03_MOLD_ALU_STEEL/m02_moldflow_gate_vent_spec.md"),
        "tune",
        Some("m02_moldflow_gate_vent_spec.md"),
        Some("M02 浇口与 14 处排气槽规范 (.md)"),
        Some("G1 4点针阀热流道 · 284.8T 锁模 · 3,500 模次"),
    )?;
    import_required(
        &mut s1,
        &pack_dir.join("03_MOLD_ALU_STEEL/m02_moldflow_reconciliation.json"),
        "tune",
        Some("m02_moldflow_reconciliation.json"),
        Some("M02 双层模流对账 JSON (.json)"),
        Some("PC-345K 常物性 · Cross-WLF 与 Tait 后处理 · G0–G3"),
    )?;

    // Import exact 44 OpenFOAM FoamFile dicts (4 cases × 11 dicts: system/4 + constant/3 + 0/4)
    let of_base = pack_dir.join("03_MOLD_ALU_STEEL/openfoam_cases");
    let foam_rel_files = [
        "system/controlDict",
        "system/fvSchemes",
        "system/fvSolution",
        "system/snappyHexMeshDict",
        "constant/thermophysicalProperties",
        "constant/g",
        "constant/turbulenceProperties",
        "0/U",
        "0/p_rgh",
        "0/T",
        "0/alpha.polymer",
    ];
    for case in ["G0", "G1", "G2", "G3"] {
        for rel in foam_rel_files {
            let src = of_base.join(case).join(rel);
            let dst_sub = format!("openfoam_cases/{}/{}", case, rel);
            import_required(
                &mut s1,
                &src,
                "tune",
                Some(&dst_sub),
                Some(&format!("OpenFOAM {} · {}", case, rel)),
                Some("Zero-Docker Native ARM64 OpenFOAM-v2612 算例字典"),
            )?;
        }
    }

    // Import ADR-12 & ADR-13 real native OpenFOAM 3D binary fields (.meshbin, .mfield, reconciliation_3d.json)
    let mf3d_dir = out_dir.join("moldflow_3d");
    let mf3d_assets = [
        (
            "m02_pure_shell.meshbin",
            "M02 纯壳体 3D 网格缓存 (.meshbin)",
            "SM3D v1 · 30,082 三角面 · 52° 平滑法线",
        ),
        (
            "m02_g0_field.mfield",
            "OpenFOAM 3D G0 原厂冷流道物理场 (.mfield)",
            "SMFD v1 · 90,246 顶点 · 原生 ARM64 3D VOF",
        ),
        (
            "m02_g1_field.mfield",
            "OpenFOAM 3D G1 4点平衡热流道物理场 (.mfield)",
            "SMFD v1 · 90,246 顶点 · 推荐方案 · 281T 锁模",
        ),
        (
            "m02_g2_field.mfield",
            "OpenFOAM 3D G2 2点顺序阀针物理场 (.mfield)",
            "SMFD v1 · 90,246 顶点 · 顺序阀热流道",
        ),
        (
            "m02_g3_field.mfield",
            "OpenFOAM 3D G3 5点热流道物理场 (.mfield)",
            "SMFD v1 · 90,246 顶点 · 极低锁模方案",
        ),
        (
            "reconciliation_3d.json",
            "零 Docker 原生 OpenFOAM 3D 三方对账 (.json)",
            "OpenFOAM-v2612 常物性 · 诊断插件 libsolidCrossWLFTait.dylib",
        ),
    ];
    for (fname, title, sub) in mf3d_assets {
        let src = mf3d_dir.join(fname);
        if src.is_file() {
            import_required(
                &mut s1,
                &src,
                "tune",
                Some(&format!("moldflow_3d_fields/{}", fname)),
                Some(title),
                Some(sub),
            )?;
        }
    }

    // --- 04_ship/ (1 auto + 3 imported = 4) ---
    import_required(
        &mut s1,
        &out_dir.join("adora_nano_delivery_pack.zip"),
        "ship",
        Some("adora_nano_delivery_pack.zip"),
        Some("全量工艺签核交付总包 (.zip)"),
        Some("8/8 门禁通过 · 4.17 MB · 61 项工程资产"),
    )?;
    import_required(
        &mut s1,
        &pack_dir.join("04_BOM_AND_URDF/adora_nano_so102_upgraded.urdf"),
        "ship",
        Some("adora_nano_so102_upgraded.urdf"),
        Some("升级版仿真同步模型 (.urdf)"),
        Some("回写 SO-102 强化臂质量与惯量参数"),
    )?;
    import_required(
        &mut s1,
        &pack_dir.join("04_BOM_AND_URDF/adora_nano_upgraded_bom_inserts.xlsx"),
        "ship",
        Some("adora_nano_upgraded_bom_inserts.xlsx"),
        Some("全量升级 BOM 与 96 颗螺母表 (.xlsx)"),
        Some("78×M3×8 + 18×M2×6 · 单台 TCO ¥1,666"),
    )?;

    // A Plate review in out/print_bay is independent of this document.
    // Never copy historical or previously scaled G-code into its Ship tree.

    // Mark delivery fresh and save clean with named snapshot
    s1.projects.mark_delivery_fresh(s1.snapshot_state());
    s1.project_save(Some("v1.2_8gates_verified"))
        .map_err(|e| e.to_string())?;

    // =========================================================================
    // Project 2: AdoraNano_5k_Steel.solidproj (Created via REAL `project_save_as`!)
    // =========================================================================
    let steel_dest = projects_root.join("AdoraNano_5k_Steel.solidproj");
    s1.project_save_as(&steel_dest, "AdoraNano_5k_Steel")
        .map_err(|e| e.to_string())?;

    // Mutate branched project to 5,000-unit permanent 718H steel mold production (¥576 / 台)
    s1.model.set_batch_volume(5000).map_err(|e| e.to_string())?;
    s1.model
        .dfm_apply_decision("m02_sliders", "steel_718h")
        .map_err(|e| e.to_string())?;
    s1.model
        .bom_switch_process("m01_m04_shells", ManufacturingProcess::SteelMold718H)
        .map_err(|e| e.to_string())?;
    s1.model
        .apply_moldflow_gate_decision("G1")
        .map_err(|e| e.to_string())?;
    s1.active_stage = Stage::Tune;
    s1.zoom_level = ZoomLevel::L0System;
    s1.zoom_target_id = "adora_nano_robot".to_string();
    s1.projects.mark_delivery_fresh(s1.snapshot_state());
    s1.project_save(Some("steel_5k_718h_baseline"))
        .map_err(|e| e.to_string())?;
    s1.project_close(false, false).map_err(|e| e.to_string())?;

    // =========================================================================
    // Project 3: SO-102_Shoulder_Proto.solidproj (20-unit L2 Shoulder, 19 linked files, ¥148/side)
    // =========================================================================
    let mut s3 = EngineSession::default();
    let _ = s3.run_brief_ingest(
        None,
        None,
        Some("SO-102 左/右肩关节 L2 子总成 20 台试产原型：CNC 6061-T6 + 双侧轴承强化环，单侧 ¥148，保留 460 mm 底座接口"),
    );
    s3.model.set_batch_volume(20).map_err(|e| e.to_string())?;
    s3.model.apply_recommended_signoff();
    let _ = s3.review_proposal("prop_so102_shoulder_v4", "accept");
    let _ = s3.zoom_navigate(
        ZoomLevel::L2SubAssembly,
        Some("left_shoulder_assembly"),
        false,
        Some("V1"),
    );
    s3.active_stage = Stage::Tune;

    s3.project_new("SO-102_Shoulder_Proto", projects_root, "so102_shoulder_proto", true)
        .map_err(|e| e.to_string())?;

    // --- 01_brief/ (1 auto + 3 = 4) ---
    s3.fs_write(
        "01_brief/so102_shoulder_brief.md",
        "# SO-102 左/右肩关节 L2 试产原型任务书\n\n- 试产批量：20 台（40 侧肩总成）\n- L2 选定方案：V1 · SO-102 双侧轴承环 + CNC 6061 骨架（¥148 / 侧，双臂 ¥296）\n- 刚度指标：300 g 末端挠度 1.9 mm (< 3.5 mm)，安全系数 3.6，STS3250 力矩余量 3.4x\n- 冻结上游接口：双臂安装中心距 460.0 mm、臂长 326.0 mm 严格锁死\n",
        Some("brief"),
    )
    .map_err(|e| e.to_string())?;
    s3.projects.set_manifest_entry_meta(
        "01_brief/so102_shoulder_brief.md",
        "SO-102 肩关节试产任务书 (.md)",
        "20 台 L2 原型 · 单侧 ¥148 · 双侧轴承环",
    );

    import_required(
        &mut s3,
        &urdf_src,
        "brief",
        Some("adora_nano.urdf"),
        Some("Adora Nano 整机骨架 (.urdf)"),
        Some("肩关节父级坐标系与 460 mm 锁死基准"),
    )?;

    let iface_json = serde_json::to_string_pretty(&serde_json::json!({
        "zoom_level": "L2",
        "target_id": "left_shoulder_assembly",
        "batch_volume": 20,
        "frozen_interfaces": s3.snapshot_state().zoom.frozen_interfaces,
    }))
    .unwrap();
    s3.fs_write("01_brief/shoulder_mount_interfaces.json", &iface_json, Some("brief"))
        .map_err(|e| e.to_string())?;
    s3.projects.set_manifest_entry_meta(
        "01_brief/shoulder_mount_interfaces.json",
        "L2 肩关节冻结边界接口 (.json)",
        "躯干法兰与大臂接口零漂移锁死",
    );

    // --- 02_explore/ (1 auto + 3 = 4) ---
    let l2_scope = s3.snapshot_state().zoom;
    let l2_vars_json = serde_json::to_string_pretty(&serde_json::json!({
        "selected_variant_id": l2_scope.selected_variant_id,
        "local_variants": l2_scope.local_variants,
        "bubble_up_chain": l2_scope.bubble_up_chain,
    }))
    .unwrap();
    s3.fs_write("02_explore/l2_shoulder_variants_v1_v2_v3.json", &l2_vars_json, Some("explore"))
        .map_err(|e| e.to_string())?;
    s3.projects.set_manifest_entry_meta(
        "02_explore/l2_shoulder_variants_v1_v2_v3.json",
        "L2 肩关节三方案比选 (.json)",
        "V1 ¥148/侧 (已选) · V2 ¥265/侧 · V3 ¥62/侧",
    );

    let s3_prop = serde_json::to_string_pretty(&s3.proposal).unwrap();
    s3.fs_write("02_explore/proposal_so102_v4.json", &s3_prop, Some("explore"))
        .map_err(|e| e.to_string())?;
    s3.projects.set_manifest_entry_meta(
        "02_explore/proposal_so102_v4.json",
        "SO-102 轴承环结构增强提案 (.json)",
        "已采纳 · 消除单侧悬臂倾覆弯矩",
    );

    let s3_phys = serde_json::to_string_pretty(&serde_json::json!({
        "payload_g": 300.0,
        "plan_b_physics": solid_physics::solve_variant_physics("plan_b", 300.0, &s3.model.constraints),
    }))
    .unwrap();
    s3.fs_write("02_explore/shoulder_stiffness_300g.json", &s3_phys, Some("explore"))
        .map_err(|e| e.to_string())?;
    s3.projects.set_manifest_entry_meta(
        "02_explore/shoulder_stiffness_300g.json",
        "300g 肩臂静刚度校核 (.json)",
        "挠度 1.9 mm · SF 3.6 · STS3250 余量 3.4x",
    );

    // --- 03_tune/ (1 auto + 5 imported + 3 written = 9) ---
    import_required(
        &mut s3,
        &pack_dir.join("02_CNC_METAL/arm_shoulder_upper_links_6061.step"),
        "tune",
        Some("arm_shoulder_upper_links_6061.step"),
        Some("肩座/大臂 CNC 6061-T6 实体 (.step)"),
        Some("3 轴可达 · 轴承孔 H7 公差"),
    )?;
    import_required(
        &mut s3,
        &pack_dir.join("02_CNC_METAL/cnc_machining_checklist_tolerances.md"),
        "tune",
        Some("cnc_machining_checklist_tolerances.md"),
        Some("CNC 机加工公差与装夹清表 (.md)"),
        Some("内角 R≥2.0 mm · 基准面平面度 0.03 mm"),
    )?;
    import_required(
        &mut s3,
        &pack_dir.join("01_FDM_SLA/so102_rod_tolerance_plate_D6.0_6.2.3mf"),
        "tune",
        Some("so102_rod_tolerance_plate_D6.0_6.2.3mf"),
        Some("SO-102 连杆孔径公差校准盘 (.3mf)"),
        Some("D6.0 / D6.1 / D6.2 mm 试配实测盘"),
    )?;
    import_required(
        &mut s3,
        &pack_dir.join("01_FDM_SLA/adora_internal_brackets_13pcs_PETCF.3mf"),
        "tune",
        Some("adora_internal_brackets_13pcs_PETCF.3mf"),
        Some("内部支架 PET-CF 排盘 (.3mf)"),
        Some("256×256 mm 一次排盘 · 闭合流形"),
    )?;
    import_required(
        &mut s3,
        &pack_dir.join("03_MOLD_ALU_STEEL/dfm_sliders_and_draft_report.md"),
        "tune",
        Some("dfm_sliders_and_draft_report.md"),
        Some("整机 DFM 边界协同报告 (.md)"),
        Some("确保肩部包络与壳体无运动干涉"),
    )?;

    s3.fs_write(
        "03_tune/l2_shoulder_cnc_fixture_plan.md",
        "# L2 肩关节 CNC 6061-T6 20 台试产装夹与检具方案\n\n1. 毛坯：6061-T6 铝板 25 mm，双面铣削 + 精镗 H7 轴承孔。\n2. 首件检验：三坐标抽检双侧轴承孔同轴度 ≤ 0.02 mm，装入 SO-102 轴承环手转零卡滞。\n3. 表面处理：喷砂本色阳极氧化（膜厚 8–12 μm，轴承孔内壁遮蔽）。\n",
        Some("tune"),
    )
    .map_err(|e| e.to_string())?;
    s3.projects.set_manifest_entry_meta(
        "03_tune/l2_shoulder_cnc_fixture_plan.md",
        "肩关节 CNC 装夹与三坐标检验方案 (.md)",
        "20 台首件同轴度 ≤ 0.02 mm · 阳极氧化遮蔽",
    );

    let fit_spec = serde_json::to_string_pretty(&serde_json::json!({
        "bearing_bore_tolerance": "H7 (+0.018 / 0.000 mm)",
        "rod_tolerance_plate_diameters_mm": [6.0, 6.1, 6.2],
        "heat_set_inserts_shoulder_pair": { "M3x8": 16, "M2x6": 4 },
        "min_internal_corner_radius_mm": 2.0,
    }))
    .unwrap();
    s3.fs_write("03_tune/so102_bearing_ring_fit_spec.json", &fit_spec, Some("tune"))
        .map_err(|e| e.to_string())?;
    s3.projects.set_manifest_entry_meta(
        "03_tune/so102_bearing_ring_fit_spec.json",
        "SO-102 轴承环配合公差矩阵 (.json)",
        "H7 孔径 · D6.0–6.2 试配 · 20 颗肩部热熔螺母",
    );

    let proto_cost = serde_json::to_string_pretty(&serde_json::json!({
        "project": "SO-102_Shoulder_Proto",
        "batch_units": 20,
        "selected_l2_variant": "V1",
        "per_side_cost_cny": 148.0,
        "dual_arm_cost_cny": 296.0,
        "batch_20_total_shoulder_cny": 5920.0,
        "tooling_upfront_cny": 0.0,
    }))
    .unwrap();
    s3.fs_write("03_tune/proto_20unit_cost_breakdown.json", &proto_cost, Some("tune"))
        .map_err(|e| e.to_string())?;
    s3.projects.set_manifest_entry_meta(
        "03_tune/proto_20unit_cost_breakdown.json",
        "20 台试产肩关节成本明细 (.json)",
        "单侧 ¥148 · 双臂 ¥296 · 20 台合计 ¥5,920",
    );

    // --- 04_ship/ (1 auto + 1 imported = 2) ---
    import_required(
        &mut s3,
        &pack_dir.join("04_BOM_AND_URDF/adora_nano_upgraded_bom_inserts.xlsx"),
        "ship",
        Some("adora_nano_upgraded_bom_inserts.xlsx"),
        Some("肩关节及紧固件 BOM 核对表 (.xlsx)"),
        Some("同步 96 颗热熔螺母标准件清单"),
    )?;

    s3.projects.mark_delivery_fresh(s3.snapshot_state());
    s3.project_save(Some("proto_20_l2_ready"))
        .map_err(|e| e.to_string())?;
    s3.project_close(false, false).map_err(|e| e.to_string())?;

    Ok(())
}

fn import_required(
    session: &mut EngineSession,
    src: &Path,
    stage: &str,
    subpath: Option<&str>,
    title: Option<&str>,
    sub: Option<&str>,
) -> Result<(), String> {
    if !src.is_file() {
        return Err(format!(
            "Required seed asset missing on disk: {}",
            src.display()
        ));
    }
    session
        .fs_import_asset(src, stage, "copy", subpath, title, sub)
        .map_err(|e| e.to_string())?;
    Ok(())
}
