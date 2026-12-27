//! Schema migration and legacy Studio metadata.
use super::*;

pub const DEFAULT_TEMPLATE: &str = "blank";

/// Only these explicit examples select the old dual-arm design. A missing,
/// future or third-party template on an existing file must never select it.
pub fn is_reference_template(name: &str) -> bool {
    matches!(
        canonical_template(name),
        Ok("adora_nano" | "so102_shoulder_proto")
    )
}

pub fn canonical_template(name: &str) -> Result<&'static str> {
    match name.trim().to_ascii_lowercase().as_str() {
        "" | "blank" | "empty" | "universal" | "v3" => Ok(DEFAULT_TEMPLATE),
        "adora_nano" => Ok("adora_nano"),
        "so102_shoulder_proto" => Ok("so102_shoulder_proto"),
        _ => Err(ProjectError::InvalidProject(
            "Unknown project template. Choose blank, adora_nano or so102_shoulder_proto.".into(),
        )),
    }
}

/// Empty, product-neutral compatibility view for clients that predate
/// workspace revisions. No robot brief, forces or gates have been assessed.
pub fn blank_studio_state(project_name: &str) -> StudioState {
    StudioState {
        active_stage: Stage::Brief,
        viewport_mode: solid_domain::ViewportMode::Model,
        batch_volume: 200,
        selected_plan_id: String::new(),
        brief: solid_domain::DesignBrief::blank(project_name),
        zones: Vec::new(),
        zoom: solid_domain::ZoomScopeState {
            current_level: ZoomLevel::L0System,
            target_id: project_name.to_string(),
            target_label: project_name.to_string(),
            fullscreen: false,
            ghost_opacity: 0.15,
            breadcrumbs: Vec::new(),
            frozen_interfaces: Vec::new(),
            local_variants: Vec::new(),
            selected_variant_id: String::new(),
            bubble_up_chain: solid_domain::BubbleUpLedger {
                l3_part_name: String::new(),
                l3_part_cost_cny: 0.0,
                l2_subassembly_name: String::new(),
                l2_per_side_cost_cny: 0.0,
                l2_dual_arm_cost_cny: 0.0,
                l1_module_name: String::new(),
                l1_module_cost_cny: 0.0,
                l0_whole_robot_tco_cny: 0.0,
                delta_vs_baseline_plan_b_cny: 0.0,
                symmetric_dual_arm: false,
                reconciled: false,
            },
        },
        baseline_physics: solid_domain::PhysicsResult {
            plan_id: "blank".into(),
            payload_g: 0.0,
            arm_reach_mm: 0.0,
            tip_deflection_mm: 0.0,
            deflection_delta_pct_vs_baseline: 0.0,
            deflection_pass: false,
            max_von_mises_mpa: 0.0,
            material_yield_mpa: 0.0,
            safety_factor: 0.0,
            j2_required_torque_nm: 0.0,
            sts3250_torque_nm: 0.0,
            torque_margin_ratio: 0.0,
            gimbal_clearance_deg: 0.0,
            gimbal_clearance_mm: 0.0,
            gimbal_clear: false,
            segment_deflections_mm: Vec::new(),
            fracture_risk: "unassessed".into(),
        },
        candidates: Vec::new(),
        active_proposal: solid_domain::ProposalSnapshot {
            proposal_id: String::new(),
            version: 0,
            title: String::new(),
            status: solid_domain::ProposalStatus::Pending,
            ghost_enabled: false,
            temp_tab_active: false,
            camera_follow_anchor: String::new(),
            deltas: Vec::new(),
        },
        dfm: solid_domain::DfmInspectionReport {
            plan_id: String::new(),
            batch_volume: 200,
            action_required: Vec::new(),
            passed: Vec::new(),
            all_resolved: false,
        },
        bom: solid_domain::BomLedger {
            batch_volume: 200,
            groups: Vec::new(),
            unit_tco_cny: 0.0,
            baseline_steel_unit_tco_cny: 0.0,
            unit_savings_pct: 0.0,
            mold_count: 0,
            upfront_mold_cny: 0.0,
            baseline_steel_mold_count: 0,
            baseline_steel_upfront_cny: 0.0,
            upfront_savings_cny: 0.0,
            upfront_savings_pct: 0.0,
            m3x8_inserts: 0,
            m2x6_inserts: 0,
            total_inserts: 0,
            inflection_volume: 0,
            ramp_curve: Vec::new(),
        },
        gates: Vec::new(),
        last_delivery: None,
    }
}

