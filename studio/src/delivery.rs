//! One engine request per revision. Only publish a complete, independently
//! re-read inventory. A different document, stale result, or failed attempt
//! cannot provide evidence for the current revision.
use super::*;
use crate::cad_loader::file_digest;
use crate::model::{DeliverableCategoryEntry, UnitExportEntry};
use serde_json::{json, Value};
use std::collections::{BTreeMap, HashSet};
use solid_domain::release_index;

#[path = "issued.rs"]
mod issued;
#[cfg(test)]
#[path = "issued_tests.rs"]
mod issued_tests;
#[cfg(test)]
pub(super) fn challenge_issuer(s: &StudioState, original: &Value) {
    issued_tests::challenge(s, original);
}

const EXPORT: &str = "export_process_deliverables";
const PRINT: &str = "printer_dispatch_job";
#[path = "virtual_print.rs"]
mod virtual_print;

#[derive(Default)]
pub(super) struct Delivery {
    queued: Option<String>,
    scope: Option<Scope>,
    pending: Option<Pending>,
    check: Option<Receiver<Result<Checked, String>>>,
    summary: String,
    pub(super) manifest_sha: String,
    dispatch_after_export: Option<PrintSelection>,
    sending: Option<Sending>,
    bay: virtual_print::Bay,
}

impl Delivery {
    pub(super) fn busy(&self) -> bool {
        self.queued.is_some() || self.pending.is_some() || self.check.is_some() || self.sending.is_some()
    }
}

struct Scope {
    members: std::collections::BTreeSet<String>,
    parent: String,
    revision: Option<String>,
}

struct Pending {
    id: u64,
    stage: PathBuf,
    revision: String,
    input: Value,
    source: PathBuf,
    approved: BTreeMap<String, PartNode>,
}

// The selection is UI state and can change without changing the revision.
// Never reinterpret a deferred print as approval of a different member.
#[derive(PartialEq, Eq)]
struct PrintSelection {
    part_id: String,
    profile: PrinterProfile,
}

impl PrintSelection {
    fn current(state: &StudioState) -> Self {
        Self {
            part_id: state.selected_part_id.clone(),
            profile: state.printer_profile,
        }
    }
}

struct Sending {
    id: u64,
    revision: String,
    profile: PrinterProfile,
    path: PathBuf,
    bytes: u64,
    digest: String,
    previous_count: usize,
}

struct Checked {
    summary: AtomicDeliverySummary,
    reason: String,
    sha: String,
    revision: String,
    stage: PathBuf,
}

fn verify_robot(
    payload: &Path,
    p: &Pending,
    m: &Value,
    gate: &Value,
    files: &[Value],
) -> Result<Option<solid_ingest::assembly::criteria::Record>, String> {
    use solid_ingest::assembly::criteria::{Profile, Record};
    use solid_ingest::assembly::{motion_joints, referenced_files, urdf_package::Report};
    let expected = p.input["workspace"]["settings"]["parts_only_subsystem"].is_null()
        && p.source.is_file()
        && p.source
            .extension()
            .is_some_and(|e| e.eq_ignore_ascii_case("urdf") || e.eq_ignore_ascii_case("xml"));
    let robot_files = files
        .iter()
        .filter(|f| matches!(f["format"].as_str(), Some("URDF" | "URDF_ASSET" | "KINEMATICS")))
        .collect::<Vec<_>>();
    let criteria: Option<Profile> =
        serde_json::from_value(p.input["workspace"]["settings"]["criteria"].clone())
            .map_err(|e| e.to_string())?;
    let evidence = files
        .iter()
        .filter(|f| f["format"] == "ACCEPTANCE")
        .collect::<Vec<_>>();
    if criteria.is_none() && (!evidence.is_empty() || !gate["acceptance"].is_null()) {
        return Err("未指定的验收报告".into());
    }
    if !expected {
        return if robot_files.is_empty() && criteria.is_none() {
            Ok(None)
        } else {
            Err("非机器人交付中含机器人文件".into())
        };
    }
    let folder = payload.join("07_assembly/robot");
    let bytes = std::fs::read(folder.join("kinematics.json")).map_err(|e| e.to_string())?;
    let data: Value = serde_json::from_slice(&bytes).map_err(|e| e.to_string())?;
    let r: Report = serde_json::from_value(data["robot"].clone()).map_err(|e| e.to_string())?;
    let members = m["part_processes"].as_object().ok_or("机器人缺少工艺清单")?;
    let ids = r.parts.iter().map(|v| v.id.as_str()).collect::<HashSet<_>>();
    if data["revision"] != p.revision
        || data["source_sha256"] != m["source_sha256"]
        || data["members"] != m["part_processes"]
        || members.len() != ids.len()
        || r.parts.len() != ids.len()
        || !members.keys().all(|id| ids.contains(id.as_str()))
        || r.parts.iter().any(|v| {
            v.triangles == 0
                || !v.max_vertex_error_mm.is_finite()
                || v.asset.as_ref().is_some_and(|a| !r.assets.contains_key(a))
        })
        || gate["robot_collision_review"] != json!(r.collision_review)
        || gate["robot_inertia_review"] != json!(r.inertia_review)
        || gate["passed"] == true && (!r.collision_review.is_empty() || !r.inertia_review.is_empty())
    {
        return Err("机器人几何、成员、碰撞或惯性记录与交付不一致".into());
    }
    let mut paths = BTreeMap::from([(r.urdf.clone(), "URDF"), ("kinematics.json".into(), "KINEMATICS")]);
    for key in r.assets.keys() {
        paths.insert(key.clone(), "URDF_ASSET");
    }
    for file in robot_files {
        let key = file["relative_path"]
            .as_str()
            .and_then(|path| path.strip_prefix("07_assembly/robot/"))
            .ok_or("机器人交付路径错误")?;
        let kind = paths.remove(key).ok_or("机器人清单名称不一致")?;
        if file["category"] != "assembly"
            || file["format"] != kind
            || file["validated"] != true
            || kind == "URDF_ASSET" && r.assets.get(key).map(String::as_str) != file["sha256"].as_str()
        {
            return Err("机器人资源校验未通过".into());
        }
    }
    let urdf = folder.join(&r.urdf);
    if !paths.is_empty()
        || r.joints != r.joint_positions_mm.len()
        || motion_joints(&urdf).map_err(|e| e.to_string())?
            != motion_joints(&p.source).map_err(|e| e.to_string())?
    {
        return Err("机器人关节、运动或文件不完整".into());
    }
    let refs = referenced_files(&urdf).map_err(|e| e.to_string())?;
    if refs.len() != r.assets.len()
        || refs
            .iter()
            .any(|(uri, path)| !r.assets.contains_key(uri) || folder.join(uri) != *path)
    {
        return Err("URDF 引用了交付目录外的资源".into());
    }
    let Some(c) = criteria else { return Ok(None) };
    if evidence.len() != 1
        || evidence[0]["category"] != "assembly"
        || evidence[0]["validated"] != true
        || evidence[0]["relative_path"] != "07_assembly/acceptance.json"
    {
        return Err("缺少验收条件或验收结果".into());
    }
    let read = |name: &str| std::fs::read(payload.join("07_assembly").join(name)).map_err(|e| e.to_string());
    let fit = serde_json::from_slice(&read("fit_and_motion.json")?).map_err(|e| e.to_string())?;
    let record: Record = serde_json::from_slice(&read("acceptance.json")?).map_err(|e| e.to_string())?;
    let a = &gate["acceptance"];
    if c.evaluate(&p.source, &r, &fit)? != record
        || a["profile_sha256"] != record.profile_sha256
        || a["checks"] != record.checks.len()
        || a["failed"] != record.failed
        || a["unverified"] != record.unverified
        || a["passed"] != record.passed
        || gate["passed"] == true && !record.passed
    {
        return Err("验收要求、实测结果或门禁与当前模型不一致".into());
    }
    Ok(Some(record))
}

