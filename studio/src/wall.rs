//! Author fixed and loaded patches on the original mesh. Candidate geometry
//! is replayed for the view, a second time on apply, and again by the issuer.
use super::{engineering::WALL, *};
use crate::{
    cad_loader::{compute_part_metrics, compute_process_options},
    v3_engine::WallPreview,
};
use serde_json::{json, Value};
use solid_geometry::dfm;
use solid_moldflow::mechanics::{self, Case, Face};
use std::sync::Arc;

impl StudioState {
    pub(super) fn has_physical_wall(&self, id: &str) -> bool {
        self.engineering
            .plans
            .get(id)
            .is_some_and(|p| !p.walls.is_empty())
    }

    pub fn wall_picking(&self) -> Option<bool> {
        self.engineering
            .wall_picker
            .as_ref()
            .filter(|(id, _)| id == &self.selected_part_id && self.adapt_sub_tab == AdaptSubTab::WallSizing)
            .map(|p| p.1)
    }

    pub fn pick_wall_face(&mut self, fixed: bool) {
        if self.wall_picking() == Some(fixed) {
            self.engineering.wall_picker = None;
            return;
        }
        self.engineering.wall_picker = Some((self.selected_part_id.clone(), fixed));
        self.push_receipt(if fixed {
            "在原实体上选择固定面"
        } else {
            "在原实体上选择施力面"
        });
    }
    pub fn wall_hit(&mut self, face: usize, point_mm: [f32; 3]) {
        let Some(fixed) = self.wall_picking() else {
            return;
        };
        self.engineering.wall_picker = None;
        let result = (|| -> Result<(), String> {
            let mesh = spatial::triangles(self.active_part().ok_or("请选择自制件")?)?;
            // The viewport knows the exact hit triangle. Remove only the
            // round-off along that face, never snap to a neighbouring face.
            let triangle = mesh.get(face).ok_or("选定的面已经不存在")?;
            let (_, point_mm) = solid_geometry::regions::surface_anchor(
                std::slice::from_ref(triangle), point_mm,
            ).ok_or("选中位置与三角面不匹配，请重新选面")?;
            mechanics::patch(&mesh, face, point_mm)?;
            let mut case = self.load_case(&self.selected_part_id);
            let hit = Face::Pick { face, point_mm };
            if fixed {
                case.fixed = hit;
            } else {
                case.loaded = hit;
            }
            self.set_case(case, self.fea_load_kg, self.advisor_goal.target_safety)
        })();
        if let Err(e) = result {
            self.push_receipt(e);
        }
    }

    fn set_case(&mut self, case: Case, load: f32, target: f32) -> Result<(), String> {
        let p = self.active_part().ok_or("请选择零件")?;
        if p.is_purchased() {
            return Err("外购件需要额定载荷资料".into());
        }
        let id = p.part_id.clone();
        if !(0.01..=20.).contains(&load) || !(1.0..=10.).contains(&target) {
            return Err("载荷范围 0.01–20 kg，安全系数范围 1–10".into());
        }
        case.validate()?;
        let old = self.load_case(&id);
        if case != old || load != self.fea_load_kg || target != self.advisor_goal.target_safety {
            self.push_undo_snapshot();
            let rotate = case.fdm_orientation_deg != old.fdm_orientation_deg;
            if rotate {
                if let Some(p) = self.graph.as_mut().and_then(|g| g.part_by_id_mut(&id)) {
                    if p.assigned_process == ProcessKind::Fdm && p.decision_state == DecisionState::Committed
                    {
                        p.decision_state = DecisionState::Exploring;
                        p.refresh_colors();
                    }
                }
            }
            if case != old {
                self.engineering.boundaries.insert(id, case);
            }
            self.change_load(load);
            self.change_safety(target);
            self.refresh_tco();
            if rotate && self.adapt_process == AdaptProcess::Fdm {
                self.refresh_edited_slice();
            }
        }
        self.request_wall();
        Ok(())
    }