/// Read schema 1.2, 2.4 and 3.0 records without dropping additional fields.
pub(super) fn parse_and_migrate_manifest(
    raw: &str,
    project_path: &Path,
) -> Result<ProjectManifest> {
    if let Ok(m) = serde_json::from_str::<ProjectManifest>(raw) {
        return workspace::with_revision(m);
    }
    let mut val: serde_json::Value = serde_json::from_str(raw)
        .map_err(|e| ProjectError::InvalidProject(format!("Corrupt project.json: {}", e)))?;
    let obj = val.as_object_mut().ok_or_else(|| {
        ProjectError::InvalidProject("project.json root must be a JSON object".into())
    })?;

    let folder_stem = project_path
        .file_stem()
        .map(|s| s.to_string_lossy().to_string())
        .unwrap_or_else(|| "MigratedProject".to_string());
    let ts = now_utc_iso();

    if !obj.contains_key("schema_version") {
        obj.insert("schema_version".into(), serde_json::json!(SCHEMA_VERSION));
    }
    if !obj.contains_key("project_id") {
        obj.insert(
            "project_id".into(),
            serde_json::json!(fresh_project_id(&sanitize_project_stem(&folder_stem))),
        );
    }
    if !obj.contains_key("name") {
        let inferred = obj
            .get("project_name")
            .or_else(|| obj.get("title"))
            .and_then(|v| v.as_str())
            .map(|s| s.to_string())
            .unwrap_or_else(|| folder_stem.clone());
        obj.insert("name".into(), serde_json::json!(inferred));
    }
    if !obj.contains_key("template") {
        obj.insert("template".into(), serde_json::json!("blank"));
    }
    if !obj.contains_key("created_at_utc") {
        obj.insert("created_at_utc".into(), serde_json::json!(ts));
    }
    if !obj.contains_key("updated_at_utc") {
        obj.insert("updated_at_utc".into(), serde_json::json!(ts));
    }
    if !obj.contains_key("active_stage") {
        obj.insert("active_stage".into(), serde_json::json!("brief"));
    }
    if !obj.contains_key("zoom_level") {
        obj.insert("zoom_level".into(), serde_json::json!("l0_system"));
    }
    if !obj.contains_key("zoom_target_id") {
        obj.insert("zoom_target_id".into(), serde_json::json!(folder_stem));
    }
    if !obj.contains_key("fullscreen") {
        obj.insert("fullscreen".into(), serde_json::json!(false));
    }
    if !obj.contains_key("dirty") {
        obj.insert("dirty".into(), serde_json::json!(false));
    }
    if !obj.contains_key("delivery_stale") {
        obj.insert("delivery_stale".into(), serde_json::json!(true));
    }
    if !obj.contains_key("unsaved_summary") {
        obj.insert("unsaved_summary".into(), serde_json::json!([]));
    }
    if !obj.contains_key("manifest_entries") {
        obj.insert("manifest_entries".into(), serde_json::json!([]));
    }
    if !obj.contains_key("studio_state") {
        let default_state = blank_studio_state(&folder_stem);
        obj.insert(
            "studio_state".into(),
            serde_json::to_value(default_state).map_err(|e| ProjectError::Io(e.to_string()))?,
        );
    }

    serde_json::from_value::<ProjectManifest>(val)
        .map_err(|e| {
            ProjectError::InvalidProject(format!("Corrupt project.json after migration: {}", e))
        })
        .and_then(workspace::with_revision)
}

