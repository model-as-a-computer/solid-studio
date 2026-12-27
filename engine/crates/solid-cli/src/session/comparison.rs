//! Read-only planning estimates for the exact member selected in an
//! imported assembly. A budget is independent of an assignment or proof.
use crate::{study_files::StudyFiles, EngineSession};
use serde::Serialize;
use solid_domain::{pricing, ManufacturingUnit, PartNode, ProcessKind};
use solid_ingest::assembly::quote_tooling;
use solid_moldflow::member;
use std::path::Path;

#[derive(Debug, Serialize)]
pub struct RouteTrial {
    pub process: ProcessKind,
    pub assigned: bool,
    pub unit_cost_cny: Option<f64>,
    pub batch_cost_cny: Option<f64>,
    pub tooling_included_cny: Option<f64>,
    pub difference_per_piece_cny: Option<f64>,
    pub geometry_block: Option<String>,
    pub next_check: &'static str,
}

#[derive(Debug, Serialize)]
pub struct MemberStudy {
    pub part_id: String,
    pub display_name: String,
    pub batch_qty: u32,
    pub assigned: ProcessKind,
    pub assignment_members: Vec<String>,
    pub shared_tooling: bool,
    pub budget_basis: &'static str,
    pub estimated_volume_cm3: Option<f64>,
    pub note: &'static str,
    pub processes: Vec<RouteTrial>,
}

impl EngineSession {
    pub(crate) fn member_study(
        &self,
        part: &PartNode,
        unit: &ManufacturingUnit,
        batch: u32,
    ) -> Result<MemberStudy, String> {
        let graph = self.assembly.as_ref().ok_or("Load a design first")?;
        let members: Vec<_> = if unit.locked_indivisible {
            graph
                .parts
                .iter()
                .filter(|m| m.unit_id == unit.unit_id)
                .collect()
        } else {
            vec![part]
        };
        if unit.locked_indivisible
            && (members.len() != unit.part_ids.len()
                || !members.iter().all(|p| unit.part_ids.contains(&p.part_id)))
        {
            return Err("Incomplete locked manufacturing unit".into());
        }
        let mut blocks = member::assignment_blocks(&members, &member::MANUFACTURED);
        let m = &part.metrics;
        let solid = m.printable_solid();
        let stock = (!solid)
            .then(|| pricing::stock_estimate(m.bbox_size_mm))
            .flatten();
        let stock_options = stock
            .as_ref()
            .map(|s| quote_tooling(s, batch, part.steel_tool()).1);
        let (basis, volume, options, note) = if solid {
            let note = if part.is_purchased() {
                "本件按外购估算，五种自制工艺仅供比较。更改前请复核采购规格、改造费用和制造条件。"
            } else if unit.shares_tool() {
                "只计本件。按锁定组共模估算，注塑单价已摊入本件分担的模费。整组须同时复核，未计改造或换机费用。"
            } else {
                "按本件和默认工艺参数估算，注塑单价已摊入开模费。未计改造或换机费用。需另行复核工艺与交付条件。"
            };
            ("member", Some(m.volume_cm3), part.options.as_slice(), note)
        } else if let (Some(stock), Some(quotes)) = (&stock, &stock_options) {
            (
                "solid_stock",
                Some(stock.volume_cm3),
                quotes.as_slice(),
                "原网格无可靠实体体积。仅按同尺寸实心方坯估算，请检查截面并修复网格后重新核价。",
            )
        } else {
            (
                "unavailable",
                None,
                &[][..],
                "请补全实体厚度和有效尺寸后再试算。",
            )
        };
        let cost = |k| {
            options.iter().find(|q| {
                q.process == k
                    && q.unit_cost_cny.is_finite()
                    && q.unit_cost_cny > 0.
                    && q.tooling_cost_cny.is_finite()
                    && q.tooling_cost_cny >= 0.
            })
        };
        let base = cost(part.assigned_process).filter(|_| solid);
        let mut processes = Vec::with_capacity(member::MANUFACTURED.len());
        for k in member::MANUFACTURED {
            let quote = cost(k);
            let cents = |amount: f64| (amount * 100.).round() / 100.;
            processes.push(RouteTrial {
                process: k,
                assigned: k == part.assigned_process,
                unit_cost_cny: quote.map(|q| q.unit_cost_cny),
                batch_cost_cny: quote.map(|q| cents(q.unit_cost_cny * f64::from(batch))),
                tooling_included_cny: quote.map(|q| q.tooling_cost_cny),
                difference_per_piece_cny: quote
                    .zip(base)
                    .map(|(q, b)| cents(q.unit_cost_cny - b.unit_cost_cny)),
                geometry_block: blocks.remove(&k),
                next_check: k.study_guidance(),
            });
        }
        Ok(MemberStudy {
            part_id: part.part_id.clone(),
            display_name: part.display_name.clone(),
            batch_qty: batch,
            assigned: part.assigned_process,
            assignment_members: members.iter().map(|m| m.part_id.clone()).collect(),
            shared_tooling: solid && unit.shares_tool(),
            budget_basis: basis,
            estimated_volume_cm3: volume,
            note,
            processes,
        })
    }

    /// A one-shot CLI study keeps its mesh cache private and returns no
    /// temporary paths, proof records or mutations to a source project.
    pub fn compare_file(
        path: &Path,
        id: Option<&str>,
        qty: u32,
        stl_unit_mm: f64,
    ) -> Result<MemberStudy, String> {
        let scratch = StudyFiles::new()?;
        let mut session = Self::default();
        session.cad_load_assembly_units(path, qty, Some(scratch.path()), None, stl_unit_mm)?;
        let asm = session.assembly.as_ref().ok_or("No imported components")?;
        let selected = match (id, asm.parts.as_slice()) {
            (Some(id), _) => id,
            (None, [only]) => &only.part_id,
            _ => {
                return Err(format!(
                    "Choose --part-id from {}",
                    asm.parts
                        .iter()
                        .take(30)
                        .map(|p| p.part_id.as_str())
                        .collect::<Vec<_>>()
                        .join(", ")
                ))
            }
        };
        let (part, unit, _, batch) = session.node_explore_options(selected, Some(qty))?;
        session.member_study(&part, &unit, batch)
    }
}
