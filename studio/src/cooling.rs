//! Cooling estimates stay separate from solver evidence. Each reply must refer
//! to the selected input mesh, part and grade and to the requested controls.
use super::*;
use serde_json::{json, Value};
use solid_domain::coolant::{DEFAULT_FLOW_LPM, DEFAULT_INLET_C, DEFAULT_PACKING_MPA};

pub(super) const PACK: &str = "mold_simulate_packing_cooling";
pub(super) const WARP: &str = "mold_simulate_warpage_fea";
pub(super) const EJECT: &str = "mold_verify_undercut_ejector";
const TOOLS: [&str; 3] = [PACK, WARP, EJECT];

pub struct CoolingReport<'a> {
    pub packing: &'a Value,
    pub warp: &'a Value,
    pub pins: &'a Value,
    pub cycle: &'a Value,
}
impl CoolingReport<'_> {
    pub fn passes(&self) -> bool {
        self.packing["sink_mark_pass"] == true
            && self.warp["pass"] == true
            && self.pins["ejection_pass"] == true
    }
    pub fn phases(&self) -> [f32; 4] {
        [
            value(self.packing, "fill_time_s"),
            value(self.packing, "gate_freeze_time_s"),
            value(self.cycle, "after_pack_s"),
            value(self.packing, "open_close_s"),
        ]
        .map(|t| t as f32)
    }
    pub fn phase_index(&self, t: f32) -> usize {
        let spans = self.phases();
        let mut pos = t * spans.iter().sum::<f32>();
        for (i, s) in spans.iter().enumerate() {
            if pos < *s {
                return i;
            }
            pos -= s;
        }
        3
    }
    pub fn midpoint(&self, index: usize) -> f32 {
        let s = self.phases();
        (s[..index].iter().sum::<f32>() + 0.5 * s[index]) / s.iter().sum::<f32>()
    }
    pub fn ejection(&self) -> String {
        ejector_status(self.pins)
    }
    pub fn summary(&self) -> String {
        let candidate = &self.cycle["thermal"]["start"]["mold_inputs"]["feed"]["candidate"];
        let feed = candidate
            .as_u64()
            .map(|i| format!("G{i}"))
            .unwrap_or_else(|| "假设浇口".into());
        format!(
            "{feed} · 周期估算 {:.1}s · 缩痕 {:.3}mm · 翘曲 {:.3}mm · {}",
            value(self.cycle, "total_cycle_s"),
            value(self.packing, "max_sink_mark_mm"),
            value(self.warp, "max_warpage_mm"),
            self.ejection()
        )
    }
}
fn ejector_status(v: &Value) -> String {
    if v["pin_layout_pass"] != true {
        return "顶针座不足或失衡".into();
    }
    let a = v["whitening_risk_count"].as_u64().unwrap_or(0);
    let b = v["punching_risk_count"].as_u64().unwrap_or(0);
    if a + b > 0 {
        return format!("顶白 {a} · 顶穿 {b}");
    }
    if v["direct_pull_clear"] != true {
        return "倒扣待处理".into();
    }
    "顶出估算通过".into()
}
fn value(v: &Value, k: &str) -> f64 {
    v[k].as_f64().unwrap_or(f64::NAN)
}