    pub fn wall_limits(&mut self, load: &str, target: &str, disp: &str) -> Result<(), String> {
        let parse = |s: &str, default: f64| {
            if s.trim().is_empty() {
                Ok(default)
            } else {
                s.trim().parse::<f64>().map_err(|_| "输入有效数值".to_string())
            }
        };
        let mut case = self.load_case(&self.selected_part_id);
        case.max_deflection_mm = parse(disp, case.max_deflection_mm)?;
        self.set_case(
            case,
            parse(load, self.fea_load_kg as f64)? as f32,
            parse(target, self.advisor_goal.target_safety as f64)? as f32,
        )
    }

    pub fn cycle_case(&mut self, index: usize) {
        let mut case = self.load_case(&self.selected_part_id);
        match index {
            0 => {
                let (next, axis) = match case.scenario.as_str() {
                    "cantilever_load" => ("drop_enclosure", "-z"),
                    "drop_enclosure" => ("fastener_clamp", "-z"),
                    "fastener_clamp" => ("torque", "+y"),
                    "torque" => ("internal_pressure", "+z"),
                    "internal_pressure" => ("custom", "-y"),
                    _ => ("cantilever_load", "-z"),
                };
                case.scenario = next.into();
                case.force_axis = axis.into();
            }
            1 => {
                case.force_axis = match case.force_axis.as_str() {
                    "-z" => "+x",
                    "+x" => "-x",
                    "-x" => "+y",
                    "+y" => "-y",
                    "-y" => "+z",
                    _ => "-z",
                }
                .into()
            }
            2 => case.fdm_orientation_deg = 90 - case.fdm_orientation_deg,
            _ => {
                case.fixed = Face::Auto;
                case.loaded = Face::Auto;
            }
        }
        if let Err(e) = self.set_case(case, self.fea_load_kg, self.advisor_goal.target_safety) {
            self.push_receipt(e);
        }
    }

    pub(super) fn request_wall(&mut self) {
        self.engineering.wall_picker = None;
        let Some(p) = self.active_part() else {
            return;
        };
        if p.is_purchased() {
            self.push_receipt("请选择自制件进行反算");
            return;
        }
        let spec = self.mechanical_spec(&p.part_id);
        let args = json!({"mesh_path":p.meshbin_path,"scenario_template":spec.boundary.scenario,
            "load_n":self.fea_load_kg as f64*9.81,"target_fos":self.advisor_goal.target_safety,
            "max_deflection_mm":spec.boundary.max_deflection_mm,"mechanical":spec,"batch_qty":self.batch_qty});
        self.request_analysis(WALL, args, true);
        self.refresh_v3_analyses();
    }

