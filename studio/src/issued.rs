//! Reconstruct delivery expectations from the desktop snapshot. An indexed
//! payload and a matching engine reply can still omit an entire process, or
//! describe different quantities. Run these checks before publishing a folder.
use super::{spatial, DecisionState, PartNode, Pending};
use serde_json::{json, Value};
use solid_domain::{delivery_slug, ManufacturingUnit};
use std::collections::{BTreeMap, BTreeSet};
use std::fs::{self, File};
use std::io::Read;
use std::path::Path;

const GUIDE: &str = "07_assembly/assembly_guide_a4.pdf";
const COLUMNS:&str="unit_name,indivisible_lock,part_count,process,material,qty_50_cny,qty_200_cny,qty_1000_cny,qty_5000_cny,mold_capex_cny,lead_time_days,batch_qty,current_unit_cny,part_ids,unit_id,scope";

fn read_json(path: &Path) -> Result<Value, String> {
    serde_json::from_reader(File::open(path).map_err(|e| e.to_string())?).map_err(|e| e.to_string())
}

fn material<'a>(process: &str, id: &str, w: &'a Value) -> Result<(&'a str, u32), String> {
    Ok(match process {
        "cnc" => ("Al 6061-T6", 7),
        "mold" => (
            solid_domain::resins::mold_grade(w["settings"]["resin"].as_str().ok_or("注塑缺少材料")?)
                .ok_or("未登记树脂")?
                .grade_code,
            14,
        ),
        "fdm" => (w["fdm"]["filament"].as_str().ok_or("FDM 缺少耗材")?, 3),
        "sla" => ("Tough 2000 Resin", 4),
        "sls_mjf" => (
            w["settings"]["powder_materials"][id].as_str().ok_or("缺少粉材")?,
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

fn csv(text: &str) -> String {
    format!("\"{}\"", text.replace('"', "\"\""))
}

fn bom(payload: &Path, p: &Pending, m: &Value, gates: &[Value], file: &str) -> Result<(), String> {
    let inspection = m["inspection_only"] == true;
    let qty = m["batch_qty"]
        .as_u64()
        .filter(|n| *n > 0)
        .ok_or("未指定订单数量")?;
    let w = &p.input["workspace"];
    let specs=solid_domain::procurement::read(&w["settings"])?;
    solid_domain::procurement::validate(&specs,|id|p.approved.get(id).is_some_and(PartNode::is_purchased))?;
    let missing_specs=p.approved.iter().filter(|(id,part)|part.is_purchased() && !specs.contains_key(*id))
        .map(|(id,_)|id).collect::<Vec<_>>();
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
            let u = issued.remove(&key).ok_or_else(|| format!("缺少单元 {key}"))?;
            let signed = members.intersection(&confirmed).count();
            let count = members.len();
            if source["label"] != u.display_name
                || u.locked_indivisible != locked
                || u.process.as_str() != process
                || u.part_ids.len() != count
                || u.part_ids.iter().map(String::as_str).collect::<BTreeSet<_>>() != members
                || u.total_count != count
                || u.committed_count != signed
                || u.deliverable_ready != (!inspection && signed == count)
            {
                return Err(format!("{key} · 采购单元、数量或确认状态不符"));
            }
            let (mat, lead) = material(process, &u.part_ids[0], w)?;
            let hardware;
            let mat=if process=="standard_hardware" {
                hardware=solid_domain::procurement::description(&u.part_ids,&specs);
                hardware.as_str()
            }else{mat};
            let quote = |q| amount(&u.part_ids, &p.approved, locked && count > 1, q);
            let (current, capex) = quote(qty)?;
            if (u.unit_cost_cny - current).abs() > 1e-6 || (u.tooling_cost_cny - capex).abs() > 1e-6 {
                return Err(format!("{key} · 报价或开模成本不同"));
            }
            let mut fields = vec![
                csv(&u.display_name),
                locked.to_string(),
                count.to_string(),
                process.to_owned(),
                csv(mat),
            ];
            for q in [50, 200, 1000, 5000] {
                fields.push(format!("{:.2}", quote(q)?.0))
            }
            fields.extend([
                format!("{capex:.2}"),
                lead.to_string(),
                qty.to_string(),
                format!("{current:.2}"),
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
    let ids: Vec<String> = serde_json::from_value(w["committed"].clone()).map_err(|e| e.to_string())?;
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

/// Consume every expected file exactly once. Only CNC and URDF have
/// their own dedicated readers in the parent module.
struct Inventory<'a> {
    root: &'a Path,
    remaining: BTreeMap<&'a str, &'a Value>,
}

impl<'a> Inventory<'a> {
    fn take(&mut self, relative: &str, category: &str, format: &str) -> Result<&'a Value, String> {
        let item = self
            .remaining
            .remove(relative)
            .ok_or_else(|| format!("交付清单缺少 {relative}"))?;
        if item["category"] != category || item["format"] != format || !item["validated"].is_boolean() {
            return Err(format!("交付分类或格式不符 · {relative}"));
        }
        Ok(item)
    }
    fn document(&mut self, relative: &str, category: &str, format: &str) -> Result<Value, String> {
        self.take(relative, category, format)?;
        read_json(&self.root.join(relative))
    }
    fn pdf(&mut self, relative: &str, category: &str, min_pages: usize) -> Result<bool, String> {
        let item = self.take(relative, category, "PDF")?;
        let bytes = fs::read(self.root.join(relative)).map_err(|e| e.to_string())?;
        let ok = solid_domain::drawing::validate_drawing_pdf(&bytes, min_pages);
        if item["validated"] != ok {
            return Err(format!("PDF 图纸页与校验结果不符 · {relative}"));
        }
        Ok(ok)
    }
    fn fdm(&mut self, id: &str, settings: &Value, profile: &Value, committed: bool) -> Result<(), String> {
        use sha2::{Digest, Sha256};
        let slug = delivery_slug(id);
        let base = format!("02_fdm/{slug}");
        let code = self.take(&format!("{base}.gcode"), "fdm", "GCODE")?;
        let archive = format!("{base}.gcode.3mf");
        let plate = self.take(&archive, "fdm", "GCODE_3MF")?;
        let raw = self.take(&format!("{base}.beads"), "fdm", "BEADS")?;
        let path = format!("{base}.sbd");
        let stream = self.take(&path, "fdm", "SBD1")?;
        let review = &settings["fdm_previews"][id];
        let mut h = [0u8; 48];
        File::open(self.root.join(&path))
            .and_then(|mut f| f.read_exact(&mut h))
            .map_err(|e| e.to_string())?;
        let word = |index: usize| u32::from_le_bytes(h[index..index + 4].try_into().unwrap());
        let (layers, moves) = (word(8), word(12));
        let layer = profile["layer_height_mm"].as_f64().ok_or("缺少层高")? as f32;
        let nozzle = profile["nozzle_mm"].as_f64().ok_or("缺少喷嘴直径")? as f32;
        if raw["sha256"] != stream["sha256"]
            || !h.starts_with(b"SBD1")
            || word(4) != 1
            || moves == 0
            || layers == 0
            || stream["size_bytes"] != 48 + 40 * moves as u64
            || word(16) != layer.to_bits()
            || word(20) != nozzle.to_bits()
            || (committed && review.is_null() && (stream["validated"] != false || code["validated"] != false))
            || !review.is_null()
                && (review["sha256"] != stream["sha256"]
                    || review["layers"] != layers
                    || review["moves"] != moves)
            || (raw["validated"] != stream["validated"] || code["validated"] != plate["validated"])
        {
            return Err(format!("{id} · FDM 轨迹与预览的层高、喷嘴或分段不符"));
        }
        let material = profile["filament"].as_str().ok_or("缺少耗材")?;
        let preset = solid_fab::filament(material)?;
        if plate["validated"] == true {
            let bytes = fs::read(self.root.join(&archive)).map_err(|e| e.to_string())?;
            if plate["sha256"] != format!("{:x}", Sha256::digest(&bytes)) {
                return Err(format!("{id} · 虚拟打印校验时 3MF 已更改"));
            }
            solid_fab::check_virtual_package(bytes, &slug, material, nozzle, layer)?;
        }
        let mut zip = open_archive(&self.root.join(&archive))?;
        let cfg: Value = serde_json::from_reader(
            zip.by_name("Metadata/project_settings.config")
                .map_err(|e| e.to_string())?
                .take(4 * 1024 * 1024),
        )
        .map_err(|e| e.to_string())?;
        for (name, expected) in [
            ("layer_height", format!("{layer:.2}")),
            ("nozzle_temperature_range_low", preset.hotend.to_owned()),
            ("nozzle_temperature_range_high", preset.hotend.to_owned()),
            ("nozzle_diameter", format!("{nozzle:.2}")),
            ("wall_loops", profile["wall_loops"].to_string()),
            (
                "sparse_infill_density",
                format!("{:.0}%", profile["infill_pct"].as_f64().ok_or("缺少填充率")?),
            ),
            (
                "sparse_infill_pattern",
                profile["infill_pattern"]
                    .as_str()
                    .ok_or("缺少填充方式")?
                    .to_owned(),
            ),
            (
                "filament_settings_id",
                profile["filament"].as_str().ok_or("缺少耗材")?.to_owned(),
            ),
            (
                "enable_support",
                if profile["support_enabled"] == true {
                    "1".to_owned()
                } else {
                    "0".to_owned()
                },
            ),
        ] {
            let actual = cfg[name].as_str().or_else(|| cfg[name].get(0)?.as_str());
            if actual != Some(expected.as_str()) {
                return Err(format!("{id} · 3MF 打印配置 {name} 不符"));
            }
        }
        let mut embedded = zip.by_name("Metadata/plate_1.gcode").map_err(|e| e.to_string())?;
        let mut hash = Sha256::new();
        if code["size_bytes"] != embedded.size()
            || std::io::copy(&mut embedded, &mut hash).map_err(|e| e.to_string())? != embedded.size()
            || code["sha256"] != format!("{:x}", hash.finalize())
        {
            return Err(format!("{id} · 归档的 G-code 与单独输出不一致"));
        }
        Ok(())
    }
}

fn open_archive(path: &Path) -> Result<zip::ZipArchive<File>, String> {
    let zip =
        zip::ZipArchive::new(File::open(path).map_err(|e| e.to_string())?).map_err(|e| e.to_string())?;
    if zip.file_names().collect::<BTreeSet<_>>().len() != zip.len() {
        return Err("3MF 含有重复文件名".into());
    }
    Ok(zip)
}

fn member<'a>(rows: &'a Value, id: &str) -> Result<&'a Value, String> {
    rows.as_array()
        .and_then(|v| v.iter().find(|r| r["part_id"] == id))
        .ok_or_else(|| format!("报告缺少零件 {id}"))
}

fn expected_set(list: &Value, ids: &BTreeSet<String>, key: &str) -> Result<(), String> {
    let rows = list.as_array().ok_or_else(|| format!("缺少 {key} 明细"))?;
    let actual = rows
        .iter()
        .filter_map(|v| v.as_str().or_else(|| v["part_id"].as_str()))
        .collect::<BTreeSet<_>>();
    if rows.len() != ids.len() || actual.iter().copied().ne(ids.iter().map(String::as_str)) {
        return Err(format!("制造复核清单 {key} 不符"));
    }
    Ok(())
}

impl Inventory<'_> {
    fn resin(&mut self, p: &Pending, gate: &Value, ids: &BTreeSet<String>) -> Result<(), String> {
        use solid_moldflow::sla_slicer::{read_sld1, SLD1_FLAG_TOP_DOWN_LASER};
        let reviews = &gate["sla_review"];
        expected_set(reviews, ids, "光固化")?;
        if ids.is_empty() {
            return Ok(());
        }
        let settings = &p.input["workspace"]["settings"];
        let laser = settings["sla_arch"] == "TopDownLaser";
        let arch = if laser { "top_down_laser" } else { "bottom_up_msla" };
        let tilt = match settings["sla_variant"].as_str() {
            Some("Flat0Solid") => 0.,
            Some("Tilt35Hollow") => 35.,
            Some("Tilt45Cosmetic") => 45.,
            _ => return Err("光固化方向无效".into()),
        };
        let hollow = tilt != 0. && settings["sla_hollow"] == true;
        let audit = self.document("05_sla/sla_dfm_audit.json", "sla", "JSON")?;
        let spec = self.document("05_sla/sla_exposure_spec.json", "sla", "JSON")?;
        if spec["status"] != "review_required"
            || spec["device_interoperability_verified"] != false
            || audit["part_count"] != ids.len()
            || [&spec, &audit].iter().any(|d| {
                d["batch_qty"] != p.input["batch_qty"]
                    || d["parts"].as_array().is_none_or(|v| v.len() != ids.len())
            })
        {
            return Err("光固化出件范围、设备复核状态或批量有误".into());
        }
        for id in ids {
            let report = member(&audit["parts"], id)?;
            let setup = member(&spec["parts"], id)?;
            let review = member(reviews, id)?;
            let preview = &settings["sla_previews"][id];
            let base = format!("05_sla/{}", delivery_slug(id));
            let stl = format!("{base}_supported.stl");
            let supported = self.take(&stl, "sla", "STL")?;
            let path = format!("{base}.sld");
            let data = self.take(&path, "sla", "SLD1")?;
            let stack = read_sld1(&self.root.join(&path))?;
            let count = stack.layers.len();
            let peak = stack.layers.iter().map(|l| l.area_cm2).fold(0., f32::max);
            let peak_layer = report["peak_layer"].as_u64().ok_or("缺少光固化峰层")? as usize;
            let approved = p.approved[id].decision_state == DecisionState::Committed;
            if count == 0
                || (stack.header.flags & SLD1_FLAG_TOP_DOWN_LASER != 0) != laser
                || (approved && preview.is_null() && data["validated"] != false)
                || !preview.is_null() && (preview["sha256"] != data["sha256"] || preview["layers"] != count)
                || setup["supported_stl"] != stl
                || setup["sld_slice_file"] != path
                || report["sld_file"] != path
                || supported["size_bytes"]
                    != 84
                        + 50 * setup["supported_triangles"]
                            .as_u64()
                            .filter(|n| *n <= u32::MAX as u64)
                            .ok_or("无支撑几何")?
                || report["sld_sha256"] != data["sha256"]
                || report["sld_size_bytes"] != data["size_bytes"]
                || setup["total_layers"] != count
                || report["physical_layer_count"] != count
                || report["sliced_layer_count"] != count
                || report["total_hatch_vectors"] != stack.hatches.len()
                || report["total_rle_rects"] != stack.rects.len()
                || report["peak_area_cm2"]
                    .as_f64()
                    .is_none_or(|v| (v - peak as f64).abs() > 1e-5)
                || stack.layers.get(peak_layer).is_none_or(|v| v.area_cm2 != peak)
                || report["peak_area_layer_1_based"] != peak_layer + 1
                || setup["drains_enabled"] != (hollow && settings["sla_drain"] == true)
                || report["drain_holes_mm"] != setup["drain_holes_mm"]
                || [&report, &setup].iter().any(|d| {
                    d["printer_arch"] != arch
                        || d["tilt_deg"].as_f64() != Some(tilt)
                        || d["hollow"] != hollow
                        || d["lattice"] != (hollow && settings["sla_lattice"] == true)
                        || d["layer_height_mm"]
                            .as_f64()
                            .is_none_or(|v| (v - stack.header.layer_height_mm as f64).abs() > 1e-6)
                })
                || review["printer_arch"] != arch
                || review["islands"] != report["island_count"]
                || review["trapped_sections"] != report["suction_cups_after_drain"]
            {
                return Err(format!("{id} · 光固化方向、层数据或设备参数不一致"));
            }
            let (mask, exposure) = if laser {
                (Value::Null, Value::Null)
            } else {
                let file = format!("{base}.ctb");
                self.take(&file, "sla", "CTB")?;
                let check = solid_moldflow::ctb::verify_ctb(&self.root.join(&file), &stack)?;
                // JSON numbers travel through serde_json's shortest decimal form.
                let bytes = serde_json::to_vec(&json!(check)).map_err(|e| e.to_string())?;
                let checked: Value = serde_json::from_slice(&bytes).map_err(|e| e.to_string())?;
                (json!(file), checked)
            };
            if report["ctb_file"] != mask
                || setup["ctb_slice_file"] != mask
                || report["ctb_readback"] != exposure
                || setup["exposure_profile"] != exposure
            {
                return Err(format!("{id} · 掩膜与实际曝光数据不一致"));
            }
        }
        Ok(())
    }
}

impl Inventory<'_> {
    fn powder(&mut self, p: &Pending, gate: &Value, ids: &BTreeSet<String>) -> Result<(), String> {
        use solid_moldflow::powder::{self, Tray};
        let mut found = BTreeSet::new();
        let mut review = BTreeSet::new();
        let mut trays = BTreeSet::new();
        if !ids.is_empty() {
            self.take("06_sls_mjf/sls_powder_escape_checklist.md", "sls_mjf", "MARKDOWN")?;
        }
        let paths = self
            .remaining
            .iter()
            .filter(|(_, f)| f["category"] == "sls_mjf")
            .map(|(&k, _)| k)
            .collect::<Vec<_>>();
        for path in paths {
            self.take(path, "sls_mjf", "3MF")?;
            let file = self.root.join(path);
            let mut zip = open_archive(&file)?;
            let tray: Tray = serde_json::from_reader(
                zip.by_name("Metadata/print_profile.json")
                    .map_err(|e| e.to_string())?
                    .take(8 * 1024 * 1024),
            )
            .map_err(|e| e.to_string())?;
            tray.validate()?;
            let tag = if tray.material == powder::GF {
                "pa12gf"
            } else {
                "pa12"
            };
            let objects = solid_ingest::assembly::read_powder_objects(&file).map_err(|e| e.to_string())?;
            if !trays.insert(tray.tray)
                || path != format!("06_sls_mjf/sls_mjf_{tag}_nested_{:03}.3mf", tray.tray)
                || objects.len() != tray.placements.len()
                || objects.is_empty()
            {
                return Err("粉末床构建箱编号或零件数量有误".into());
            }
            for (place, object) in tray.placements.iter().zip(objects) {
                let id = &place.part_id;
                if !ids.contains(id)
                    || !found.insert(id.clone())
                    || object.mesh.display_name != *id
                    || object.base_name != place.material
                    || p.input["workspace"]["settings"]["powder_materials"][id] != place.material
                    || (0..3).any(|k| (object.translation_mm[k] - place.translation_mm[k]).abs() > 1e-7)
                {
                    return Err(format!("{id} · 粉材、排布或成员与订单不符"));
                }
                let approved = spatial::triangles(&p.approved[id])?;
                let mesh = &object.mesh.triangles_mm;
                let mut lo = [f64::INFINITY; 3];
                let mut hi = [f64::NEG_INFINITY; 3];
                if mesh.len() != approved.len() {
                    return Err(format!("{id} · 粉末床三角面数量改变"));
                }
                for (a, b) in mesh.iter().flatten().zip(approved.iter().flatten()) {
                    for k in 0..3 {
                        if (a[k] - place.translation_mm[k] - b[k] as f64).abs() > 1e-6 {
                            return Err(format!("{id} · 粉末床零件位置或几何不符"));
                        }
                        lo[k] = lo[k].min(a[k]);
                        hi[k] = hi[k].max(a[k]);
                    }
                }
                if (0..3).any(|k| {
                    (lo[k] - place.bounds_min_mm[k]).abs() > 1e-6
                        || (hi[k] - place.bounds_max_mm[k]).abs() > 1e-6
                }) {
                    return Err(format!("{id} · 粉末床包络不符"));
                }
                powder::verify_screen(place, &object.untransformed_mm)?;
                if !place.powder_escape.clear() {
                    review.insert(id.clone());
                }
            }
        }
        if &found != ids || trays.iter().copied().ne(1..=trays.len()) {
            return Err("粉末床交付缺少构建箱或零件".into());
        }
        expected_set(&gate["powder_review"], &review, "清粉")
    }
}

impl Inventory<'_> {
    /// An OCCT operation lives in a unique edit directory. Resolve the
    /// directory from the indexed spec and require all of its sibling
    /// assets to have the exact hashes recorded by that operation.
    fn cavity(&mut self, folder: &str, id: &str, thermal: &Value, original: bool) -> Result<bool, String> {
        let mut specs = self.remaining.iter().filter(|(k, v)| {
            v["category"] == "mold"
                && v["format"] == "JSON"
                && k.strip_prefix(folder)
                    .is_some_and(|tail| tail.starts_with("edit-") && tail.matches('/').count() == 1)
        });
        let (&name, _) = specs.next().ok_or_else(|| format!("{id} · 注塑编辑记录缺失"))?;
        if specs.next().is_some() {
            return Err(format!("{id} · 重复的注塑编辑记录"));
        }
        let (dir, file) = name.rsplit_once('/').ok_or("注塑文件路径错误")?;
        let spec = self.document(name, "mold", "JSON")?;
        let input = if original {
            &thermal["source_step_sha256"]
        } else {
            &thermal["design_mesh_sha256"]
        };
        if input.as_str().is_none_or(|s| s.len() != 64)
            || spec["input_sha256"] != *input
            || spec["spec_json_path"] != file
            || spec["process"] != "mold"
            || spec["paths_relative_to"] != "spec_directory"
            || spec["geometry_backend"]
                != if original {
                    "occt_brep"
                } else {
                    "mesh_dfm_transform"
                }
            || spec["roundtrip_reread_ok"] != true
            || !spec["valid_solid"].is_boolean()
        {
            return Err(format!("{id} · 型腔来源或复测记录不一致"));
        }
        let verify_step = |file: &Path, entry: &Value| -> Result<bool, String> {
            if thermal["cavity_kernel"].is_null() && entry["validated"] == false {
                return Ok(false);
            }
            let measured = solid_geometry::draw::inspect(file)?;
            let reported: solid_geometry::draw::Inspection =
                serde_json::from_value(thermal["cavity_kernel"].clone()).map_err(|e| e.to_string())?;
            let has_source = if original {
                let src = serde_json::from_value::<solid_geometry::draw::Inspection>(
                    thermal["source_kernel"].clone(),
                );
                src.is_ok_and(|s| s.valid() && thermal["source_step_sha256"] == s.step_sha256)
            } else {
                true
            };
            if measured != reported
                || entry["sha256"] != measured.step_sha256
                || (entry["validated"] == true
                    && (!measured.valid() || !has_source || spec["valid_solid"] != true))
            {
                return Err(format!("{id} · 型腔拓扑、核验状态或 STEP 摘要不匹配"));
            }
            Ok(entry["validated"] == true)
        };
        let mut verified = false;
        for kind in ["stl", "meshbin", "step"] {
            let key = format!("output_{kind}");
            if kind == "step" && !original {
                if !spec["output_step_path"].is_null() {
                    return Err("网格重建误标为原始 STEP".into());
                }
                let key = format!("{folder}{}_mold_dfm.step", delivery_slug(id));
                let path = self.root.join(&key);
                verified = verify_step(&path, self.take(&key, "mold", "STEP")?)?;
                continue;
            }
            let path = spec[format!("{key}_path")]
                .as_str()
                .filter(|s| !s.contains('/') && s.ends_with(&format!(".{kind}")))
                .ok_or("型腔文件名与格式不符")?;
            let absolute = self.root.join(dir).join(path);
            let entry = self.take(&format!("{dir}/{path}"), "mold", &kind.to_uppercase())?;
            if kind == "step" {
                verified = verify_step(&absolute, entry)?;
            }
            if entry["sha256"] != spec[format!("{key}_sha256")]
                || entry["validated"] == true && spec["valid_solid"] != true
            {
                return Err(format!("{id} · 型腔文件与编辑记录不同"));
            }
        }
        Ok(verified)
    }
    fn molds(&mut self, p: &Pending, gate: &Value, ids: &BTreeSet<String>) -> Result<(), String> {
        use solid_domain::{PackingCoolingReport, UndercutEjectorReport, WarpageFeaReport};
        let settings = &p.input["workspace"]["settings"];
        let mut missing = BTreeSet::new();
        let mut no_gate = BTreeSet::new();
        let mut risks = BTreeSet::new();
        let mut first = 0;
        for id in ids {
            let slug = delivery_slug(id);
            let folder = if self
                .remaining
                .contains_key(format!("03_mold/{slug}_thermal.json").as_str())
            {
                first += 1;
                "03_mold/".to_owned()
            } else {
                format!("03_mold/{slug}/")
            };
            self.take(&format!("{folder}mold_dfm_report.md"), "mold", "MARKDOWN")?;
            self.take(&format!("{folder}mold_dfm_report.html"), "mold", "HTML")?;
            self.pdf(&format!("{folder}{slug}_mold_review.pdf"), "mold", 1)?;
            let thermal = self.document(&format!("{folder}{slug}_thermal.json"), "mold", "THERMAL")?;
            let original = thermal["geometry_basis"] == "source_step";
            if !original {
                missing.insert(id.clone());
            }
            let body_ok = self.cavity(&folder, id, &thermal, original)?;
            let selected = &settings["fill_jobs"][id];
            let layout = if settings["cooling"] == "StraightDrilled" {
                "straight"
            } else {
                "conformal"
            };
            let mut gate_clear = true;
            if selected.is_null() {
                no_gate.insert(id.clone());
            } else {
                let fill = self.document(&format!("{folder}{slug}_fill.json"), "mold", "FILL")?;
                let plan: solid_moldflow::surface_fill::Plan =
                    serde_json::from_value(selected.clone()).map_err(|e| e.to_string())?;
                let inputs: solid_domain::mold_inputs::MoldInputs =
                    serde_json::from_value(thermal["mold_inputs"].clone()).map_err(|e| e.to_string())?;
                let choices = fill["solutions"].as_array().ok_or("缺少充模对比")?;
                let pick = plan.layout.selected;
                let part = &p.approved[id];
                if fill["part_id"] != *id
                    || fill["batch_qty"] != p.input["batch_qty"]
                    || inputs.cavities != plan.cavities
                    || inputs.feed != plan.feed()
                    || thermal["packing"]["material_id"] != plan.material_id
                    || fill["mesh_sha256"] != selected["mesh_sha256"]
                    || fill["verified_volume_solve"] != false
                    || fill["amortized_unit_cny"].as_f64() != Some(part.active_unit_cost())
                    || fill["tooling_cny"].as_f64() != Some(part.active_tooling_cost())
                    || fill["cooling_layout"] != layout
                    || fill["mold_inputs"] != thermal["mold_inputs"]
                    || thermal["mold_inputs"]["feed"]["candidate"] != pick
                {
                    return Err(format!("{id} · 浇口、充模结果或报价不一致"));
                }
                let surface = solid_moldflow::surface_fill::Surface::new(spatial::triangles(part)?)?;
                surface
                    .verify_study(&fill, &plan, inputs.tool, layout == "conformal")
                    .map_err(|e| format!("{id} · {e}"))?;
                gate_clear = choices[pick]["metrics"]["warning"] == "";
            }
            let pack: PackingCoolingReport =
                serde_json::from_value(thermal["packing"].clone()).map_err(|e| e.to_string())?;
            let warp: WarpageFeaReport =
                serde_json::from_value(thermal["warpage"].clone()).map_err(|e| e.to_string())?;
            let pins: UndercutEjectorReport =
                serde_json::from_value(thermal["ejection"].clone()).map_err(|e| e.to_string())?;
            let cycle = if layout == "straight" {
                &pack.straight
            } else {
                &pack.conformal
            };
            let diameter = settings["ejector"].as_f64().ok_or("未指定顶针直径")?;
            let passed = gate_clear
                && pack.sink_mark_pass
                && warp.pass
                && warp.pcg_residual <= 1e-5
                && cycle.center_temperature_c <= cycle.ejection_temperature_c
                && pins.ejection_pass
                && !pins.ejector_pins.is_empty()
                && pins
                    .ejector_pins
                    .iter()
                    .all(|v| (v.dia_mm as f64 - diameter).abs() < 0.001);
            if !pack.complete() {
                return Err(format!("{id} · 保压与冷却估算记录不完整"));
            }
            if !warp.complete() {
                return Err(format!("{id} · 翘曲位移复核不完整"));
            }
            if !pins.complete() {
                return Err(format!("{id} · 顶出反力复核不完整"));
            }
            if pack.sink_layout != layout
                || warp.cooling_layout != layout
                || thermal["cooling_layout"] != layout
                || thermal["pin_diameter_mm"] != settings["ejector"]
                || thermal["part_id"] != *id
                || thermal["material_id"] != settings["resin"]
                || thermal["gate_selected"] != !selected.is_null()
                || thermal["passed"] != passed
                || thermal["mold_requirements_met"] != (passed && body_ok && original && !selected.is_null())
                || !["warpage", "packing", "ejection"]
                    .iter()
                    .all(|k| thermal[*k]["material_id"] == settings["resin"] && thermal[*k]["part_id"] == *id)
                || p.input["batch_qty"] != pack.batch_qty
                || thermal["packing"][layout]["thermal"] != thermal["warpage"]["thermal"]
            {
                return Err(format!("{id} · 注塑限值或独立热力复测不符"));
            }
            if !passed {
                risks.insert(id.clone());
            }
        }
        if first != usize::from(!ids.is_empty()) {
            return Err("注塑结果缺少主零件".into());
        }
        expected_set(&gate["mold_review"], &risks, "注塑")?;
        expected_set(&gate["mold_missing_gate"], &no_gate, "浇口")?;
        expected_set(&gate["mold_missing_source_step"], &missing, "源 STEP")
    }
}