pub(super) fn build_ui_compat_map(
    root: &Path,
    manifest: &ProjectManifest,
    new_snap: Option<&(String, String)>,
) -> serde_json::Map<String, serde_json::Value> {
    let dir_name = root
        .file_name()
        .map(|s| s.to_string_lossy().to_string())
        .unwrap_or_else(|| format!("{}.solidproj", sanitize_project_stem(&manifest.name)));
    let counts = count_manifest_stages(&manifest.manifest_entries);
    let batch = manifest.studio_state.batch_volume;
    let tco = manifest.studio_state.bom.unit_tco_cny.round() as u64;
    let st = &manifest.studio_state;
    let all_gates = st.has_current_delivery() && !manifest.delivery_stale;
    let is_blank_tmpl = !is_reference_template(&manifest.template)
        || manifest.assembly_graph_relpath.is_some()
        || manifest.ui_compat.contains_key("workspace_revision");
    let is_steel = st.approved_option("m02_sliders") == Some("steel_718h");
    let display_name = &manifest.name;
    let (status_badge, status_tone, preview) = if all_gates {
        ("8/8 门禁通过", "Ok", "Hero")
    } else if st.gates.is_empty() {
        ("尚未校验", "Warn", "Hero")
    } else {
        ("需要复核", "Warn", "Hero")
    };
    let cost_prefix = format!("批量 {} 台 · 单台 ", fmt_thousands(batch as u64));
    let cost_accent = if tco == 0 {
        "待核算".to_owned()
    } else {
        format!("¥{}", fmt_thousands(tco))
    };

    let stage_variant = match manifest.active_stage {
        Stage::Brief => "Brief",
        Stage::Explore => "Explore",
        Stage::Tune => "Tune",
        Stage::Ship => "Ship",
    };
    let zoom_variant = match manifest.zoom_level {
        ZoomLevel::L0System => "L0",
        ZoomLevel::L1Module => "L1",
        ZoomLevel::L2SubAssembly => "L2",
        ZoomLevel::L3Part => "L3",
    };
    let m02_choice_variant = if is_steel {
        "Steel718H"
    } else {
        "AluSteelInsert"
    };
    let m01_proc_variant = if is_steel { "Steel718H" } else { "Alu7075" };

    let mut snap_entries = manifest
        .ui_compat
        .get("snapshots")
        .and_then(serde_json::Value::as_array)
        .cloned()
        .unwrap_or_default();
    if let Some((lbl, fname)) = new_snap {
        snap_entries.push(serde_json::json!({
            "id": format!("snap-{}", fname),
            "label": lbl,
            "created_at": "刚刚",
            "summary": format!("{cost_prefix}{cost_accent}"),
            "file_name": fname,
        }));
    }
    let mut snap_map = serde_json::Map::new();
    snap_map.insert("stage".into(), serde_json::json!({ stage_variant: [] }));
    snap_map.insert("brief_tab".into(), serde_json::json!({ "Intent": [] }));
    snap_map.insert("tune_tab".into(), serde_json::json!({ "Moldflow": [] }));
    snap_map.insert("viewport_mode".into(), serde_json::json!({ "Model": [] }));
    snap_map.insert("progress_card_visible".into(), serde_json::json!(true));
    snap_map.insert("pool_fdm".into(), serde_json::json!(true));
    snap_map.insert("pool_cnc".into(), serde_json::json!(true));
    snap_map.insert("pool_alu_mold".into(), serde_json::json!(true));
    snap_map.insert("pool_steel_mold".into(), serde_json::json!(true));
    snap_map.insert("zone_preserve_on".into(), serde_json::json!(true));
    snap_map.insert("zone_avoid_on".into(), serde_json::json!(true));
    snap_map.insert("zone_grow_on".into(), serde_json::json!(true));
    snap_map.insert("zone_scope".into(), serde_json::json!({ "DualArm": [] }));
    snap_map.insert(
        "zone_prompt".into(),
        serde_json::json!(if is_blank_tmpl {
            ""
        } else {
            "移植 SO-102 轴承环与双侧支撑，严丝合缝对齐原底座"
        }),
    );
    snap_map.insert("batch_volume".into(), serde_json::json!(batch));
    snap_map.insert("selected_plan".into(), serde_json::json!({ "PlanB": [] }));
    snap_map.insert("ghost_enabled".into(), serde_json::json!(true));
    snap_map.insert("closeup_mode".into(), serde_json::json!(false));
    snap_map.insert(
        "proposal_accepted".into(),
        serde_json::json!(
            !st.active_proposal.proposal_id.is_empty()
                && st.active_proposal.status == solid_domain::ProposalStatus::Accepted
        ),
    );
    snap_map.insert(
        "m02_choice".into(),
        serde_json::json!({ m02_choice_variant: [] }),
    );
    snap_map.insert(
        "m02_confirmed".into(),
        serde_json::json!(st.approved_option("m02_sliders").is_some()),
    );
    snap_map.insert(
        "m04_fixed".into(),
        serde_json::json!(st.approved_option("m04_draft") == Some("auto_draft_2deg")),
    );
    snap_map.insert("dfm_passed_expanded".into(), serde_json::json!(false));
    snap_map.insert(
        "bom_m02_proc".into(),
        serde_json::json!({ m02_choice_variant: [] }),
    );
    snap_map.insert(
        "bom_m01_m04_proc".into(),
        serde_json::json!({ m01_proc_variant: [] }),
    );
    snap_map.insert("bom_arm_proc".into(), serde_json::json!({ "Cnc6061": [] }));
    snap_map.insert(
        "bom_brackets_proc".into(),
        serde_json::json!({ "FdmPetCf": [] }),
    );
    snap_map.insert(
        "selected_bucket".into(),
        serde_json::json!({ "MoldAluSteel": [] }),
    );
    snap_map.insert("ai_open".into(), serde_json::json!(false));
    snap_map.insert("ai_follow".into(), serde_json::json!(true));
    snap_map.insert("explore_view".into(), serde_json::json!({ "Stage": [] }));
    snap_map.insert("zoom_level".into(), serde_json::json!({ zoom_variant: [] }));
    snap_map.insert(
        "stage_fullscreen".into(),
        serde_json::json!(manifest.fullscreen),
    );
    snap_map.insert("ghost_context_15pct".into(), serde_json::json!(true));
    snap_map.insert("local_variant_idx".into(), serde_json::json!(0));
    snap_map.insert("adopted_arm_delta_yuan".into(), serde_json::json!(0));
    snap_map.insert("moldflow_gate".into(), serde_json::json!({ "G1": [] }));
    snap_map.insert(
        "moldflow_field".into(),
        serde_json::json!({ "FillTime": [] }),
    );
    snap_map.insert("moldflow_adopted".into(), serde_json::json!({ "G1": [] }));
    snap_map.insert("moldflow_progress".into(), serde_json::json!(1.0));
    snap_map.insert("moldflow_playing".into(), serde_json::json!(false));

    if is_blank_tmpl {
        // The old sketch only describes the Adora reference plan. Do not
        // invent a robot, a paid mold, a filled study or approved assignments.
        snap_map.retain(|key, _| {
            !key.starts_with("moldflow_")
                && !key.starts_with("bom_")
                && !matches!(
                    key.as_str(),
                    "zone_scope"
                        | "m02_choice"
                        | "selected_bucket"
                        | "selected_plan"
                        | "adopted_arm_delta_yuan"
                )
        });
        snap_map.insert("ghost_enabled".into(), serde_json::json!(false));
    }
    let obj = serde_json::json!({
        "dir_name": dir_name,
        "display_name": display_name,
        "status_badge": status_badge,
        "status_tone": { status_tone: [] },
        "last_saved_label": "刚刚已保存",
        "last_location_label": format!("上次停留在: {} ({})", zoom_variant, manifest.zoom_target_id),
        "cost_prefix_text": cost_prefix,
        "cost_accent_text": cost_accent,
        "preview": { preview: [] },
        "counts": {
            "brief": counts.brief,
            "explore": counts.explore,
            "tune": counts.tune,
            "ship": counts.ship,
        },
        "stage_progress": if all_gates { 3 } else if st.gates.is_empty() { 0 } else { 2 },
        "stage_tune_tone": { status_tone: [] },
        "signed_off": all_gates,
        "updated_epoch_secs": epoch_secs(),
        "snapshots": snap_entries,
        "snapshot": serde_json::Value::Object(snap_map),
    });
    obj.as_object().cloned().unwrap_or_default()
}

fn fmt_thousands(n: u64) -> String {
    let s = n.to_string();
    let mut out = String::new();
    for (i, ch) in s.chars().rev().enumerate() {
        if i > 0 && i % 3 == 0 {
            out.push(',');
        }
        out.push(ch);
    }
    out.chars().rev().collect()
}
