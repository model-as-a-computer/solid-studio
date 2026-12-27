use super::*;

pub(super) fn unit_quote(
    unit_parts: &[&PartNode],
    unit: &solid_domain::ManufacturingUnit,
    rates: &serde_json::Value,
    qty: u32,
) -> (f64, f64, u32) {
    let process = unit.process;
    let mut u_cost = 0.0_f64;
    let mut capex = 0.0_f64;
    for p in unit_parts {
        if !p.metrics.printable_solid() {
            continue;
        }
        if let Some((price, tool)) = release::quoted_price(rates, &p.part_id, process, qty) {
            u_cost += price;
            capex += tool;
            continue;
        }
        let (_, opts) = quote_for_unit(&p.metrics, qty, p.steel_tool(), unit.shares_tool());
        if let Some(opt) = opts.iter().find(|o| o.process == process) {
            u_cost += opt.unit_cost_cny;
            capex += opt.tooling_cost_cny;
        }
    }
    let lead = match process {
        ProcessKind::Mold => 14,
        ProcessKind::Cnc => 7,
        ProcessKind::SlsMjf => 4,
        ProcessKind::Sla => 4,
        ProcessKind::Fdm => 3,
        ProcessKind::StandardHardware => 2,
    };
    (round2(u_cost), round2(capex), lead)
}

pub(super) fn write_procurement_bom_csv(
    asm: &AssemblyGraph,
    specs: &solid_domain::procurement::Specifications,
    mold_resin: &str,
    filament: &str,
    revision: Option<&Revision>,
    rates: &serde_json::Value,
    inspect_only: bool,
    out_path: &Path,
) -> Result<usize, String> {
    let part_map: HashMap<&str, &PartNode> =
        asm.parts.iter().map(|p| (p.part_id.as_str(), p)).collect();
    // UTF-8 BOM prefix (`\u{FEFF}`) for clean Chinese display in Microsoft Excel & WPS
    let mut csv = String::from(
        "\u{FEFF}unit_name,indivisible_lock,part_count,process,material,qty_50_cny,qty_200_cny,qty_1000_cny,qty_5000_cny,mold_capex_cny,lead_time_days,batch_qty,current_unit_cny,part_ids,unit_id,scope\n",
    );
    let mut row_count = 0usize;
    for unit in &asm.units {
        if unit.part_ids.is_empty() {
            continue;
        }
        let unit_parts: Vec<&PartNode> = unit
            .part_ids
            .iter()
            .filter_map(|pid| part_map.get(pid.as_str()).copied())
            .collect();

        let quote_at = |qty: u32| -> (f64, f64, u32) { unit_quote(&unit_parts, unit, rates, qty) };

        let (c50, _, _) = quote_at(50);
        let (c200, _, lead_days) = quote_at(200);
        let (c1000, _, _) = quote_at(1000);
        let (c5000, _, _) = quote_at(5000);
        let hardware;
        let material = match unit.process {
            ProcessKind::Mold => mold_resin,
            ProcessKind::Cnc => "Al 6061-T6",
            ProcessKind::SlsMjf => release::powder_grade(revision, &unit.part_ids[0]),
            ProcessKind::Fdm => filament,
            ProcessKind::Sla => "Tough 2000 Resin",
            ProcessKind::StandardHardware => {
                hardware = solid_domain::procurement::description(&unit.part_ids, specs);
                &hardware
            }
        };
        use solid_domain::procurement::text_cell;
        let safe_name = text_cell(&unit.display_name);
        let ids = text_cell(&unit.part_ids.join("|"));
        let (current, capex, _) = quote_at(asm.batch_qty);
        let uid = text_cell(&unit.unit_id);
        let scope = if inspect_only {
            "inspection_only"
        } else {
            "cost_estimate"
        };
        // A geometry inspection is not a quote or a procurement schedule.
        let amount = |v: f64| {
            if inspect_only {
                String::new()
            } else {
                format!("{v:.2}")
            }
        };
        csv.push_str(&format!(
            "{},{},{},{},{},{},{},{},{},{},{},{},{},{},{},{}\n",
            safe_name,
            unit.locked_indivisible,
            unit_parts.len(),
            unit.process.as_str(),
            text_cell(material),
            amount(c50),
            amount(c200),
            amount(c1000),
            amount(c5000),
            amount(capex),
            if inspect_only {
                String::new()
            } else {
                lead_days.to_string()
            },
            asm.batch_qty,
            amount(current),
            ids,
            uid,
            scope
        ));
        row_count += 1;
    }
    std::fs::write(out_path, csv.as_bytes()).map_err(|e| e.to_string())?;
    Ok(row_count)
}
