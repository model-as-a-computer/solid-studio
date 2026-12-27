use super::*;

pub(super) fn structural(p: &Pending, study: &Value, gate: &Value) -> Result<(), String> {
    use solid_moldflow::mechanics::Programs;
    let w = &p.input["workspace"];
    let make = p
        .approved
        .iter()
        .filter(|(_, p)| p.assigned_process.wire_key() != "standard_hardware")
        .map(|(k, _)| k.as_str())
        .collect::<BTreeSet<_>>();
    let members = study["members"].as_object().ok_or("无静载记录")?;
    let errors = study["errors"].as_object().ok_or("无静载错误记录")?;
    let ok = study["complete"] == true && study["passed"] == true;
    if gate["structural_passed"] != ok
        || gate["structural_risks"] != study["risks"]
        || gate["structural_errors"] != study["errors"]
        || study["complete"] != errors.is_empty()
        || study["passed"]
            != (errors.is_empty() && study["risks"].as_array().is_some_and(|r| r.is_empty()))
    {
        return Err("静载记录与门禁不符".into());
    }
    if make.is_empty() {
        return if study["not_applicable"] == true && members.is_empty() && ok {
            Ok(())
        } else {
            Err("全外购件无需静载报告".into())
        };
    }
    let programs =
        |v: &Value| serde_json::from_value::<Programs>(v.clone()).map_err(|e| e.to_string());
    let declared = programs(&w["settings"]["mechanical_by_part"])?;
    if members.len() + errors.len() != make.len()
        || members
            .keys()
            .chain(errors.keys())
            .map(String::as_str)
            .collect::<BTreeSet<_>>()
            != make
        || declared.keys().map(String::as_str).ne(make.iter().copied())
        || programs(&study["mechanical_by_part"])? != declared
        || study["revision"] != p.revision
        || study["source_sha256"] != w["source_sha256"]
        || study["target_fos"] != w["settings"]["goal"]["target_safety"]
        || study["load_n"]
            .as_f64()
            .is_none_or(|n| (n - w["load_kg"].as_f64().unwrap_or(0.) * 9.81).abs() > 1e-6)
    {
        return Err("静载条件、零件集合或版本不符".into());
    }
    let mut risks = BTreeSet::new();
    for (id, row) in members {
        let result = &row["result"];
        let field: solid_domain::FeaLoadReport =
            serde_json::from_value(result.clone()).map_err(|e| e.to_string())?;
        let spec = &declared[id];
        let proc = p.approved[id].assigned_process.wire_key();
        let span = p.approved[id].metrics.bbox_size_mm.map(f64::from);
        let material = spec
            .materials
            .structural(solid_domain::ProcessKind::from_str_loose(proc).ok_or("未知工艺")?)?;
        if field.part_id != *id
            || !spec
                .boundary
                .matches_field(&spatial::triangles(&p.approved[id])?, &field)
            || !field.valid_strength(proc, span, spec.boundary.fdm_orientation_deg)
            || field.material_id != material.material_id
            || (field.yield_mpa - material.yield_mpa).abs() > 1e-6
            || (field.modulus_mpa - material.modulus_mpa).abs() > 1e-6
            || field.load_axis != spec.boundary.force_axis
            || field.deflection_limit_mm != Some(spec.boundary.max_deflection_mm)
            || study["target_fos"] != field.target_fos
            || field.pcg_residual > 1e-5
            || field.pcg_iterations == 0
            || field.hex_element_count == 0
            || (field.verdict == "PASS")
                != (field.min_fos >= field.target_fos
                    && field.max_disp_mm <= spec.boundary.max_deflection_mm)
        {
            return Err(format!("{id} · 层间参数、受力条件或变形证据与模型不符"));
        }
        if row["process"] != p.approved[id].assigned_process.wire_key()
            || result["load_n"]
                .as_f64()
                .is_none_or(|n| (n - study["load_n"].as_f64().unwrap_or(0.)).abs() > 1e-5)
            || !result["verdict"].is_string()
        {
            return Err(format!("{id} · 静载载荷或材料工艺不符"));
        }
        if result["verdict"] != "PASS" {
            risks.insert(id.clone());
        }
    }
    expected_set(&study["risks"], &risks, "静载")
}

pub(super) fn datum_receipts(
    pending: &Pending,
    datum: &Value,
    files: &[Value],
    gate: &Value,
) -> Result<(), String> {
    let records = datum["records"].as_object().ok_or("缺少基准测量表")?;
    let mut count = 0;
    for (id, record) in records {
        let member = pending.approved.get(id).ok_or("基准测量指向其他零件")?;
        let process = member.assigned_process.wire_key();
        let format = match process {
            "mold" | "cnc" => "STEP",
            "fdm" => "SBD1",
            "sls_mjf" => "3MF",
            _ => return Err(format!("{id} · 该工艺没有可复测的基准文件")),
        };
        if !files.iter().any(|f| {
            f["format"] == format
                && f["category"] == process
                && f["relative_path"] == record["artifact"]
        }) {
            return Err(format!("{id} · 缺少基准实测所用的交付文件"));
        }
        let values = record["measurements"].as_array().ok_or("缺少尺寸读数")?;
        for row in values {
            if row.get("zone").is_some() {
                if row["zone"].is_object() {
                    continue;
                }
                return Err("无效的标注区域".into());
            }
            let target = row["expected_mm"].as_f64().ok_or("基准缺少目标尺寸")?;
            if let Some(delta) = row.get("signed_displacement_mm") {
                let origin = row["original_mm"].as_f64().ok_or("补偿缺少原尺寸")?;
                if delta
                    .as_f64()
                    .is_none_or(|d| (target - origin - d).abs() > 1e-6)
                    || row["rule"].as_str().is_none_or(str::is_empty)
                {
                    return Err(format!("{id} · 让位量与尺寸不符"));
                }
            } else if row["observed_mm"]
                .as_f64()
                .is_none_or(|v| (target - v).abs() > 0.002)
            {
                return Err(format!("{id} · 基准尺寸超差或缺少实测"));
            }
        }
        count += values.len();
    }
    let hooks: Vec<solid_domain::SnapWindow> =
        serde_json::from_value(datum["snap_windows"].clone()).map_err(|_| "缺少卡扣配对记录")?;
    if datum["revision"] != pending.revision
        || datum["scope"] != "digital_geometry_only"
        || datum["units"] != "mm"
        || datum["measured"] != count
        || gate["features_measured"] != count
        || !datum["errors"].is_array()
        || !datum["nominal_features"].is_array()
        || hooks.iter().any(|s| {
            !s.valid()
                || !pending.approved.contains_key(&s.part_id)
                || !pending.approved.contains_key(&s.receiver_id)
        })
    {
        return Err("基准测量与当前版本不一致".into());
    }
    Ok(())
}