/// Re-evaluate each declared tool, radius, axial setup and sampled stroke on
/// the desktop's own mesh. A self-consistent checksum list alone cannot show
/// that the issued milling report is about the approved workpiece.
fn verify_cnc(payload: &Path, p: &Pending, gate: &Value, files: &[Value]) -> Result<(), String> {
    use solid_geometry::{
        dfm::{self, Measurement, Method, Recipe},
        mill_access::{survey, Survey},
    };
    let mut items = BTreeMap::new();
    for file in files.iter().filter(|f| f["category"] == "cnc") {
        let path = file["relative_path"].as_str().ok_or("CNC 文件未命名")?;
        if items.insert(path, file).is_some() {
            return Err("重复的 CNC 文件".into());
        }
    }
    let mut take = |name: &str, format: &str| -> Result<&Value, String> {
        let item = items.remove(name).ok_or_else(|| format!("CNC 缺少 {name}"))?;
        if item["format"] != format {
            return Err(format!("CNC 文件格式错误 {name}"));
        }
        Ok(item)
    };
    let mut review = HashSet::new();
    let cnc = p
        .approved
        .iter()
        .filter(|(_, part)| {
            part.assigned_process == ProcessKind::Cnc
                && gate["invalid_solids"].as_array().is_some_and(|a| a.is_empty())
        })
        .collect::<Vec<_>>();
    let setup_sheet = if cnc.is_empty() {
        String::new()
    } else {
        let name = "04_cnc/cnc_setup_sheet.md";
        if take(name, "MARKDOWN")?["validated"] != true {
            return Err("CNC 装夹说明未复核".into());
        }
        std::fs::read_to_string(payload.join(name)).map_err(|e| e.to_string())?
    };
    for (id, part) in cnc {
        let base = format!("04_cnc/{}", solid_domain::delivery_slug(id));
        let step = take(&format!("{base}.step"), "STEP")?;
        take(&format!("{base}_iso_drawing.pdf"), "PDF")?;
        let detail = format!("{base}_features.json");
        let record = take(&detail, "FEATURES")?;
        let data: Value =
            serde_json::from_slice(&std::fs::read(payload.join(&detail)).map_err(|e| e.to_string())?)
                .map_err(|e| e.to_string())?;
        let proof: Measurement =
            serde_json::from_value(data["measurements"].clone()).map_err(|e| e.to_string())?;
        let approved = &p.input["workspace"]["settings"]["geometry_changes"][id]["adaptation"];
        let mesh = spatial::triangles(part)?;
        dfm::verify(&mesh, &proof)?;
        if approved["process"] == "cnc" {
            let chosen: Measurement = serde_json::from_value(approved.clone()).map_err(|e| e.to_string())?;
            if proof != chosen {
                return Err(format!("{id} · 机加报告与已确认方案不同"));
            }
        } else if proof.recipe != Recipe::cnc(Method::FiveAxis)
            || proof.original_sha256 != proof.finished_sha256
        {
            return Err(format!("{id} · 未经确认的机加改形"));
        }
        let clearance: Survey =
            serde_json::from_value(data["clearance"].clone()).map_err(|e| e.to_string())?;
        let small = proof.cnc_features.as_ref().ok_or("缺少刀具特征")?.undersize(3.);
        let part_path = payload.join(format!("{base}.step"));
        let drawing = if !data["projection"].is_null() {
            let result = solid_geometry::draw::project(&part_path)?;
            let plan = result.proof();
            let expected: solid_geometry::draw::DrawingProof =
                serde_json::from_value(data["projection"].clone()).map_err(|e| e.to_string())?;
            let marker = format!(
                "OCCT HLR + SECTION {} / STEP {}",
                solid_domain::prefix(&plan.linework_sha256, 16),
                solid_domain::prefix(&plan.step_sha256, 16)
            );
            let bytes =
                std::fs::read(payload.join(format!("{base}_iso_drawing.pdf"))).map_err(|e| e.to_string())?;
            if plan != expected
                || !solid_domain::drawing::validate_drawing_pdf(&bytes, 1)
                || !bytes.windows(marker.len()).any(|row| row == marker.as_bytes())
            {
                return Err(format!("{id} · OCCT 轮廓、剖面或图纸标识不符"));
            }
            Some(result.inspection)
        } else {
            None
        };
        if step["validated"] == true || !data["kernel_check"].is_null() {
            let measured = match drawing.as_ref() {
                Some(rep) => rep.clone(),
                None => solid_geometry::draw::inspect(&part_path)?,
            };
            let certified: solid_geometry::draw::Inspection =
                serde_json::from_value(data["kernel_check"].clone()).map_err(|e| e.to_string())?;
            if measured != certified
                || step["sha256"] != measured.step_sha256
                || (step["validated"] == true
                    && (!measured.valid()
                        || !solid_geometry::step::matches_mesh(
                            &crate::paths::resolve_occt_cli_bin().ok_or("缺少 STEP 复测工具")?,
                            &part_path,
                            &mesh,
                        )?))
            {
                return Err(format!("{id} · 已交付 STEP 与确认的几何、拓扑或公差不同"));
            }
        }
        let fits = step["validated"] == true
            && drawing.is_some()
            && proof.accessible()
            && small == 0
            && clearance.passed()
            && (proof.recipe.method != Method::ThreeAxisR3
                || (!proof.radii.is_empty()
                    && proof
                        .radii
                        .iter()
                        .all(|r| r.internal && (r.radius_mm - 3.).abs() < 0.01)));
        if data["part_id"] != id.as_str()
            || data["tool_diameter_mm"] != 6.0
            || data["features_below_tool_radius"] != small
            || data["step_sha256"] != step["sha256"]
            || !step["validated"].is_boolean()
            || data["step_matches_part"] != step["validated"]
            || data["geometry_screen_passed"] != fits
            || data["fixture_and_toolholder_collision_verified"] != false
            || record["validated"] != true
            || clearance != survey(&mesh, proof.recipe.method, 6.)?
            || !setup_sheet.contains(&clearance.feature_table())
        {
            return Err(format!("{id} · 机加刀具、装夹或 STEP 与报告不一致"));
        }
        if !fits {
            review.insert(id.as_str());
        }
    }
    let risks = gate["cnc_review"].as_array().ok_or("缺少机加复测结果")?;
    if !items.is_empty()
        || risks.len() != review.len()
        || risks.iter().filter_map(Value::as_str).collect::<HashSet<_>>() != review
        || !review.is_empty() && gate["passed"] == true
    {
        return Err("机加文件、复核结果与门禁不一致".into());
    }
    Ok(())
}

