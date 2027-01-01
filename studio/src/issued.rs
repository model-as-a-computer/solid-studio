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

#[path = "issued/bom.rs"]
mod bom;
#[path = "issued/engineering.rs"]
mod engineering;
#[path = "issued/filament.rs"]
mod filament;
#[path = "issued/mold.rs"]
mod mold;
#[path = "issued/powder.rs"]
mod powder;
#[path = "issued/resin.rs"]
mod resin;

use bom::bom;
use engineering::{datum_receipts, structural};

const GUIDE: &str = "07_assembly/assembly_guide_a4.pdf";

fn read_json(path: &Path) -> Result<Value, String> {
    serde_json::from_reader(File::open(path).map_err(|e| e.to_string())?).map_err(|e| e.to_string())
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
        if item["category"] != category
            || item["format"] != format
            || !item["validated"].is_boolean()
        {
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
}

fn open_archive(path: &Path) -> Result<zip::ZipArchive<File>, String> {
    let zip = zip::ZipArchive::new(File::open(path).map_err(|e| e.to_string())?)
        .map_err(|e| e.to_string())?;
    if zip.file_names().collect::<BTreeSet<_>>().len() != zip.len() {
        return Err("3MF 含有重复文件名".into());
    }
    Ok(zip)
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

pub(super) fn verify(
    root: &Path,
    p: &Pending,
    m: &Value,
    report: &Value,
    files: &[Value],
    gates: &[Value],
) -> Result<(), String> {
    if report["release_gates_total"] != solid_domain::release_index::GATES.len()
        || report["assembly_name"] != m["assembly_name"]
        || report["total_files"] != files.len()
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
                .filter(|f| {
                    f["category"] == category && (format.is_empty() || f["format"] == format)
                })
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
    let source = if p.input["workspace"]["settings"]["parts_only_subsystem"].is_null() {
        p.source.as_path()
    } else { Path::new("") };
    let plan = Plan::read(source, p.approved.keys().cloned())?;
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
    let load = inv.document(
        "07_assembly/member_static_load.json",
        "assembly",
        "STRUCTURAL",
    )?;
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
                if inv.remaining.contains_key(reference.as_str()) || !datum["records"][id].is_null()
                {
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
