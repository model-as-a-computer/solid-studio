use super::*;

const COLUMNS:&str="unit_name,indivisible_lock,part_count,process,material,qty_50_cny,qty_200_cny,qty_1000_cny,qty_5000_cny,mold_capex_cny,lead_time_days,batch_qty,current_unit_cny,part_ids,unit_id,scope";

fn material<'a>(process: &str, id: &str, w: &'a Value) -> Result<(&'a str, u32), String> {
    Ok(match process {
        "cnc" => ("Al 6061-T6", 7),
        "mold" => (
            solid_domain::resins::mold_grade(
                w["settings"]["resin"].as_str().ok_or("注塑缺少材料")?,
            )
            .ok_or("未登记树脂")?
            .grade_code,
            14,
        ),
        "fdm" => (w["fdm"]["filament"].as_str().ok_or("FDM 缺少耗材")?, 3),
        "sla" => ("Tough 2000 Resin", 4),
        "sls_mjf" => (
            w["settings"]["powder_materials"][id]
                .as_str()
                .ok_or("缺少粉材")?,
            4,
        ),
        "standard_hardware" => ("", 2),
        _ => return Err("交付存在未知工艺".into()),
    })
}

fn amount(
    ids: &[String],
    approved: &BTreeMap<String, PartNode>,
    combined: bool,
    qty: u64,
) -> Result<(f64, f64), String> {
    // The graph still holds the original cost options, the signed gate
    // selection and tool life. Do not use unit totals from the reply.
    let (mut unit, mut tool) = (0., 0.);
    for id in ids {
        let p = approved.get(id).ok_or("清单包含未知零件")?;
        let (price, capex) = p.price_at(p.assigned_process, qty as f64, combined);
        if !price.is_finite() || !capex.is_finite() || price < 0. || capex < 0. {
            return Err(format!("{id} · 非法报价"));
        }
        unit += (price * 100.).round();
        tool += (capex * 100.).round();
    }
    Ok((unit / 100., tool / 100.))
}

use solid_domain::procurement::text_cell as csv;