fn check(p: Pending, report: Value) -> Result<Checked, String> {
    let payload = p.stage.join("files");
    let manifest = payload.join("manifest.json");
    let (m, sha) = release_index::read_manifest(&manifest)?;
    if report["manifest_sha256"] != sha
        || report["manifest_path"] != json!(manifest)
        || report["out_dir"] != json!(payload)
        || report["files"] != m["files"]
        || report["batch_qty"] != p.input["batch_qty"]
        || m["batch_qty"] != p.input["batch_qty"]
        || m["revision"] != p.revision
        || m["part_processes"] != p.input["unit_overrides"]
        || m["inputs"] != p.input["workspace"]
        || m["source_sha256"] != crate::cad_loader::source_digest(&p.source)?
        || m["source_sha256"] != p.input["workspace"]["source_sha256"]
    {
        return Err("清单、模型或工艺与当前请求不符".into());
    }
    let files = m["files"].as_array().ok_or("缺少交付清单")?;
    let gates = m["release_gates"].as_array().ok_or("缺少门禁记录")?;
    let index = release_index::audit_manifest(&m)?;
    if !release_index::inventory_matches(&payload, &index.files)? {
        return Err("交付文件与清单不符".into());
    }
    let invalid = release_index::verify_geometry(&m, &gates[4])?;
    if invalid > 0
        && (gates[2]["passed"] == true
            || gates[4]["passed"] == true
            || gates[6]["passed"] == true
            || files
                .iter()
                .any(|f| !matches!(f["category"].as_str(), Some("bom" | "assembly"))))
    {
        return Err("非封闭模型只能生成检查报告".into());
    }
    let failed: Vec<_> = gates
        .iter()
        .filter(|g| g["passed"] != true)
        .map(|g| g["id"].as_str().unwrap_or("?"))
        .collect();
    let passed = index.passed;
    let validated = index.validated;
    if report["all_validated"] != validated || report["release_gates_passed"] != passed {
        return Err("交付状态与校验明细不符".into());
    }
    let out = p.stage.with_file_name(format!(
        "{}-{}",
        if validated { "verified" } else { "draft" },
        p.stage
            .file_name()
            .unwrap()
            .to_string_lossy()
            .trim_start_matches(".stage-")
    ));
    let out = out.join("files");
    let mut summary = AtomicDeliverySummary {
        manifest_path: out.join("manifest.json"),
        out_dir: out.clone(),
        all_validated: validated,
        total_files: files.len(),
        ..Default::default()
    };
    let mut categories = BTreeMap::new();
    let proof = index.check_evidence(&payload, &m)?;
    let sample = &proof.sampling;
    let single = proof.not_applicable;
    summary.sample_summary = if single {
        "单件 · 试装不适用".into()
    } else if sample.trials == 0 {
        "无配合对 · 未估算良率".into()
    } else {
        let label = if sample.incomplete {
            "部分配合"
        } else {
            "估算良率"
        };
        format!(
            "{label} {:.1}% · {}/{}",
            sample.pre_fix_yield_pct, sample.passing_trials, sample.trials
        )
    };
    for file in &index.files {
        let rel = Path::new(&file.relative_path);
        let size = file.size_bytes;
        let cat = file.category.as_str();
        let kind = file.format.as_str();
        let target = out.join(rel);
        match (cat, kind) {
            ("fdm", "GCODE") => {
                summary.fdm_gcode_path.get_or_insert(target.clone());
            }
            ("sla", "STL") => {
                summary.sla_supported_stl_path.get_or_insert(target.clone());
            }
            ("mold", "HTML") => summary.mold_report_html_path = Some(target.clone()),
            (_, "CSV") if summary.bom_csv_path.is_none() => summary.bom_csv_path = Some(target.clone()),
            _ => {}
        }
        let label = match cat {
            "bom" if invalid > 0 => "检查清单",
            "bom" => "采购清单",
            "mold" => "注塑",
            "cnc" => "CNC",
            "fdm" => "FDM",
            "sla" => "SLA",
            "sls_mjf" => "粉末床",
            "assembly" => "装配",
            s => s,
        };
        let c = categories.entry(cat).or_insert_with(|| DeliverableCategoryEntry {
            key: cat.into(),
            label_zh: label.into(),
            primary_path: target,
            validated: true,
            ..Default::default()
        });
        if !c.ext_tag.split('/').any(|k| k == kind) {
            if !c.ext_tag.is_empty() {
                c.ext_tag.push('/');
            }
            c.ext_tag.push_str(kind);
        }
        c.file_count += 1;
        c.total_bytes += size;
        c.validated &= file.validated;
        summary.total_bytes += size;
    }
    issued::verify(&payload, &p, &m, &report, files, gates)?;
    verify_cnc(&payload, &p, &gates[4], files)?;
    summary.acceptance = verify_robot(&payload, &p, &m, &gates[4], files)?;
    if let Some(c) = summary.acceptance.as_ref().filter(|c| !c.passed) {
        summary.issues.push(format!(
            "{} · {} 未通过，{} 未验证",
            c.profile.name, c.failed, c.unverified
        ));
    }
    summary.categories = categories.into_values().collect();
    for (i, label) in ["清单", "工艺", "基准", "试装", "制造", "图册", "文件", "索引"]
        .iter()
        .enumerate()
    {
        summary
            .gates
            .push((format!("G{} {label}", i + 1), gates[i]["passed"] == true));
    }
    if !validated {
        if let Some(n) = m["pending_parts"].as_u64().filter(|v| *v > 0) {
            let ids = p
                .approved
                .iter()
                .filter(|(_, p)| p.decision_state != DecisionState::Committed)
                .take(4)
                .map(|(id, _)| id.as_str())
                .collect::<Vec<_>>()
                .join("、");
            summary.issues.push(format!("{n} 件工艺待确认 · {ids}"));
        }
        let names = |v: &Value| {
            v.as_array()
                .into_iter()
                .flatten()
                .take(4)
                .filter_map(|s| s.as_str().or_else(|| s["part_id"].as_str()))
                .collect::<Vec<_>>()
                .join("、")
        };
        if invalid > 0 {
            summary
                .issues
                .push(format!("{invalid} 件实体未通过 · 仅检查，无生产文件"));
        }
        if gates[0]["passed"] != true {
            summary.issues.push(format!("采购规格待核 · {}",names(&gates[0]["missing_purchase_specs"])));
        }
        if gates[2]["passed"] != true {
            summary.issues.push(format!(
                "基准待复测 · {}",
                gates[2]["details"][0].as_str().unwrap_or("存在未应用的几何调整")
            ));
        }
        if gates[3]["passed"] != true {
            summary.issues.push("装配间隙、运动或良率未通过".into());
            for (key, label) in [
                ("blocked_joints", "关节运动受阻"),
                ("untested_joints", "关节未核验"),
            ] {
                let list = names(&gates[3][key]);
                if !list.is_empty() {
                    summary.issues.push(format!("{label} · {list}"));
                }
            }
        }
        let g = &gates[4];
        if g["structural_passed"] != true {
            let ids = names(&g["structural_risks"]);
            summary.issues.push(if ids.is_empty() {
                "独立静载未完成".into()
            } else {
                format!("静载不达标 · {ids}")
            });
        }
        for (key, label) in [
            ("robot_collision_review", "碰撞模型"),
            ("robot_inertia_review", "惯性参数"),
            ("mold_missing_source_step", "注塑源 STEP"),
            ("mold_missing_gate", "浇口选择"),
            ("mold_review", "注塑"),
            ("cnc_review", "机加"),
            ("sla_review", "光固化"),
            ("powder_review", "清粉"),
            ("invalid_solids", "实体"),
            ("preview_conflicts", "切片预览不匹配"),
        ] {
            if g[key].as_array().is_some_and(|a| !a.is_empty()) {
                summary.issues.push(format!("{label}待核对 · {}", names(&g[key])));
            }
        }
    }
    let mut seen = HashSet::new();
    for u in m["units"].as_array().ok_or("缺少制造单元")? {
        let members = u["part_ids"].as_array().ok_or("缺少单元零件")?;
        let id = members.first().and_then(Value::as_str).ok_or("空单元")?;
        let kind = m["part_processes"][id].as_str().ok_or("未指定工艺")?;
        for item in members {
            let member = item.as_str().ok_or("无效零件")?;
            if !seen.insert(member) || m["part_processes"][member] != kind {
                return Err("制造单元工艺不符".into());
            }
        }
        summary.units_exported.push(UnitExportEntry {
            unit_id: u["unit_id"].as_str().ok_or("无效单元")?.into(),
            display_name: u["display_name"].as_str().unwrap_or_default().into(),
            part_count: members.len(),
            process: ProcessKind::from_wire(kind).ok_or("未知工艺")?,
            locked_indivisible: u["locked_indivisible"] == true,
            output_dir: out.clone(),
            artifact_summary: kind.into(),
        });
    }
    if seen.len() != m["part_processes"].as_object().ok_or("缺少工艺")?.len() {
        return Err("制造单元未覆盖全部零件".into());
    }
    let reason = if validated {
        "8/8 工程检查通过 · 仅支持虚拟队列".into()
    } else {
        format!("草稿 · {passed}/8 通过 · 未通过 {}", failed.join("、"))
    };
    if validated {
        let name = format!("studio-{}-{}.zip", solid_domain::delivery_slug(solid_domain::prefix(&p.revision, 16)), m["batch_qty"]);
        let digest = crate::pack::write(&payload, &p.stage.join(&name), files, &sha)?;
        summary.archive = Some((out.with_file_name(name), digest));
    }
    Ok(Checked {
        summary,
        reason,
        sha,
        revision: p.revision,
        stage: p.stage,
    })
}