fn structural(p: &Pending, study: &Value, gate: &Value) -> Result<(), String> {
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
        || study["passed"] != (errors.is_empty() && study["risks"].as_array().is_some_and(|r| r.is_empty()))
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
    let programs = |v: &Value| serde_json::from_value::<Programs>(v.clone()).map_err(|e| e.to_string());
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
                != (field.min_fos >= field.target_fos && field.max_disp_mm <= spec.boundary.max_deflection_mm)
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

fn datum_receipts(pending: &Pending, datum: &Value, files: &[Value], gate: &Value) -> Result<(), String> {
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
            f["format"] == format && f["category"] == process && f["relative_path"] == record["artifact"]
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
                if delta.as_f64().is_none_or(|d| (target - origin - d).abs() > 1e-6)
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

pub(super) fn verify(
    root: &Path,
    p: &Pending,
    m: &Value,
    report: &Value,
    files: &[Value],
    gates: &[Value],
) -> Result<(), String> {
    let labels = [
        "bom_closed_sum",
        "parts_committed",
        "datum_locks_verified",
        "fit_motion_and_yield",
        "process_outputs_complete",
        "assembly_guide_pdf_valid",
        "all_deliverables_validated",
        "manifest_100pct_indexed",
    ];
    if m["schema_version"] != "3.0"
        || m["release_gates_total"] != 8
        || report["release_gates_total"] != 8
        || report["assembly_name"] != m["assembly_name"]
        || report["total_files"] != files.len()
        || gates.len() != labels.len()
        || gates.iter().zip(labels).any(|(g, name)| g["name"] != name)
        || gates[7]["passed"] != true
        || files.iter().any(|f| !f["validated"].is_boolean())
    {
        return Err("交付索引、校验项或版本号不一致".into());
    }
    for (key, category, format) in [
        ("fdm_gcode_count", "fdm", "GCODE"),
        ("mold_asset_count", "mold", ""),
        ("cnc_nc_count", "cnc", "NC"),
        ("cnc_drawing_pdf_count", "cnc", "PDF"),
        ("sla_supported_stl_count", "sla", "STL"),
        ("sla_ctb_count", "sla", "CTB"),
        ("sls_3mf_count", "sls_mjf", "3MF"),
    ] {
        if report[key]
            != files
                .iter()
                .filter(|f| f["category"] == category && (format.is_empty() || f["format"] == format))
                .count()
        {
            return Err(format!("{category} 回执数量与交付清单不同"));
        }
    }
    let inspection = m["inspection_only"] == true;
    let mut inv = Inventory {
        root,
        remaining: BTreeMap::new(),
    };
    for file in files {
        if file["category"] == "cnc"
            || matches!(
                file["format"].as_str(),
                Some("URDF" | "URDF_ASSET" | "KINEMATICS" | "ACCEPTANCE")
            )
        {
            continue;
        }
        let key = file["relative_path"].as_str().ok_or("缺少文件名")?;
        if inv.remaining.insert(key, file).is_some() {
            return Err("清单包含重复文件".into());
        }
    }
    let csv = if inspection {
        "01_bom/inspection_only.csv"
    } else {
        "01_bom/procurement_bom.csv"
    };
    inv.take(csv, "bom", "CSV")?;
    bom(root, p, m, gates, csv)?;
    use solid_ingest::assembly::guide::Plan;
    let plan = Plan::read(&p.source, p.approved.keys().cloned())?;
    let guide_ok = inv.pdf(GUIDE, "assembly", p.approved.len() + plan.extra_pages())?;
    let guide = fs::read(root.join(GUIDE)).map_err(|e| e.to_string())?;
    if gates[5]["sequence"] != json!(plan)
        || gates[5]["sequence_sha256"] != plan.digest()?
        || gates[5]["operations"] != plan.extra_pages()
        || !plan.matches(&guide, |id| {
            Some(Plan::part_tag(
                id,
                p.approved.get(id)?.assigned_process.wire_key(),
                m["geometry"][id]["slice_mesh_sha256"].as_str()?,
            ))
        })
    {
        return Err("A4 图册装配顺序、关节或图纸网格不匹配".into());
    }
    if gates[5]["passed"] != guide_ok
        || report["assembly_guide_pdf_path"] != json!(root.join(GUIDE))
        || report["bom_csv_path"] != json!(root.join(csv))
    {
        return Err("图册或采购清单路径与回执不符".into());
    }
    let gate = &gates[4];
    inv.take("07_assembly/fit_and_motion.json", "assembly", "FIT")?;
    let load = inv.document("07_assembly/member_static_load.json", "assembly", "STRUCTURAL")?;
    structural(p, &load, gate)?;
    let datum = inv.document("07_assembly/datum_measurements.json", "assembly", "DATUM")?;
    datum_receipts(p, &datum, files, &gates[2])?;
    let settings = &p.input["workspace"]["settings"];
    let pending = settings["wall_recipes"]
        .as_object()
        .is_some_and(|r| !r.is_empty());
    if gates[2]["features_measured"] != datum["measured"]
        || gates[2]["details"] != datum["errors"]
        || gates[2]["wall_changes_pending"] != pending
        || datum["passed"] != datum["errors"].as_array().is_some_and(|v| v.is_empty())
        || gates[2]["passed"] != (!inspection && !pending && datum["passed"] == true)
    {
        return Err("基准实测、调整或版本不符".into());
    }
    let mut mold = BTreeSet::new();
    let mut sla = BTreeSet::new();
    let mut powder = BTreeSet::new();
    for (id, part) in &p.approved {
        let mesh = spatial::triangles(part)?;
        if m["geometry"][id]["slice_mesh_sha256"] != solid_geometry::dfm::digest(&mesh)
            || m["geometry"][id]["triangles"] != mesh.len()
        {
            return Err(format!("{id} · 输出网格与桌面版本不一致"));
        }
        if inspection {
            continue;
        }
        match part.assigned_process.wire_key() {
            "mold" => {
                mold.insert(id.clone());
            }
            "sla" => {
                sla.insert(id.clone());
            }
            "sls_mjf" => {
                powder.insert(id.clone());
            }
            "fdm" => {
                inv.fdm(
                    id,
                    settings,
                    &p.input["workspace"]["fdm"],
                    part.decision_state == DecisionState::Committed,
                )?;
                let reference = format!("07_assembly/inspection/{}.stl", delivery_slug(id));
                if inv.remaining.contains_key(reference.as_str()) || !datum["records"][id].is_null() {
                    let item = inv.take(&reference, "assembly", "REFERENCE_STL")?;
                    if item["size_bytes"] != 84 + 50 * mesh.len() {
                        return Err("基准检查网格有缺失".into());
                    }
                }
            }
            "standard_hardware" | "cnc" => {}
            _ => return Err(format!("{id} · 未知工艺")),
        }
    }
    let mut conflicts = BTreeSet::new();
    for kind in ["fdm", "sla"] {
        let proofs = settings[format!("{kind}_previews")]
            .as_object()
            .ok_or("缺少打印复核映射")?;
        if proofs.keys().any(|key| {
            p.approved
                .get(key)
                .is_none_or(|part| part.assigned_process.wire_key() != kind)
        }) {
            return Err("切片预览与当前工艺不符".into());
        }
        if !inspection {
            for (id, part) in &p.approved {
                if part.assigned_process.wire_key() == kind
                    && part.decision_state == DecisionState::Committed
                    && !proofs.contains_key(id)
                {
                    conflicts.insert(id.clone());
                }
            }
        }
    }
    expected_set(&gate["preview_conflicts"], &conflicts, "缺少预览")?;
    inv.resin(p, gate, &sla)?;
    inv.powder(p, gate, &powder)?;
    inv.molds(p, gate, &mold)?;
    if let Some(name) = inv.remaining.keys().next() {
        return Err(format!("包含未指定的交付文件 · {name}"));
    }
    let all_ok = !inspection && files.iter().all(|f| f["validated"] == true);
    let clear = [
        "preview_conflicts",
        "robot_collision_review",
        "robot_inertia_review",
        "mold_review",
        "mold_missing_gate",
        "mold_missing_source_step",
        "cnc_review",
        "powder_review",
        "sla_review",
        "invalid_solids",
    ]
    .into_iter()
    .all(|k| gate[k].as_array().is_some_and(|v| v.is_empty()));
    let ready = clear
        && all_ok
        && gate["structural_passed"] == true
        && (gate["acceptance"].is_null() || gate["acceptance"]["passed"] == true);
    if gates[6]["passed"] != all_ok || gate["passed"] != ready {
        return Err("制造或文件门禁与复测结果不符".into());
    }
    Ok(())
}
