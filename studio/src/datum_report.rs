//! Validate the whole datum report before exposing candidates or edits.
//! A pin is a comment/recipe on the local design, not a new tolerance.
use super::{datums_from_report, StudioState};
use serde_json::Value;
use solid_domain::DatumLockAndOffsetReport;
use solid_geometry::allowance::Kind;
use std::collections::{BTreeMap, BTreeSet};

impl StudioState {
    pub(super) fn validate_datums(&self, v: &Value) -> Result<String, String> {
        let report: DatumLockAndOffsetReport =
            serde_json::from_value(v.clone()).map_err(|_| "基准报告不完整")?;
        let map = &self.workspace.part_map;
        let g = self.graph.as_ref().ok_or("未载入模型")?;
        let mut processes = BTreeMap::new();
        for p in &g.parts {
            let id = map.get(&p.part_id).ok_or("未匹配基准零件")?;
            if processes.insert(id, p.assigned_process.wire_key()).is_some() {
                return Err("基准零件重复".into());
            }
        }
        let display = datums_from_report(Some(v), map);
        if v["studio_finished"] != self.finished_check()
            || report.feature_history_path.is_some()
            || report.deleted_part_residue_count != 0
            || report.datum_count != report.locked_datums.len()
            || report.datum_count != display.datums.len()
            || report.offset_rule_count != report.cross_process_offsets.len()
            || report.offset_rule_count != display.clearance_rows.len()
            || report.snap_fit_count != report.snap_windows.len()
            || report.snap_windows.iter().any(|s| {
                !s.valid() || !processes.contains_key(&s.part_id) || !processes.contains_key(&s.receiver_id)
            })
            || report.heat_set_insert_count != display.insert_count
            || report.spatial_pins.len() != self.datum_lock.pins.len()
        {
            return Err("基准报告与当前零件、特征或批注不符".into());
        }
        let mut pin_ids = BTreeSet::new();
        for (p, q) in self.datum_lock.pins.iter().zip(&report.spatial_pins) {
            if q.pin_id != format!("pin-{}", p.pin_num)
                || !pin_ids.insert(&q.pin_id)
                || map.get(&p.part_id) != Some(&q.part_id)
                || q.comment != p.note
                || q.xyz.map(|x| x as f32) != p.world_pos
                || q.tolerance_override.is_some()
                || q.applied_datum_id.is_some()
            {
                return Err("批注的位置、内容或所属零件不符".into());
            }
        }
        let mut datums = BTreeMap::new();
        for d in &report.locked_datums {
            if d.datum_id.trim().is_empty()
                || datums.insert(&d.datum_id, d).is_some()
                || !processes.contains_key(&d.part_id)
                || !(0.999..=1.001).contains(&d.axis_dir.iter().map(|x| x * x).sum::<f64>())
                || d.center_mm.iter().any(|x| !(*x as f32).is_finite())
                || d.nominal_diameter_mm
                    .is_some_and(|x| !(x > 0. && (x as f32).is_finite()))
                || d.lower_tol_mm > d.upper_tol_mm
                || d.heat_set_insert_spec.is_some() != d.pre_bore_diameter_mm.is_some()
            {
                return Err("基准特征标识、坐标或公差不符".into());
            }
        }
        let mut pairs = BTreeMap::new();
        for pair in &report.cross_process_offsets {
            if pair.pair_id.trim().is_empty()
                || pairs.insert(&pair.pair_id, pair).is_some()
                || processes.get(&pair.part_a).copied() != Some(pair.process_a.as_str())
                || processes.get(&pair.part_b).copied() != Some(pair.process_b.as_str())
                || (pair.target_part_to_relieve != pair.part_a && pair.target_part_to_relieve != pair.part_b)
            {
                return Err("配合零件、工艺或让位方向不符".into());
            }
        }
        let mut keys = BTreeSet::new();
        for (part, rules) in &report.proposed_corrections {
            if !processes.contains_key(part) || rules.is_empty() {
                return Err("缺少对应零件或补偿规则".into());
            }
            for r in rules {
                if !keys.insert(&r.key)
                    || r.axis >= 3
                    || r.before_mm == r.after_mm
                    || r.center_mm.iter().any(|x| !x.is_finite())
                    || !r.before_mm.is_finite()
                    || !r.after_mm.is_finite()
                {
                    return Err("补偿尺寸、方向或特征重复或无效".into());
                }
                let valid = match r.kind {
                    Kind::End { positive } => pairs.get(&r.key).is_some_and(|p| {
                        &p.target_part_to_relieve == part
                            && p.part_a != p.part_b
                            && positive == (r.before_mm > r.after_mm)
                            && r.before_mm == r.center_mm[r.axis]
                            && ((r.after_mm - r.before_mm).abs() - p.unilateral_offset_mm as f32).abs()
                                < 0.001
                    }),
                    Kind::Bore | Kind::Insert => datums.get(&r.key).is_some_and(|d| {
                        &d.part_id == part
                            && d.axis_dir[r.axis].abs() > 0.999
                            && d.center_mm.map(|x| x as f32) == r.center_mm
                            && d.nominal_diameter_mm.map(|x| x as f32) == Some(r.before_mm)
                            && if r.kind == Kind::Insert {
                                d.pre_bore_diameter_mm.map(|x| x as f32) == Some(r.after_mm)
                            } else {
                                d.feature_kind == "cylindrical_bearing_bore"
                                    && processes[part] == "fdm"
                                    && (r.after_mm - r.before_mm - 0.2).abs() < 0.001
                            }
                    }),
                };
                if !valid {
                    return Err("补偿规则与测得的基准或配合面不符".into());
                }
            }
        }
        let mode = if self.finished_check() {
            "交付复测"
        } else {
            "几何识别"
        };
        Ok(format!(
            "{mode} · {} 处候选基准 · {} 项余量建议 · {} 条批注",
            report.datum_count,
            report.offset_rule_count,
            report.spatial_pins.len()
        ))
    }
}