    pub(super) fn resolve_wall(&mut self, args: &Value, v: &Value) -> Result<String, String> {
        let p = self.active_part().ok_or("请选择自制件")?;
        let spec = self.mechanical_spec(&p.part_id);
        let b = &spec.boundary;
        let id = self.workspace.part_map.get(&p.part_id).ok_or("没有对应的零件")?;
        let report: solid_domain::FeaSizeWallAnisotropicReport =
            serde_json::from_value(v.clone()).map_err(|e| e.to_string())?;
        for payload in [&v["mechanical"], &args["mechanical"]] {
            let returned: mechanics::Spec =
                serde_json::from_value(payload.clone()).map_err(|e| e.to_string())?;
            if returned != spec {
                return Err("回复边界或材料与选项不一致".into());
            }
        }
        if report.part_id != *id
            || report.mesh_path != p.meshbin_path
            || report.batch_qty != self.batch_qty
            || (report.load_n - self.fea_load_kg as f64 * 9.81).abs() > 1e-6
            || report.target_fos as f32 != self.advisor_goal.target_safety
            || report.max_deflection_mm != b.max_deflection_mm
            || report.force_axis != b.force_axis
            || report.scenario_template != b.scenario
            || report.print_orientation_deg != b.fdm_orientation_deg
            || report.pcg_residual > 1e-5
            || report.fixed_node_count < 3
            || report.loaded_node_count == 0
            || (b.fixed != Face::Auto && report.fixed_face_used != b.fixed.label())
            || (b.loaded != Face::Auto && report.load_face_used != b.loaded.label())
            || report.options.len() != 6
        {
            return Err(format!(
                "载荷或约束不匹配 · {} / {} · {:.3} N · {:.2}× / {:.3} mm · {}° · {} → {}",
                report.part_id,
                report.batch_qty,
                report.load_n,
                report.target_fos,
                report.max_deflection_mm,
                report.print_orientation_deg,
                report.fixed_face_used,
                report.load_face_used
            ));
        }
        let source = spatial::triangles(p)?;
        let mut ws = wall_options_pending(
            p,
            self.fea_load_kg,
            self.advisor_goal.target_safety,
            b.max_deflection_mm as f32,
        );
        ws.fixed = report.fixed_face_used;
        ws.loaded = report.load_face_used;
        ws.axis = report.force_axis;
        ws.revision = self.engineering_fingerprint();
        ws.applied = self.has_physical_wall(&p.part_id);
        ws.orig_wall_mm = report.original_est_wall_mm as f32;
        for row in report
            .options
            .iter()
            .filter(|r| r.process == solid_domain::ProcessKind::Fdm)
        {
            if row.print_orientation_deg == 0. {
                ws.fdm_flat_safety = row.safety_factor as f32;
                ws.fdm_flat_strength_pct = (row.constitutive_factor * 100.).round() as u8;
            } else if row.print_orientation_deg == 90. {
                ws.fdm_vertical_safety = row.safety_factor as f32;
                ws.fdm_vertical_strength_pct = (row.constitutive_factor * 100.).round() as u8;
            }
        }
        let [flat, upright] = report.fdm_original_fos;
        if ws.fdm_flat_strength_pct != 100
            || ws.fdm_vertical_strength_pct != 42
            || flat <= 0.
            || upright <= 0.
            || report.fdm_original_deflection_mm.iter().any(|v| *v <= 0.)
            || (report.fdm_flat_vs_vertical_fos_ratio - flat / upright).abs() > 1e-5
        {
            return Err("FDM 朝向对比缺项".into());
        }
        ws.fdm_original_fos = report.fdm_original_fos.map(|v| v as f32);
        ws.fdm_original_deflection = report.fdm_original_deflection_mm.map(|v| v as f32);
        let mut count = 0;
        for o in &mut ws.options {
            let row = report
                .options
                .iter()
                .find(|r| {
                    r.process.as_str() == o.process.wire_key()
                        && (o.process != ProcessKind::Fdm
                            || r.print_orientation_deg == b.fdm_orientation_deg as f64)
                })
                .ok_or("缺少所选方向或工艺")?;
            o.material_label = format!("{} {}", o.process.short_tag(), self.material_for(o.process));
            let Some(proof) = row.verification.as_ref() else {
                if row.passed || row.recommended {
                    return Err("推荐未经过实体复算".into());
                }
                o.note = row
                    .elimination_reason
                    .clone()
                    .unwrap_or_else(|| "未生成可解实体".into());
                o.badge_text = "未验证".into();
                continue;
            };
            let measure = &proof.geometry;
            let mesh = dfm::wall::replay(&source, measure)?;
            let boundary = mechanics::rebind(&source, &mesh, measure, b)?;
            let f = &proof.response;
            let mat = spec.materials.structural(row.process)?;
            let (lo, hi) = solid_geometry::bounds(&mesh)?;
            let size = std::array::from_fn(|i| f64::from(hi[i]) - f64::from(lo[i]));
            if f.part_id != *id
                || !boundary.matches_field(&mesh, f)
                || f.mesh_path != measure.finished_sha256
                || f.material_id != mat.material_id
                || (f.yield_mpa - mat.yield_mpa).abs() > 1e-6
                || (f.modulus_mpa - mat.modulus_mpa).abs() > 1e-6
                || f.load_axis != boundary.force_axis
                || f.pcg_residual > 1e-5
                || f.pcg_iterations == 0
                || f.fixed_node_count < 3
                || f.loaded_node_count == 0
                || f.hex_element_count < 4
                || f.deflection_limit_mm != Some(b.max_deflection_mm)
                || f.load_n != report.load_n
                || f.target_fos != report.target_fos
                || f.max_disp_mm <= 0.
                || f.min_fos <= 0.
                || !f.valid_strength(row.process.as_str(), size, b.fdm_orientation_deg)
                || (f.max_disp_mm - row.max_deflection_mm).abs() > 1e-6
                || (f.min_fos - row.safety_factor).abs() > 1e-6
                || (boundary.fixed != Face::Auto && f.fixed_end != boundary.fixed.label())
                || (boundary.loaded != Face::Auto && f.load_face != boundary.loaded.label())
                || (row.min_wall_mm - measure.after_mm as f64).abs() > 0.001
                || (row.passed
                    && (f.verdict != "PASS"
                        || f.min_fos < f.target_fos
                        || f.max_disp_mm > b.max_deflection_mm))
            {
                return Err(format!(
                    "{} 的判定缺少实体、边界或材料复核",
                    o.process.short_tag()
                ));
            }
            o.wall_mm = measure.after_mm;
            o.mass_g = f.mass_g as f32;
            o.deflection_mm = f.max_disp_mm as f32;
            o.safety_factor = f.min_fos as f32;
            o.rib_count = measure.recipe.ribs;
            o.rib_thick_mm = measure.recipe.rib_width_mm;
            let mut proposed = p.clone();
            proposed.metrics = compute_part_metrics(&mesh, &p.part_id, None);
            (_, proposed.options) = compute_process_options(&proposed.metrics, &p.part_id, self.batch_qty);
            self.mold
                .price_part(&mut proposed, self.mold_method(&p.part_id), None);
            Self::price_powder(&mut proposed, self.sls.grade(&p.part_id));
            let combined = self
                .active_unit_for_selected_part()
                .is_some_and(|u| u.locked_indivisible && u.part_ids.len() > 1);
            o.unit_cost_cny = proposed.price_at(o.process, self.batch_qty as f64, combined).0;
            o.eliminated =
                !row.passed || proposed.is_purchased() || !proposed.metrics.is_watertight;
            o.recommended = row.recommended && !o.eliminated;
            o.modeled = Some(Arc::new(WallPreview {
                mesh,
                verified: proof.clone(),
                boundary,
            }));
            if !o.eliminated {
                count += 1;
            }
            o.badge_text = if o.eliminated {
                "不通过"
            } else if o.recommended {
                "建议"
            } else {
                "可行"
            }
            .into();
            o.note = format!(
                "{:.3} mm · {:.2}× · {:.1}g · 估¥{:.2}",
                o.deflection_mm, o.safety_factor, o.mass_g, o.unit_cost_cny
            );
        }
        let initial = ws
            .options
            .iter()
            .position(|o| o.recommended)
            .or_else(|| ws.options.iter().position(|o| !o.eliminated))
            .unwrap_or(0);
        ws.selected_idx = initial;
        ws.orig_deflection_mm = ws.options[initial]
            .modeled
            .as_ref()
            .map_or(0., |m| m.verified.original_max_disp_mm as f32);
        self.engineering.wall = Some((ws.revision.clone(), p.part_id.clone(), ws.clone()));
        self.wall_sizing = ws;
        Ok(format!("实体复算 · {count}/5 种达标 · {:.2} N", report.load_n))
    }