impl StudioState {
    pub fn can_release_production_pack(&self) -> (bool, String) {
        let Some(g) = &self.graph else {
            return (false, "请先载入模型".into());
        };
        if self.exporting_in_progress {
            return (false, "正在等待引擎与文件校验".into());
        }
        if !self.exported_fingerprint.is_empty()
            && self.exported_fingerprint != self.engineering_fingerprint()
        {
            return (false, "设计已更改，请重新生成并校验".into());
        }
        if !self.delivery.summary.is_empty() && self.last_delivery.is_none() {
            return (false, self.delivery.summary.clone());
        }
        if !self.engine_ready() {
            return (false, "尚未核对引擎模型，禁止发布".into());
        }
        if g.invalid_solids() > 0 && self.last_delivery.is_none() {
            return (
                false,
                format!("{} 件实体未通过 · 仅可生成检查报告", g.invalid_solids()),
            );
        }
        let n = g
            .parts
            .iter()
            .filter(|p| p.decision_state != DecisionState::Committed)
            .count();
        if n > 0 && self.last_delivery.is_none() {
            return (false, format!("尚有 {n} 件待确认 · 可生成草稿"));
        }
        if let Some(d) = &self.last_delivery {
            return (
                d.all_validated
                    && !self.delivery.manifest_sha.is_empty()
                    && !self.exported_fingerprint.is_empty(),
                self.delivery.summary.clone(),
            );
        }
        (false, "已确认工艺 · 请生成交付包并检查门禁".into())
    }