pub(super) fn validate(tool: &str, part: &str, args: &Value, v: &Value) -> Result<String, String> {
    let grade = v["material_id"].as_str().ok_or("缺少材料牌号")?;
    if v["mesh_sha256"] != args["mesh_sha256"]
        || v["studio_revision"] != args["studio_revision"]
        || !v["mesh_sha256"].as_str().is_some_and(|s| s.len() == 64)
        || v["part_id"] != part
        || v["mesh_path"] != args["mesh_path"]
        || v["material_id"] != args["material_id"]
        || v["solver_backend"].as_str().unwrap_or("").is_empty()
    {
        return Err(format!("{tool} · 零件、几何、牌号或求解器不匹配"));
    }
    let input = |start: &solid_domain::mold_inputs::ThermalStart| {
        serde_json::from_value::<solid_domain::mold_inputs::MoldInputs>(args["mold_inputs"].clone())
            .is_ok_and(|v| v == start.mold_inputs)
    };
    let verdict = |pass: bool| if pass { "通过" } else { "风险" };
    match tool {
        PACK => {
            let report: solid_domain::PackingCoolingReport =
                serde_json::from_value(v.clone()).map_err(|e| format!("冷却数据不完整 · {e}"))?;
            if !report.complete()
                || report.straight.thermal.as_ref().is_none_or(|t| !input(&t.start))
                || v["sink_layout"] != args["cooling_layout"]
                || v["selected_layout"] != args["cooling_layout"]
                || v["batch_qty"] != args["batch_qty"]
                || report.packing_pressure_mpa != args["packing_pressure_mpa"].as_f64().unwrap_or(DEFAULT_PACKING_MPA)
                || report.straight.coolant_inlet_c != args["coolant_inlet_c"].as_f64().unwrap_or(DEFAULT_INLET_C)
                || report.coolant_flow_lpm != args["coolant_flow_lpm"].as_f64().unwrap_or(DEFAULT_FLOW_LPM)
                || v["selected_cycle_s"] != v[report.sink_layout.as_str()]["total_cycle_s"]
            {
                return Err("冷却输入、热量平衡或周期不匹配".into());
            }
            let pass = v["sink_mark_pass"].as_bool().ok_or("缺少缩痕分析")?;
            let sink = value(v, "max_sink_mark_mm");
            if !(sink >= 0.) || !value(v, "unit_cost_savings_cny").is_finite() {
                return Err("缩痕或节拍结果不完整".into());
            }
            Ok(format!("{grade} · 最大缩痕 {sink:.3} mm · {}", verdict(pass)))
        }
        WARP => {
            let report: solid_domain::WarpageFeaReport =
                serde_json::from_value(v.clone()).map_err(|e| format!("翘曲数据不完整 · {e}"))?;
            if !report.complete()
                || report.thermal.as_ref().is_none_or(|t| !input(&t.start))
                || v["cooling_layout"] != args["cooling_layout"]
                || (std::env::var_os("SOLID_CCX").is_some() && report.calculix_comparison.is_none())
            {
                return Err("翘曲有限元、温度场或节点校核不完整".into());
            }
            let pass = v["pass"].as_bool().ok_or("缺少翘曲判定")?;
            if pass && value(v, "max_warpage_mm") > value(v, "tolerance_mm") {
                return Err("翘曲超差".into());
            }
            Ok(format!(
                "{grade} · {} 节点 · 翘曲 {:.3} mm · {}",
                v["node_count"],
                value(v, "max_warpage_mm"),
                verdict(pass)
            ))
        }
        EJECT => {
            let r: solid_domain::UndercutEjectorReport =
                serde_json::from_value(v.clone()).map_err(|e| format!("顶出数据不完整 · {e}"))?;
            if !r.complete()
                || r.pull_axis != "z"
                || v["cooling_layout"] != args["cooling_layout"]
                || !r
                    .ejector_pins
                    .iter()
                    .all(|p| (p.dia_mm - value(args, "pin_diameter_mm")).abs() < 0.001)
            {
                return Err("顶针接触、载荷或顶出判定不匹配".into());
            }
            Ok(format!(
                "{grade} · {}/{} 根顶针 · {} · {}",
                r.ejector_pins.len(),
                r.requested_pin_count,
                ejector_status(v),
                verdict(r.ejection_pass)
            ))
        }
        _ => Err("未知冷却工具".into()),
    }
}

impl StudioState {
    /// These controls apply to every molded member. Invalidate the affected
    /// decisions before computing the new engineering revision or dispatching.
    pub(super) fn mold_settings_changed(&mut self) {
        self.process_settings_changed(ProcessKind::Mold);
    }

    pub fn set_tooling(&mut self, steel: crate::model::MoldSteel, cavities: u8) {
        if steel == self.mold.steel && cavities == self.mold.cavities {
            return;
        }
        if !(1..=2).contains(&cavities) {
            self.push_receipt("仅支持一穴或两穴报价");
            return;
        }
        self.stop_all_playback();
        self.push_undo_snapshot();
        self.mold.steel = steel;
        self.mold.cavities = cavities;
        self.mold_settings_changed();
        self.push_receipt(format!(
            "{} · {} 穴 · {}",
            steel.label(),
            cavities,
            if self.stale_mold_rate(&self.selected_part_id) {
                "请在充模页重核浇口报价"
            } else {
                "已重算模费"
            }
        ));
        if self.mold.sub_mode == MoldSubMode::CoolingWarpage {
            self.dispatch_mold_v22_mcp_sync()
        }
    }