    pub fn select_wall_sizing_option(&mut self, idx: usize) {
        let Some(o) = self.wall_sizing.options.get(idx) else {
            return;
        };
        self.wall_sizing.selected_idx = idx;
        self.wall_sizing.orig_deflection_mm = o
            .modeled
            .as_ref()
            .map_or(0., |m| m.verified.original_max_disp_mm as f32);
        self.push_receipt(o.note.clone());
    }

    pub fn apply_wall_sizing_to_part(&mut self) {
        if !self.wall_checked() {
            self.push_receipt("当前工况尚未校核，正在求解");
            self.request_wall();
            return;
        }
        if let Err(e) = self.commit_wall() {
            self.push_receipt(format!("未应用 · {e}"));
        }
    }

    fn commit_wall(&mut self) -> Result<(), String> {
        let id = self.selected_part_id.clone();
        let ws = &self.wall_sizing;
        let o = ws.active_option().ok_or("请选择反算工艺")?;
        if let Some(why)=self.process_availability().reason(AdaptProcess::from_process_kind(o.process)) {
            return Err(why.reason().into());
        }
        let model = o.modeled.as_ref().ok_or("没有可复测的实体")?;
        let (_, _, sealed) = self.engineering.wall.as_ref().ok_or("反算已过期")?;
        let row = sealed.options.get(ws.selected_idx).ok_or("选择已过期")?;
        let measure = &model.verified.geometry;
        let r = &model.verified.response;
        if !row.modeled.as_ref().is_some_and(|m| Arc::ptr_eq(m, model))
            || o.process != row.process
            || o.deflection_mm != row.deflection_mm
            || o.safety_factor != row.safety_factor
            || o.eliminated
            || row.eliminated
            || r.verdict != "PASS"
            || r.max_disp_mm > self.load_case(&id).max_deflection_mm
            || r.min_fos < self.advisor_goal.target_safety as f64
        {
            return Err("未达到强度或变形要求".into());
        }
        if self
            .active_unit_for_selected_part()
            .is_some_and(|u| u.locked_indivisible && u.part_ids.len() > 1)
        {
            return Err("请先解除制造单元整体锁定".into());
        }
        if self.advisor_goal.locked_part_ids.contains(&id)
            && self.active_part().is_none_or(|p| p.assigned_process != o.process)
        {
            return Err("此零件已锁定工艺".into());
        }
        if self.adapting() {
            return Err("正在校验上一处改模".into());
        }
        let mut plans = self.engineering.plans.clone();
        let plan = plans.entry(id.clone()).or_default();
        if plan.applied.as_ref().is_some_and(|a| a.recipe.changes_mesh()) {
            return Err("请先撤销与壁厚改动冲突的改模".into());
        }
        if plan.edits.iter().any(|x| *x) {
            return Err("存在未应用的改模选择".into());
        }
        plan.applied = None;
        plan.walls.push(measure.clone());
        let mut g = self.graph.clone().ok_or("没有模型")?;
        let base = self.workspace.base.as_ref().ok_or("缺少原始网格")?;
        spatial::rebuild(base, &mut g, &self.datum_lock.pins, self.batch_qty, &plans)?;
        let p = g.part_by_id_mut(&id).ok_or("零件已变更")?;
        if spatial::triangles(p)? != model.mesh || !p.metrics.is_watertight || p.is_purchased() {
            return Err("实体复测不一致或已改变零件类型".into());
        }
        self.mold.price_part(p, self.mold_method(&id), None);
        Self::price_powder(p, self.sls.grade(&id));
        if (p.price_at(o.process, self.batch_qty as f64, false).0 - row.unit_cost_cny).abs() > 0.005 {
            return Err("报价已变化，请重新计算".into());
        }
        g.assign_member(&id, o.process, DecisionState::Exploring, false, self.assignment_rules())?;
        let change = format!(
            "{} {:.2}→{:.2} mm · {} 条筋 · {:.2}× · {:.3} mm · 可撤销",
            measure.form.label(),
            measure.before_mm,
            measure.after_mm,
            measure.recipe.ribs,
            r.min_fos,
            r.max_disp_mm
        );
        let boundary = model.boundary.clone();
        self.push_undo_snapshot();
        self.engineering.plans = plans;
        self.engineering.boundaries.insert(id.clone(), boundary);
        self.engineering.layouts.remove(&id);
        self.engineering.recipes.remove(&id);
        self.filling = Default::default();
        self.graph = Some(g);
        self.last_dfm_export_path = None;
        self.restore_controls();
        self.refresh_tco();
        self.refresh_edited_slice();
        self.request_stress();
        self.push_receipt(change);
        if std::env::var_os("SOLID_CAPTURE_ROOT").is_some() {
            eprintln!("[studio-ready] wall-applied");
        }
        Ok(())
    }
}