    pub fn commit_all_parts_for_release(&mut self) {
        if let Some(id) = self.stale_mold_part() {
            self.push_receipt(format!("{id} · 请先在充模页重新选择浇口"));
            return;
        }
        if self.adapting() || self.pending_edits() {
            self.push_receipt("仍有改模方案待复测，未确认");
            return;
        }
        if self.graph.is_none() {
            return;
        }
        if let Err(e) = self.review_prints(None) {
            self.push_receipt(format!("未确认 · {e}"))
        }
    }

    pub(super) fn finish_queued_review(&mut self, before: String, result: Result<(), String>) {
        if self.delivery.queued.as_ref() == Some(&before) {
            match result {
                Ok(()) => {
                    let revision = self.engineering_fingerprint();
                    if let Some(scope) = &mut self.delivery.scope {
                        scope.parent = revision.clone();
                    }
                    self.delivery.queued = Some(revision);
                }
                Err(e) => self.delivery_error(format!("整组未确认 · {e}")),
            }
        } else if let Err(e) = result {
            self.push_receipt(format!("整组未确认 · {e}"));
        }
    }

    fn delivery_error(&mut self, error: String) {
        if self.delivery.scope.take().is_some() {
            self.delivery.queued = None;
            self.delivery.pending = None;
            self.delivery.check = None;
            self.exporting_in_progress = false;
            self.sub_editor.message = format!("选区未发布 · {error}");
            self.push_receipt(self.sub_editor.message.clone());
            return;
        }
        if std::env::var_os("SOLID_CAPTURE_ROOT").is_some() {
            eprintln!("[studio-failed] issued {error}");
        }
        self.delivery = Delivery::default();
        self.exporting_in_progress = false;
        self.last_delivery = None;
        self.exported_fingerprint.clear();
        self.delivery_stale = true;
        self.printer_job = PrinterJobState::default();
        self.printer_dispatch_ack = "待下发".into();
        self.delivery.summary = format!("未发布 · {}", error.chars().take(150).collect::<String>());
        self.status_toast = self.delivery.summary.clone();
        self.push_receipt(self.status_toast.clone());
    }

    pub(super) fn clear_project_release(&mut self) {
        self.delivery = Delivery::default();
        self.exported_fingerprint.clear();
        self.last_delivery = None;
        self.exporting_in_progress = false;
        self.printer_job = PrinterJobState::default();
        self.printer_dispatch_ack = "待下发".into();
    }

    pub(crate) fn check_subsystem_issue(&self) -> Result<(), String> {
        let members = &self.sub_editor.selected;
        let g = self.graph.as_ref().ok_or("请先载入装配")?;
        if members.is_empty() { return Err("请先选择子系统或成员".into()); }
        if self.saving() || self.printer_job.active || self.legacy_preview()
            || self.adapting() || self.pending_edits() || self.delivery.busy()
            || self.exporting_in_progress || self.delivery.dispatch_after_export.is_some()
        {
            return Err("请先完成保存、迁移、改模复测或当前交付任务".into());
        }
        for unit in &g.units {
            if unit.locked_indivisible && unit.part_ids.iter().any(|id| members.contains(id))
                && !unit.part_ids.iter().all(|id| members.contains(id))
            {
                return Err(format!("请完整选择锁定单元 {}", unit.display_name));
            }
        }
        for id in members {
            let p = g.part_by_id(id).ok_or("选区成员已变化")?;
            if let Some(spec) = self.phase4.specialty_assignments.get(id) {
                return Err(format!("{id} · {} 尚无正式交付校验，未按基础工艺替代", spec.process_label));
            }
            if !p.is_purchased() && !p.metrics.printable_solid() {
                return Err(format!("{id} · 实体待修复，未发布。可导出评审包"));
            }
        }
        Ok(())
    }

    pub(super) fn issue_subsystem(&mut self) -> Result<String, String> {
        self.check_subsystem_issue()?;
        let members = self.sub_editor.selected.clone();
        let parent = self.engineering_fingerprint();
        let total = members.len();
        self.delivery.scope = Some(Scope { members, parent: parent.clone(), revision: None });
        self.delivery.queued = Some(parent);
        self.exporting_in_progress = true;
        Ok(format!("选区 {total} 件 · 等待制造校验，范围不含整机运动"))
    }

    fn issue_is_current(&self, revision: &str) -> bool {
        match &self.delivery.scope {
            Some(scope) => scope.revision.as_deref() == Some(revision)
                && scope.parent == self.engineering_fingerprint(),
            None => revision == self.engineering_fingerprint(),
        }
    }

    pub fn export_atomic_units(&mut self) {
        if self.saving() {
            self.push_receipt("请等待保存确认后再生成交付包");
            return;
        }
        if self.printer_job.active {
            self.push_receipt("请先结束当前虚拟演练，再生成新的交付包");
            return;
        }
        if self.legacy_preview() {
            self.request_migration();
            self.push_receipt("请先核对旧方案并另存分支，原工程未写入");
            return;
        }
        if self.adapting() || self.pending_edits() {
            self.push_receipt("仍有改模方案待复测，未发布");
            return;
        }
        if self.exporting_in_progress || self.delivery.sending.is_some() {
            self.push_receipt("请等待当前校验或下发回执");
            return;
        }
        self.delivery = Delivery::default();
        self.exported_fingerprint.clear();
        self.last_delivery = None;
        self.printer_job = PrinterJobState::default();
        self.printer_dispatch_ack = "待下发".into();
        if self.graph.is_none() {
            self.delivery_error("请先载入模型".into());
            return;
        }
        self.exporting_in_progress = true;
        self.delivery.queued = Some(self.engineering_fingerprint());
        self.poll_delivery();
    }