pub(super) fn bom(
    payload: &Path,
    p: &Pending,
    m: &Value,
    gates: &[Value],
    file: &str,
) -> Result<(), String> {
    let inspection = m["inspection_only"] == true;
    let qty = m["batch_qty"]
        .as_u64()
        .filter(|n| *n > 0)
        .ok_or("未指定订单数量")?;
    let w = &p.input["workspace"];
    let specs = solid_domain::procurement::read(&w["settings"])?;
    solid_domain::procurement::validate(&specs, |id| {
        p.approved.get(id).is_some_and(PartNode::is_purchased)
    })?;
    let missing_specs = p
        .approved
        .iter()
        .filter(|(id, part)| part.is_purchased() && !specs.contains_key(*id))
        .map(|(id, _)| id)
        .collect::<Vec<_>>();
    let unpriced: BTreeSet<_> = p
        .approved
        .iter()
        .filter(|(_, p)| !p.metrics.printable_solid())
        .map(|(id, _)| id.to_string())
        .collect();
    // Previous complete packages had no unpriced-member field.
    let recorded: Vec<String> = m
        .get("unpriced_part_ids")
        .cloned()
        .map(serde_json::from_value)
        .transpose()
        .map_err(|e| format!("无法核对待估零件 {e}"))?
        .unwrap_or_default();
    if inspection == unpriced.is_empty()
        || recorded.len() != unpriced.len()
        || unpriced
            .iter()
            .any(|id| w["settings"]["quotes"].get(id).is_some())
        || recorded.into_iter().collect::<BTreeSet<_>>() != unpriced
    {
        return Err("待估零件清单或报价范围不一致".into());
    }
    let units: Vec<ManufacturingUnit> =
        serde_json::from_value(m["units"].clone()).map_err(|e| e.to_string())?;
    let n = units.len();
    let mut issued = units
        .into_iter()
        .map(|u| (u.unit_id.clone(), u))
        .collect::<BTreeMap<_, _>>();
    if n == 0 || issued.len() != n {
        return Err("空清单或单元编号重复".into());
    }
    let mut all = BTreeSet::new();
    let mut confirmed = BTreeSet::new();
    let mut rows = vec![format!("\u{feff}{COLUMNS}")];
    for source in w["units"].as_array().ok_or("缺少制造单元")? {
        let uid = source["id"].as_str().ok_or("缺失单元编号")?;
        let locked = source["locked"].as_bool().ok_or("缺少锁定状态")?;
        let mut split = BTreeMap::<(&str, &str), BTreeSet<&str>>::new();
        for member in source["members"].as_array().ok_or("缺少零件清单")? {
            let id = member.as_str().ok_or("无效零件")?;
            let part = p.approved.get(id).ok_or("无对应零件")?;
            let process = part.assigned_process.wire_key();
            if !all.insert(id)
                || id.contains('|')
                || m["part_processes"][id] != process
                || part.unit_id != uid
            {
                return Err(format!("{id} · 工艺或单元与桌面记录不同"));
            }
            if part.decision_state == DecisionState::Committed {
                confirmed.insert(id);
            }
            let grade = if process == "sls_mjf" {
                material(process, id, w)?.0
            } else {
                ""
            };
            split.entry((process, grade)).or_default().insert(id);
        }
        if split.is_empty() || locked && split.len() > 1 {
            return Err(format!("{uid} · 单元缺少零件或需要拆分锁组"));
        }
        let grouped = split.len() > 1;
        for ((process, grade), members) in split {
            let key = if !grouped {
                uid.to_owned()
            } else if grade.is_empty() {
                format!("{uid}-{process}")
            } else {
                format!("{uid}-{process}-{grade}")
            };
            let u = issued
                .remove(&key)
                .ok_or_else(|| format!("缺少单元 {key}"))?;
            let signed = members.intersection(&confirmed).count();
            let count = members.len();
            if source["label"] != u.display_name
                || u.locked_indivisible != locked
                || u.process.as_str() != process
                || u.part_ids.len() != count
                || u.part_ids
                    .iter()
                    .map(String::as_str)
                    .collect::<BTreeSet<_>>()
                    != members
                || u.total_count != count
                || u.committed_count != signed
                || u.deliverable_ready != (!inspection && signed == count)
            {
                return Err(format!("{key} · 采购单元、数量或确认状态不符"));
            }
            let (mat, lead) = material(process, &u.part_ids[0], w)?;
            let hardware;
            let mat = if process == "standard_hardware" {
                hardware = solid_domain::procurement::description(&u.part_ids, &specs);
                hardware.as_str()
            } else {
                mat
            };
            let quote = |q| amount(&u.part_ids, &p.approved, locked && count > 1, q);
            let (current, capex) = quote(qty)?;
            if (u.unit_cost_cny - current).abs() > 1e-6 || (u.tooling_cost_cny - capex).abs() > 1e-6
            {
                return Err(format!("{key} · 报价或开模成本不同"));
            }
            let mut fields = vec![
                csv(&u.display_name),
                locked.to_string(),
                count.to_string(),
                process.to_owned(),
                csv(mat),
            ];
            let amount = |v: f64| {
                if inspection {
                    String::new()
                } else {
                    format!("{v:.2}")
                }
            };
            for q in [50, 200, 1000, 5000] {
                fields.push(amount(quote(q)?.0))
            }
            fields.extend([
                amount(capex),
                if inspection {
                    String::new()
                } else {
                    lead.to_string()
                },
                qty.to_string(),
                amount(current),
                csv(&u.part_ids.join("|")),
                csv(&key),
                if inspection {
                    "inspection_only".into()
                } else {
                    "cost_estimate".into()
                },
            ]);
            rows.push(fields.join(","));
        }
    }
    let bytes = fs::read(payload.join(file)).map_err(|e| e.to_string())?;
    if !issued.is_empty()
        || all.len() != p.approved.len()
        || gates[0]["passed"] != missing_specs.is_empty()
        || gates[0]["missing_purchase_specs"] != json!(missing_specs)
        || bytes != format!("{}\n", rows.join("\n")).as_bytes()
    {
        return Err("采购清单、档位单价、材料或合计与当前版本不符".into());
    }
    let pending = all.len() - confirmed.len();
    let ids: Vec<String> =
        serde_json::from_value(w["committed"].clone()).map_err(|e| e.to_string())?;
    if ids.len() != confirmed.len()
        || ids.iter().map(String::as_str).collect::<BTreeSet<_>>() != confirmed
        || gates[1]["passed"] != (pending == 0)
        || gates[1]["pending_parts"] != pending
        || m["pending_parts"] != pending
    {
        return Err("工艺签核总数与当前版本不符".into());
    }
    Ok(())
}