    pub fn cooling_layout(&self) -> &'static str {
        match self.mold.cooling_type {
            CoolingChannelKind::Conformal => "conformal",
            CoolingChannelKind::StraightDrilled => "straight",
        }
    }
    pub fn cooling_report(&self) -> Option<CoolingReport<'_>> {
        let packing = self.current_report(PACK)?;
        let warp = self.current_report(WARP)?;
        let pins = self.current_report(EJECT)?;
        let cycle = &packing[self.cooling_layout()];
        if cycle["thermal"] != warp["thermal"]
            || packing["mesh_sha256"] != warp["mesh_sha256"]
            || packing["mesh_sha256"] != pins["mesh_sha256"]
            || warp["cooling_layout"] != self.cooling_layout()
        {
            return None;
        }
        Some(CoolingReport {
            packing,
            warp,
            pins,
            cycle,
        })
    }
    pub fn cooling_status(&self) -> String {
        if solid_domain::resins::thermal_family(&self.mold.material_id).is_none() {
            return "仅目录 · 缺少注塑物性".into();
        }
        if let Some(report) = self.cooling_report() {
            if report.passes() {
                "估算符合限值".into()
            } else {
                "估算有风险".into()
            }
        } else if TOOLS.iter().any(|&t| self.engineering_pending(t)) {
            "求解中".into()
        } else if let Some(error) = self.analysis_issue(&TOOLS) {
            error.chars().take(44).collect()
        } else {
            "未验证 · 请重算".into()
        }
    }
    pub fn dispatch_mold_v22_mcp_sync(&mut self) {
        let Some(part) = self.active_part() else {
            return;
        };
        if solid_domain::resins::thermal_family(&self.mold.material_id).is_none() {
            return self.clear_cooling("所选材料缺少适用的注塑物性曲线，仅供查阅".into());
        }
        let Ok((_, hash)) = solid_ingest::sha256_file(std::path::Path::new(&part.meshbin_path)) else {
            return self.clear_cooling("无法读取当前零件网格，请重新载入".into());
        };
        let mut args = json!({"mesh_path":part.meshbin_path,"material_id":self.mold.material_id,
            "mesh_sha256":hash,"studio_revision":self.engineering_fingerprint()});
        let mut packing = args.clone();
        packing["mold_inputs"] = json!(self.mold_inputs(&part.part_id));
        packing["batch_qty"] = json!(self.batch_qty);
        packing["cooling_layout"] = json!(self.cooling_layout());
        let mut warp = args.clone();
        for study in [&mut packing, &mut warp] {
            study["coolant_inlet_c"] = json!(DEFAULT_INLET_C);
            study["coolant_flow_lpm"] = json!(DEFAULT_FLOW_LPM);
            study["packing_pressure_mpa"] = json!(DEFAULT_PACKING_MPA);
        }
        warp["mold_inputs"] = packing["mold_inputs"].clone();
        warp["cooling_layout"] = json!(self.cooling_layout());
        args["pin_diameter_mm"] = json!(self.mold.ejector_pin_dia_mm);
        args["pull_axis"] = json!("z");
        args["cooling_layout"] = json!(self.cooling_layout());
        self.request_analysis(PACK, packing, true);
        self.request_analysis(WARP, warp, true);
        self.request_analysis(EJECT, args, true);
    }
    pub fn active_cooling_cycle(&self) -> Option<CoolingReport<'_>> {
        if self.adapt_process != AdaptProcess::Mold || self.mold.sub_mode != MoldSubMode::CoolingWarpage {
            return None;
        }
        self.cooling_report()
    }
    pub fn cooling_cta(&self) -> &'static str {
        if solid_domain::resins::thermal_family(&self.mold.material_id).is_none() {
            "请改选注塑牌号"
        } else if self.stale_mold_rate(&self.selected_part_id) {
            "重核浇口报价"
        } else if self.cooling_report().is_some_and(|r| r.passes()) {
            "确认当前注塑工艺"
        } else if self.mold.cooling_type != CoolingChannelKind::Conformal
            || self.mold.ejector_pin_dia_mm < 6.0
        {
            "试算随形与 ≥Ø6"
        } else {
            "重算冷却与顶出"
        }
    }
    pub fn apply_cooling_warpage_optimization(&mut self) {
        if solid_domain::resins::thermal_family(&self.mold.material_id).is_none() {
            return self.clear_cooling("请先选择有注塑物性曲线的牌号".into());
        }
        if self.stale_mold_rate(&self.selected_part_id) {
            self.set_mold_sub_mode(MoldSubMode::Moldflow);
            self.push_receipt("材料、模穴或模具已变更，请复核浇口并选择方案");
            return;
        }
        if self.cooling_report().is_some_and(|r| r.passes()) {
            self.commit_active_node();
            return;
        }
        if self.mold.cooling_type != CoolingChannelKind::Conformal || self.mold.ejector_pin_dia_mm < 6.0 {
            self.push_undo_snapshot();
            self.mold.cooling_type = CoolingChannelKind::Conformal;
            self.mold.ejector_pin_dia_mm = self.mold.ejector_pin_dia_mm.max(6.);
            self.mold_settings_changed();
        }
        self.push_receipt("重新试算 · 尚未确认注塑工艺");
        self.dispatch_mold_v22_mcp_sync();
    }
}