    fn request_export(&self, mut revision: String) -> Result<Pending, String> {
        if !self.octos_bridge.has_tool(EXPORT) || !self.octos_bridge.checkpoints {
            return Err("需要支持工程版本校验的引擎".into());
        }
        let g = self.graph.as_ref().ok_or("模型未就绪")?;
        let scope = self.delivery.scope.as_ref();
        let included = |id: &str| scope.is_none_or(|s| s.members.contains(id));
        let selected = || g.parts.iter().filter(|p| included(&p.part_id));
        if let Some(p) = selected().find(|p| p.assigned_process == ProcessKind::Mold && self.stale_mold_rate(&p.part_id)) {
            return Err(format!("{} · 浇口报价已过期，请在充模页重新选择方案", p.display_name));
        }
        let id = |local: &str| {
            self.workspace
                .part_map
                .get(local)
                .cloned()
                .ok_or_else(|| format!("无法映射零件 {local}"))
        };
        let mut parts = BTreeMap::new();
        let mut committed = Vec::new();
        let mut approved = BTreeMap::new();
        let inspection = selected().any(|p| !p.is_purchased() && !p.metrics.printable_solid());
        for p in selected() {
            let key = id(&p.part_id)?;
            approved.insert(key.clone(), p.clone());
            if p.decision_state == DecisionState::Committed {
                committed.push(key.clone());
            }
            if parts.insert(key, p.assigned_process.wire_key()).is_some() {
                return Err("零件重复".into());
            }
        }
        let mut units = Vec::new();
        for u in &g.units {
            let members = u.part_ids.iter().filter(|p| included(p)).map(|p| id(p)).collect::<Result<Vec<_>, _>>()?;
            if scope.is_some() && members.is_empty() { continue; }
            // Generated parent labels can name an excluded first member.
            let label = if members.len() < u.part_ids.len() {
                format!("子系统制造单元 {}", units.len() + 1)
            } else {
                u.display_name.clone()
            };
            units.push(json!({"id":u.unit_id,"members":members,"label":label,"locked":u.locked_indivisible}));
        }
        let base = self
            .active_project_dir
            .as_ref()
            .map(|d| d.join("04_ship"))
            .unwrap_or_else(|| paths::deliverables_dir().join(&self.workspace.geometry));
        let mut settings = json!(self.snapshot());
        if let Some(s) = scope {
            if !settings["criteria"].is_null() {
                return Err("整机运动验收条件无法用于零件选区，请使用整机交付".into());
            }
            let issue = solid_domain::SubsystemIssue {
                parent_revision: s.parent.clone(),
                version: self.subsystems.current(),
                member_paths: approved.iter().map(|(key,p)|
                    (key.clone(), self.subsystems.path(&p.part_id).to_owned())).collect(),
            };
            revision = issue.revision()?;
            // Exclude unrelated design history, comments, paths and saved schemes.
            settings.as_object_mut().ok_or("缺少工程设置")?.retain(|k,_| matches!(k.as_str(),
                "batch_qty"|"goal"|"resin"|"cooling"|"ejector"|"cavities"|"steel"|"sla_variant"|
                "sla_arch"|"sla_drain"|"sla_hollow"|"sla_lattice"|"wall_recipes"|"printer"|"cnc_variant"));
            if let Some(map) = settings["wall_recipes"].as_object_mut() {
                map.retain(|key,_| included(key));
            }
            settings["parts_only_subsystem"] = json!(issue);
            let mut repairs = BTreeMap::new();
            for (key, part) in &approved {
                if let Some(path) = self.repaired_meshes.get(&part.part_id) {
                    let mut repaired = part.clone();
                    repaired.meshbin_path = path.clone();
                    repairs.insert(key, solid_geometry::dfm::digest(&spatial::triangles(&repaired)?));
                }
            }
            if !repairs.is_empty() {
                settings["precision_repairs"] = json!(repairs);
            }
        }
        let nonce = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_err(|e| e.to_string())?
            .as_nanos();
        let stage = base.join(format!(
            ".stage-{}{}-{}-{nonce}",
            if scope.is_some() { "subsystem-" } else { "" },
            solid_domain::delivery_slug(solid_domain::prefix(&revision, 16)),
            std::process::id()
        ));
        // The formal SliceProfile has no tree-support mode. Do not let serde
        // silently drop a requested option or compare an extra field on readback.
        if self.slice_params.tree_support && self.slice_params.support_enabled
            && selected().any(|p| p.assigned_process == ProcessKind::Fdm)
        {
            return Err("正式切片尚不支持树状支撑，请复核支撑方案".into());
        }
        let mut fdm = json!(self.slice_params);
        fdm.as_object_mut().ok_or("缺少切片参数")?.remove("tree_support");
        fdm["filament"] = json!(self.fdm_filament.label().split_whitespace().next().unwrap_or(""));
        settings["quotes"] = self.quotes();
        settings["mechanical_by_part"] = json!(self.mechanical_programs());
        settings["powder_materials"] = json!({});
        settings["purchase_specs"]=json!({});
        settings["step_matches"] = json!({});
        settings["mold_methods"] = json!({});
        settings["fdm_previews"] = json!({});
        settings["sla_previews"] = json!({});
        for p in selected() {
            let engine_id = id(&p.part_id)?;
            if matches!(p.assigned_process, ProcessKind::Cnc | ProcessKind::Mold) {
                if let Some(link) = self.engineering.step_links.get(&p.part_id) {
                    if link.design_sha256 == solid_geometry::dfm::digest(&spatial::triangles(p)?) {
                        link.cached()?;
                        settings["step_matches"][&engine_id] = json!(link);
                    }
                }
            }
            if let Some(spec)=self.engineering.purchases.get(&p.part_id){
                settings["purchase_specs"][&engine_id]=json!(spec);
            }
            settings["mold_methods"][&engine_id] = json!(self.mold_method(&p.part_id));
            settings["powder_materials"][&engine_id] = json!(self.sls.grade(&p.part_id));
            if !inspection && matches!(p.assigned_process, ProcessKind::Fdm | ProcessKind::Sla) {
                if let Some(proof) = self.print_evidence(p)? {
                    let name = if p.assigned_process == ProcessKind::Fdm {
                        "fdm_previews"
                    } else {
                        "sla_previews"
                    };
                    settings[name][&engine_id] = proof.wire();
                }
            }
        }
        settings["geometry_changes"] = self.geometry_changes()?;
        if scope.is_some() {
            for key in ["quotes","mechanical_by_part","geometry_changes"] {
                if let Some(map) = settings[key].as_object_mut() {
                    map.retain(|id,_| approved.contains_key(id));
                }
            }
        }
        settings["fill_jobs"] = json!({});
        for (local, plan) in &self.engineering.layouts {
            if included(local) && g.part_by_id(local)
                .is_some_and(|p| p.assigned_process == ProcessKind::Mold)
            {
                settings["fill_jobs"][id(local)?] = json!(plan);
            }
        }
        let input = json!({"out_dir":stage.join("files"),"unit_overrides":parts,"material_id":self.mold.material_id,
            "batch_qty":self.batch_qty,"workspace":{"revision":revision,"source_sha256":self.workspace.source_sha256,
            "committed":committed,"units":units,"load_kg":self.fea_load_kg,"fdm":fdm,
            "powder":if self.sls.default_gf {"PA12-GF"} else {"PA12"},"settings":settings}});
        // Compare with the decimal values sent on the wire, including f32 fields.
        let wire = input.to_string();
        let input = serde_json::from_str(&wire).map_err(|e| e.to_string())?;
        std::fs::create_dir_all(&base)
            .and_then(|_| std::fs::create_dir(&stage))
            .map_err(|e| e.to_string())?;
        let id = self.octos_bridge.call_mcp_tool(EXPORT, &wire);
        Ok(Pending {
            id,
            stage,
            revision,
            input,
            approved,
            source: PathBuf::from(&g.source_path),
        })
    }

