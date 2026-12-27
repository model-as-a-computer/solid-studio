//! Export an independently checked A3 drawing from the same edited revision as Ship.
use super::engineering::DRAW;
use super::*;
use crate::cad_loader::file_digest;
use serde_json::{json, Value};

impl StudioState {
    pub fn drawing_position(&self) -> (usize, usize) {
        let Some(g) = &self.graph else { return (0, 0) };
        let mut index = 0;
        let mut total = 0;
        for p in g
            .parts
            .iter()
            .filter(|p| p.assigned_process == self.active_drawing.process)
        {
            total += 1;
            if p.part_id == self.active_drawing.part_id {
                index = total;
            }
        }
        (index, total)
    }

    pub fn step_drawing(&mut self, delta: isize) {
        if let Some(op) = &self.active_drawing.operation {
            self.show_operation((op.index as isize + delta).rem_euclid(op.total as isize) as usize);
            return;
        }
        let (pos, n) = self.drawing_position();
        if pos == 0 || n < 2 {
            return;
        }
        let next = (pos as isize - 1 + delta).rem_euclid(n as isize) as usize;
        let Some(p) = self.graph.as_ref().and_then(|g| {
            g.parts
                .iter()
                .filter(|p| p.assigned_process == self.active_drawing.process)
                .nth(next)
        }) else {
            return;
        };
        self.selected_part_id = p.part_id.clone();
        self.expanded_unit_id = p.unit_id.clone();
        self.restore_controls();
        self.refresh_v3_analyses();
    }

    pub fn has_operations(&self) -> bool {
        self.ship_view_mode == ShipViewMode::AssemblyGuide
            && self.engine_ready()
            && self.graph.as_ref().is_some_and(|g| {
                Path::new(&g.source_path)
                    .extension()
                    .is_some_and(|ext| ext.eq_ignore_ascii_case("urdf") || ext.eq_ignore_ascii_case("xml"))
            })
    }

    pub fn toggle_operations(&mut self) {
        if self.active_drawing.operation.take().is_none() && self.has_operations() {
            self.show_operation(0);
        }
    }
    fn show_operation(&mut self, index: usize) {
        match self.operation(index) {
            Ok(page) => self.active_drawing.operation = Some(std::sync::Arc::new(page)),
            Err(e) => {
                self.active_drawing.operation = None;
                self.push_receipt(format!("图册未更新 · {e}"));
            }
        }
    }

    fn operation(&self, index: usize) -> Result<crate::v3_engine::GuideOperation, String> {
        use solid_ingest::assembly::guide::Plan;
        let g = self.graph.as_ref().ok_or("没有装配体")?;
        let path = Path::new(&g.source_path);
        if crate::cad_loader::source_digest(path)? != self.workspace.source_sha256 {
            return Err("来源已改变，请重新载入".into());
        }
        let map = &self.workspace.part_map;
        let plan = Plan::read(path, map.values().cloned())?;
        let entries = plan.operations.get(index).ok_or("缺少装配步骤")?;
        let mut rows = Vec::new();
        for entry in entries {
            let view = entry.project(|id| {
                let part = g
                    .parts
                    .iter()
                    .find(|p| map.get(&p.part_id).is_some_and(|v| v == id))
                    .ok_or_else(|| format!("找不到 {id}"))?;
                spatial::triangles(part)
            })?;
            rows.push((entry.clone(), view));
        }
        Ok(crate::v3_engine::GuideOperation {
            index,
            total: plan.extra_pages(),
            revision: self.engineering_fingerprint(),
            sequence: plan.digest()?,
            rows,
        })
    }
    pub fn guide_pages(&self) -> usize {
        self.active_drawing.assembly_steps.len().div_ceil(4).max(1)
    }

    pub fn turn_guide(&mut self) {
        self.guide_page = (self.guide_page + 1) % self.guide_pages();
    }

    pub fn drawing_action(&self) -> String {
        if self.engineering_pending(DRAW) {
            "核验 PDF…".into()
        } else if self.current_report(DRAW).is_some() {
            "再次导出 PDF".into()
        } else {
            "导出 A3 PDF".into()
        }
    }

    pub fn export_drawing(&mut self) {
        if self.top_stage != TopStage::Ship || self.engineering_pending(DRAW) {
            return;
        }
        let d = &self.active_drawing;
        if d.part_id != self.selected_part_id
            || d.part_id.is_empty()
            || (d.front_edges.is_empty() && d.top_edges.is_empty())
        {
            self.push_receipt("请先选择有投影视图的零件");
            return;
        }
        let rev = self.engineering_fingerprint();
        let nonce = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap_or_default()
            .as_nanos();
        let pos = self.drawing_position().0;
        let file = paths::out_dir()
            .join("drawings")
            .join(solid_domain::delivery_slug(solid_domain::prefix(&rev, 16)))
            .join(format!("{}-{pos:03}-{nonce}.pdf", d.process.wire_key()));
        let material = match d.process {
            ProcessKind::Sla => "Photopolymer resin",
            ProcessKind::StandardHardware => "Purchased item - verify specification",
            _ => d.material_spec.as_str(),
        };
        let args = json!({"out_pdf_path":file,"material_label":material,
            "process_hint":d.process.wire_key(),"batch_qty":self.batch_qty});
        self.status_toast = "正在生成所选零件的 A3 图纸".into();
        self.request_analysis(DRAW, args, true);
    }

    pub(super) fn validate_drawing(&self, args: &Value, v: &Value) -> Result<String, String> {
        let p = self.active_part().ok_or("工程图的零件已移除")?;
        let id = self
            .workspace
            .part_map
            .get(&p.part_id)
            .ok_or("工程图的零件映射已失效")?;
        if v["part_id"] != *id
            || v["batch_qty"] != self.batch_qty
            || v["process"] != p.assigned_process.wire_key()
            || v["pdf_path"] != args["out_pdf_path"]
            || v["material_label"] != args["material_label"]
            || v["valid_pdf_header"] != true
            || !v["views_rendered"].as_array().is_some_and(|a| a.len() == 3)
            || v["vector_segment_count"].as_u64().unwrap_or(0) == 0
        {
            return Err("工程图零件、数量、材料、工艺或视图不匹配".into());
        }
        let digest = solid_geometry::dfm::digest(&super::spatial::triangles(p)?);
        if v["mesh_sha256"] != digest
            || (0..3).any(|i| {
                v["bbox_mm"][i]
                    .as_f64()
                    .is_none_or(|x| (x - p.metrics.bbox_size_mm[i] as f64).abs() > 0.006)
            })
        {
            return Err("工程图几何与当前网格或尺寸不一致".into());
        }
        let path = Path::new(v["pdf_path"].as_str().ok_or("缺少工程图路径")?);
        let bytes = std::fs::read(path).map_err(|e| e.to_string())?;
        if !bytes.starts_with(b"%PDF-1.4")
            || !bytes.ends_with(b"%%EOF\n")
            || !bytes.windows(12).any(|w| w == &digest.as_bytes()[..12])
            || v["pdf_size_bytes"] != bytes.len()
            || v["pdf_sha256"] != file_digest(path)?
        {
            return Err("图纸文件、网格标识或 SHA-256 校验失败".into());
        }
        Ok(format!("已核对 {id} 的 A3 图纸 · {}", crate::paths::output_location(path)))
    }
}