    pub(super) fn poll_delivery(&mut self) -> bool {
        if self.delivery.queued.is_some() {
            if self.reviewing_prints() || self.slicing_in_progress() || self.sla_slicing_in_progress {
                return false;
            }
            if !self.engine_ready() {
                if !self.workspace.engine_error.is_empty() && !self.workspace.loading {
                    self.delivery_error(self.workspace.engine_error.clone());
                    return true;
                }
                return false;
            }
            let revision = self.delivery.queued.take().unwrap();
            if revision != self.engineering_fingerprint() {
                self.delivery_error("等待期间设计已更改".into());
            } else {
                match self.request_export(revision) {
                    Ok(p) => {
                        if let Some(s) = &mut self.delivery.scope { s.revision = Some(p.revision.clone()); }
                        self.delivery.pending = Some(p);
                    }
                    Err(e) => self.delivery_error(e),
                }
            }
            return true;
        }
        let Some(rx) = self.delivery.check.as_ref() else {
            return false;
        };
        let result = match rx.try_recv() {
            Ok(r) => r,
            Err(mpsc::TryRecvError::Empty) => return false,
            Err(_) => Err("文件校验中断".into()),
        };
        self.delivery.check = None;
        match result {
            Err(e) => self.delivery_error(e),
            Ok(c) => {
                if !self.engine_ready() || !self.issue_is_current(&c.revision) {
                    let _ = std::fs::remove_dir_all(c.stage);
                    self.delivery_error("设计已更改，已丢弃过期结果".into());
                    return true;
                }
                let root = c.summary.out_dir.parent().unwrap();
                if root.exists() {
                    let _ = std::fs::remove_dir_all(c.stage);
                    self.delivery_error("目标版本已经存在，未覆盖".into());
                    return true;
                }
                if let Err(e) = std::fs::rename(&c.stage, root) {
                    let _ = std::fs::remove_dir_all(c.stage);
                    self.delivery_error(e.to_string());
                    return true;
                }
                if let Some(scope) = self.delivery.scope.take() {
                    self.exporting_in_progress = false;
                    let path = c.summary.archive.as_ref().map(|(path,_)| path).unwrap_or(&c.summary.manifest_path);
                    let detail = c.summary.issues.join("、");
                    self.sub_editor.message = format!("子系统零件 {} 件 · {} · {} · {}",
                        scope.members.len(), c.reason, detail, path.display());
                    self.push_receipt(self.sub_editor.message.clone());
                    return true;
                }
                self.exported_fingerprint = c.revision;
                self.exporting_in_progress = false;
                self.last_delivery = Some(c.summary);
                if std::env::var_os("SOLID_CAPTURE_ROOT").is_some() {
                    eprintln!("[studio-ready] issued");
                }
                self.delivery.manifest_sha = c.sha;
                self.delivery.summary = c.reason.clone();
                self.recompute_dirty_and_stale();
                self.status_toast = c.reason.clone();
                self.push_receipt(c.reason);
                if let Some(request) = self.delivery.dispatch_after_export.take() {
                    if request == PrintSelection::current(self) {
                        let _ = self.dispatch_to_printer_queue();
                    } else {
                        self.reject_print("零件或机型已更改，已取消下发 · 请重新选择打印件".into());
                    }
                }
            }
        }
        true
    }

    pub(super) fn handle_delivery_reply(&mut self, id: u64, tool: &str, ok: bool, v: &Value) -> bool {
        match tool {
            EXPORT => {
                if self.delivery.pending.as_ref().map(|p| p.id) != Some(id) {
                    return true;
                }
                let pending = self.delivery.pending.take().unwrap();
                if !ok || !self.issue_is_current(&pending.revision) {
                    let _ = std::fs::remove_dir_all(pending.stage);
                    self.delivery_error(if !ok {
                        v.to_string()
                    } else {
                        "设计已更改，结果过期".into()
                    });
                    return true;
                }
                let (tx, rx) = mpsc::channel();
                self.delivery.check = Some(rx);
                let report = v.clone();
                std::thread::spawn(move || {
                    let stage = pending.stage.clone();
                    let result = check(pending, report);
                    let failed = result.is_err();
                    if tx.send(result).is_err() || failed {
                        // On errors, pass the reason back before removing the private stage.
                        let _ = std::fs::remove_dir_all(&stage);
                    }
                    SignalToUI::set_ui_signal();
                });
            }
            PRINT => {
                if self.delivery.sending.as_ref().map(|s| s.id) != Some(id) {
                    return true;
                }
                let s = self.delivery.sending.take().unwrap();
                if !ok
                    || s.revision != self.engineering_fingerprint()
                    || v["status"] != "queued"
                    || v["effective_mode"] != "virtual_queue"
                    || v["fits_build_volume"] != true
                    || v["printer_profile"] != s.profile.id()
                    || v["file_path"] != json!(s.path)
                    || v["file_size_bytes"] != s.bytes
                    || v["queue_depth"].as_u64().unwrap_or(0) == 0
                    || v["job_id"].as_str().unwrap_or("").is_empty()
                {
                    let reason = format!(
                        "下发未确认 · {}",
                        v.to_string().chars().take(90).collect::<String>()
                    );
                    if !ok {
                        self.delivery_error(reason.clone());
                    }
                    self.reject_print(reason);
                } else {
                    match virtual_print::Receipt::check(&s, v) {
                        Ok(receipt) => self.delivery.bay.acknowledged(receipt),
                        Err(e) => {
                            self.reject_print(e);
                            return true;
                        }
                    }
                    self.printer_job = PrinterJobState {
                        job_id: v["job_id"].as_str().unwrap().to_owned(),
                        profile: s.profile,
                        file_label: s.path.file_name().unwrap().to_string_lossy().into_owned(),
                        file_path: s.path,
                        file_size_bytes: s.bytes,
                        status: "queued".into(),
                        active: false,
                        queue_depth: v["queue_depth"].as_u64().unwrap() as usize,
                        progress_pct: v["progress_pct"].as_f64().unwrap_or(0.) as f32,
                        est_duration_min: v["estimated_duration_min"].as_f64().unwrap_or(0.) as f32,
                        est_material_g: v["estimated_material_g"].as_f64().unwrap_or(0.) as f32,
                        layer_count: v["layer_count"].as_u64().unwrap_or(0) as u32,
                    };
                    self.printer_dispatch_ack = format!("虚拟队列已接收 {}", self.printer_job.job_id);
                    if std::env::var_os("SOLID_CAPTURE_ROOT").is_some() {
                        eprintln!("[studio-ready] queued");
                    }
                    self.push_receipt(self.printer_dispatch_ack.clone());
                }
            }
            _ => return false,
        }
        true
    }

    pub(super) fn delivery_interrupted(&mut self) {
        if self.delivery.sending.take().is_some() {
            self.reject_print("连接中断，下发未确认".into());
        }
        if self.exporting_in_progress || self.last_delivery.is_some() {
            self.delivery_error("引擎中断，请重新校验".into());
        }
    }

    fn reject_print(&mut self, msg: String) {
        self.delivery.bay = Default::default();
        self.printer_dispatch_ack = msg.clone();
        self.printer_job = PrinterJobState {
            status: "rejected".into(),
            ..Default::default()
        };
        self.push_receipt(msg);
    }

    pub fn set_printer_profile(&mut self, profile: PrinterProfile) {
        if self.printer_profile == profile || self.delivery.sending.is_some() {
            return;
        }
        if self.printer_job.active {
            self.push_receipt("请先结束当前虚拟演练，再更换机型");
            return;
        }
        self.push_undo_snapshot();
        self.delivery.bay = Default::default();
        self.printer_profile = profile;
        self.process_settings_changed(ProcessKind::Fdm);
        if self.top_stage == TopStage::Adapt && self.adapt_process == AdaptProcess::Fdm {
            self.dispatch_fdm_slice_for_active_part();
        }
        self.printer_job = PrinterJobState::default();
        self.printer_dispatch_ack = "待下发".into();
        self.recompute_dirty_and_stale();
        self.push_receipt(format!("虚拟打印机：{}", profile.display_name()));
    }

    pub fn dispatch_to_printer_queue(&mut self) -> Result<(), String> {
        if self.delivery.scope.is_some() { return Err("子系统校验期间不能下发整机任务".into()); }
        if self.saving() { return Err("请等待保存确认后再下发".into()); }
        if self.printer_job.active {
            return Err("请先结束当前虚拟演练".into());
        }
        if self.delivery.sending.is_some() {
            return Err("正在等待队列回执".into());
        }
        if self.exporting_in_progress {
            if self.delivery.dispatch_after_export.is_some() {
                return Err("当前下发请求正在等待校验".into());
            }
            self.delivery.dispatch_after_export = Some(PrintSelection::current(self));
            self.printer_dispatch_ack = "等待当前版本校验".into();
            return Ok(());
        }
        let result = self.send_print();
        if let Err(ref e) = result {
            self.reject_print(e.clone());
        }
        result
    }

    fn send_print(&mut self) -> Result<(), String> {
        let (allowed, why) = self.can_release_production_pack();
        if !allowed {
            return Err(why);
        }
        if !self.octos_bridge.has_tool(PRINT) {
            return Err("引擎缺少打印校验服务".into());
        }
        let source = self.graph.as_ref().ok_or("模型未就绪")?.source_path.clone();
        if crate::cad_loader::source_digest(Path::new(&source)).ok().as_ref()
            != Some(&self.workspace.source_sha256)
        {
            self.delivery_error("源文件或引用网格已更改".into());
            return Err("请重新载入、确认模型并生成交付包".into());
        }
        let d = self.last_delivery.as_ref().ok_or("请先生成交付包")?;
        let profile = self.printer_profile;
        if profile.is_sla() {
            return Err("树脂支撑模型仅供检查，未验证设备兼容性，不能加入打印队列".into());
        }
        if !d
            .archive
            .as_ref()
            .is_some_and(|(path, sha)| file_digest(path).ok().as_ref() == Some(sha))
        {
            self.delivery_error("交付 ZIP 不存在或已更改".into());
            return Err("请重新生成交付包".into());
        }
        let (m, sha) = match release_index::read_manifest(&d.manifest_path) {
            Ok(record) => record,
            Err(e) => {
                self.delivery_error(format!("清单不可读 · {e}"));
                return Err("清单不可读".into());
            }
        };
        if sha != self.delivery.manifest_sha {
            self.delivery_error("交付清单已更改".into());
            return Err("交付清单已更改".into());
        }
        let part = self
            .workspace
            .part_map
            .get(&self.selected_part_id)
            .ok_or("请选择匹配的打印件")?;
        // A mixed package can contain just one program. It still belongs to
        // one named FDM member, even when the user is viewing a CNC drawing.
        if m["part_processes"].get(part.as_str()).and_then(Value::as_str) != Some("fdm") {
            return Err("请先选中要下发的打印件".into());
        }
        let expected = format!("02_fdm/{}.gcode", solid_domain::delivery_slug(part));
        let f = m["files"]
            .as_array()
            .ok_or("缺少文件")?
            .iter()
            .find(|f| {
                f["category"] == "fdm"
                    && f["format"] == "GCODE"
                    && f["validated"] == true
                    && f["relative_path"] == expected
            })
            .ok_or("当前交付包没有与选中打印件匹配的已校验文件")?;
        let path = d.out_dir.join(f["relative_path"].as_str().ok_or("缺少文件名")?);
        let bytes = f["size_bytes"].as_u64().ok_or("文件大小无效")?;
        let digest = f["sha256"].as_str().ok_or("缺少文件摘要")?.to_owned();
        let previous_count = virtual_print::queue_rows()?.len();
        let db = paths::print_bay_dir().join("jobs.json");
        let args = json!({"file_path":path,"mode":"virtual_queue","printer_profile":profile.id(),
            "jobs_db_path":db,"manifest_path":d.manifest_path,"manifest_sha256":self.delivery.manifest_sha,
            "revision":self.exported_fingerprint});
        let id = self.octos_bridge.call_mcp_tool(PRINT, &args.to_string());
        self.delivery.bay = Default::default();
        self.delivery.sending = Some(Sending {
            id,
            path,
            bytes,
            profile,
            revision: self.exported_fingerprint.clone(),
            digest,
            previous_count,
        });
        self.printer_job = PrinterJobState {
            status: "pending".into(),
            ..Default::default()
        };
        self.printer_dispatch_ack = "等待引擎核对文件和机型".into();
        Ok(())
    }
}
