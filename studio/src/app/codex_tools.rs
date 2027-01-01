//! Host-side execution of Codex `dynamicTools` (`item/tool/call`) on the live
//! Solid Studio desktop UI thread.
//!
//! Each tool mutates `StudioState` (and `App` when needed), refreshes the live
//! Makepad UI via `sync_ui(cx)`, and returns structured JSON (plus optional
//! live PNG `inputImage` for `studio_capture_screen`) back to Codex.

use super::*;
use crate::codex_bridge::ToolCallRequest;
use crate::model::{CameraView, ProcessKind};
use crate::screen_capture;
use serde_json::{json, Value};

pub(super) struct PendingToolCapture {
    pub rpc_id: Value,
    pub reply_tx: Option<std::sync::mpsc::Sender<Value>>,
    pub capture_id: u64,
    pub raw_png: PathBuf,
    pub started_at: f64,
    pub note: String,
}

#[derive(Default)]
pub(crate) struct ToolUiSideEffects {
    pub open_quote: bool,
    pub start_animation: bool,
}

impl App {
    pub(super) fn cancel_pending_tool_capture(&mut self, cx: &mut Cx, reason: &str) {
        if let Some(prev) = self.pending_tool_capture.take() {
            cx.cancel_frame_capture(prev.capture_id);
            if let Some(tx) = prev.reply_tx {
                let _ = tx.send(json!({ "ok": false, "error": reason }));
            } else {
                self.state.codex_bridge.respond_tool_call_json(
                    prev.rpc_id,
                    false,
                    json!({ "ok": false, "error": reason }),
                );
            }
        }
    }

    pub(super) fn poll_live_twin(&mut self, cx: &mut Cx) -> bool {
        let requests = match self.state.phase9.live_twin.as_ref() {
            Some(bridge) => bridge.drain_requests(),
            None => return false,
        };
        if requests.is_empty() {
            return false;
        }
        let mut dirty = false;
        for req in requests {
            let reply = match req.cmd.as_str() {
                "twin_status" => json!({
                    "ok": true,
                    "twin": self.state.live_twin_status_json(),
                    "live_state": build_state_summary(&self.state),
                }),
                "twin_journal" => json!({
                    "ok": true,
                    "journal": self.state.export_action_journal(),
                }),
                "telemetry_push" => {
                    let src = req
                        .arguments
                        .get("source")
                        .and_then(Value::as_str)
                        .unwrap_or("external_hardware")
                        .to_string();
                    let mut map = std::collections::HashMap::new();
                    if let Some(obj) = req
                        .arguments
                        .get("joint_states")
                        .or_else(|| req.arguments.get("poses"))
                        .and_then(Value::as_object)
                    {
                        for (k, v) in obj {
                            if let Some(n) = v.as_f64() {
                                map.insert(k.clone(), n);
                            }
                        }
                    }
                    match self.state.ingest_hardware_joint_telemetry(&src, &map) {
                        Ok(v) => {
                            dirty = true;
                            v
                        }
                        Err(e) => json!({ "ok": false, "error": e }),
                    }
                }
                _ => {
                    if req.tool == "studio_capture_screen" {
                        self.cancel_pending_tool_capture(cx, "superseded by live twin capture");
                        self.close_screen_picker(cx);
                        let out_dir = screen_capture::fresh_capture_dir();
                        let raw_png = out_dir.join("live_twin_capture.png");
                        let capture_id = cx.capture_next_frame_to_file(raw_png.clone());
                        let note = req
                            .arguments
                            .get("note")
                            .and_then(Value::as_str)
                            .unwrap_or("")
                            .to_string();
                        self.pending_tool_capture = Some(PendingToolCapture {
                            rpc_id: Value::Null,
                            reply_tx: Some(req.reply_tx),
                            capture_id,
                            raw_png,
                            started_at: Cx::monotonic_now(),
                            note,
                        });
                        self.state.record_journal(
                            "twin_ipc",
                            "studio_capture_screen",
                            "跨进程 Twin 截取实时窗口画面",
                            req.arguments.clone(),
                        );
                        cx.redraw_all();
                        dirty = true;
                        continue;
                    } else if req.tool.is_empty() {
                        json!({ "ok": false, "error": "Missing tool name in live twin call" })
                    } else {
                        let (ok, payload, effects) =
                            dispatch_state_tool(&mut self.state, &req.tool, &req.arguments);
                        self.state.record_journal(
                            "twin_ipc",
                            &req.tool,
                            format!("跨进程 Twin 调用 {} ({})", req.tool, if ok { "ok" } else { "err" }),
                            req.arguments.clone(),
                        );
                        if effects.open_quote {
                            self.open_quote(cx);
                        }
                        if effects.start_animation || self.state.is_any_sim_playing() {
                            self.next_frame = cx.new_next_frame();
                        }
                        dirty = true;
                        payload
                    }
                }
            };
            let _ = req.reply_tx.send(reply);
        }
        if dirty {
            self.sync_ui(cx);
            cx.redraw_all();
        }
        dirty
    }

    pub(super) fn poll_codex_tool_calls(&mut self, cx: &mut Cx) -> bool {
        let mut dirty = self.poll_pending_tool_capture(cx);
        if !self.state.pending_studio_directives.is_empty() {
            let directives = std::mem::take(&mut self.state.pending_studio_directives);
            for (tool, args) in directives {
                let (ok, _, effects) = dispatch_state_tool(&mut self.state, &tool, &args);
                self.state.record_journal(
                    "agent",
                    &tool,
                    format!("Agent 指令 {tool} ({})", if ok { "ok" } else { "err" }),
                    args,
                );
                if effects.open_quote {
                    self.open_quote(cx);
                }
                if effects.start_animation || self.state.is_any_sim_playing() {
                    self.next_frame = cx.new_next_frame();
                }
                dirty = true;
            }
            self.sync_ui(cx);
            cx.redraw_all();
        }
        if self.state.pending_codex_tools.is_empty() {
            return dirty;
        }
        let queued = std::mem::take(&mut self.state.pending_codex_tools);
        for req in queued {
            self.execute_codex_tool(cx, req);
            dirty = true;
        }
        dirty
    }

    fn execute_codex_tool(&mut self, cx: &mut Cx, req: ToolCallRequest) {
        if req.tool == "studio_capture_screen" {
            self.cancel_pending_tool_capture(cx, "superseded by newer capture request");
            self.close_screen_picker(cx);
            let out_dir = screen_capture::fresh_capture_dir();
            let raw_png = out_dir.join("codex_tool_capture.png");
            let capture_id = cx.capture_next_frame_to_file(raw_png.clone());
            let note = req
                .arguments
                .get("note")
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_string();
            self.pending_tool_capture = Some(PendingToolCapture {
                rpc_id: req.rpc_id,
                reply_tx: None,
                capture_id,
                raw_png,
                started_at: Cx::monotonic_now(),
                note,
            });
            self.state
                .set_codex_stream_placeholder("Codex 正在截取最新画面以确认结果…");
            self.sync_ui(cx);
            cx.redraw_all();
            return;
        }

        let (ok, payload, effects) =
            dispatch_state_tool(&mut self.state, &req.tool, &req.arguments);
        self.state.record_journal(
            "agent",
            &req.tool,
            format!("Codex 调用 {} ({})", req.tool, if ok { "ok" } else { "err" }),
            req.arguments.clone(),
        );
        if effects.open_quote {
            self.open_quote(cx);
        }
        if effects.start_animation || self.state.is_any_sim_playing() {
            self.next_frame = cx.new_next_frame();
        }
        self.sync_ui(cx);
        cx.redraw_all();

        self.state
            .codex_bridge
            .respond_tool_call_json(req.rpc_id, ok, payload);
    }

    fn poll_pending_tool_capture(&mut self, cx: &mut Cx) -> bool {
        let Some(pending) = self.pending_tool_capture.as_ref() else {
            return false;
        };
        let ready = screen_capture::is_complete_png(&pending.raw_png);
        let timed_out = (Cx::monotonic_now() - pending.started_at) >= 1.5;
        if !ready && !timed_out {
            return false;
        }
        let Some(pending) = self.pending_tool_capture.take() else {
            return false;
        };
        if !ready {
            cx.cancel_frame_capture(pending.capture_id);
        }
        let ctx_val = self.build_codex_screen_context(cx, &[]);
        let png_size = ready
            .then(|| std::fs::metadata(&pending.raw_png).ok().map(|m| m.len()))
            .flatten()
            .unwrap_or(0);
        let summary = json!({
            "ok": true,
            "captured_image": ready,
            "png_path": ready.then(|| pending.raw_png.display().to_string()),
            "png_size_bytes": png_size,
            "note": pending.note,
            "live_state": build_state_summary(&self.state),
            "screen_context": ctx_val,
        });
        if let Some(tx) = pending.reply_tx {
            let _ = tx.send(summary);
        } else {
            let text = serde_json::to_string(&summary).unwrap_or_else(|_| "{}".into());
            self.state.codex_bridge.respond_tool_call(
                pending.rpc_id,
                true,
                text,
                ready.then_some(pending.raw_png),
            );
        }
        true
    }
}

/// Pure-state tool dispatcher callable from both the live `App` and unit tests.
pub(crate) fn dispatch_state_tool(
    state: &mut StudioState,
    tool: &str,
    args: &Value,
) -> (bool, Value, ToolUiSideEffects) {
    match tool {
        "studio_inspect_model" => handle_inspect_model(state, args),
        "studio_repair_geometry" => handle_repair_geometry(state, args),
        "studio_measure" => handle_measure(state, args),
        "studio_edit_geometry" => handle_edit_geometry(state, args),
        "studio_prep_process" => handle_prep_process(state, args),
        "studio_export_deliverable" => handle_export_deliverable(state, args),
        "studio_kinematics" => handle_kinematics(state, args),
        "studio_navigate" => handle_navigate(state, args),
        "studio_view_control" => handle_view_control(state, args),
        "studio_run_analysis" => handle_run_analysis(state, args),
        "studio_modify_design" => handle_modify_design(state, args),
        other => (
            false,
            json!({ "ok": false, "error": format!("unknown studio tool: {other}") }),
            ToolUiSideEffects::default(),
        ),
    }
}

fn handle_repair_geometry(
    state: &mut StudioState,
    args: &Value,
) -> (bool, Value, ToolUiSideEffects) {
    let fx = ToolUiSideEffects::default();
    if state.graph.is_none() {
        return (false, json!({ "ok": false, "error": "尚未载入模型" }), fx);
    }
    let mut opts: solid_geometry::repair::RepairOptions = match serde_json::from_value(args.clone()) {
        Ok(opts) => opts,
        Err(e) => return (false, json!({"ok": false, "error": e.to_string()}), fx),
    };
    if opts.strategy == solid_geometry::repair::RepairStrategy::Auto && !opts.allow_voxel_fallback {
        opts.strategy = solid_geometry::repair::RepairStrategy::Precision;
    }
    let strategy = opts.strategy;
    let limit = opts.deviation_limit();
    let part_hint = args.get("part").and_then(Value::as_str).map(str::trim).filter(|s| !s.is_empty());
    let scope = args.get("scope").and_then(Value::as_str).unwrap_or_else(|| {
        if part_hint.is_some() { "part" } else { "all_invalid" }
    });

    let target_ids: Vec<String> = match scope {
        "part" => {
            let resolved = if let Some(h) = part_hint {
                resolve_part_id(state, h).0
            } else if !state.selected_part_id.is_empty() {
                Some(state.selected_part_id.clone())
            } else {
                None
            };
            let Some(pid) = resolved else {
                return (
                    false,
                    json!({ "ok": false, "error": "未匹配到要修复的部件" }),
                    fx,
                );
            };
            vec![pid]
        }
        "branch" => {
            let anchor = match part_hint {
                Some(h) => resolve_part_id(state, h).0,
                None => Some(state.selected_part_id.clone()),
            };
            let Some(unit_id) = state
                .graph
                .as_ref()
                .and_then(|g| g.part_by_id(anchor.as_deref()?))
                .map(|p| p.unit_id.clone())
            else {
                return (false, json!({"ok": false, "error": "未匹配到修复分支"}), fx);
            };
            state
                .graph
                .as_ref()
                .map(|g| {
                    g.parts
                        .iter()
                        .filter(|p| p.unit_id == unit_id && !p.is_purchased() && !p.metrics.printable_solid())
                        .map(|p| p.part_id.clone())
                        .collect()
                })
                .unwrap_or_default()
        }
        "all_invalid" => Vec::new(),
        _ => return (false, json!({"ok": false, "error": "无效的修复范围"}), fx),
    };

    let ids = (scope != "all_invalid").then_some(target_ids.as_slice());
    match state.repair_with_options(ids, opts) {
        Ok(report) => {
            let ok = report.errors.is_empty() || report.repaired_count > 0;
            if scope == "part" && report.repaired_count > 0 {
                state.select_part(&target_ids[0]);
            }
            if report.repaired_count > 0 && state.top_stage == TopStage::Import {
                state.set_panel(crate::state::brief::Panel::Assets);
            }
            let summary_entries: Vec<Value> = report
                .entries
                .iter()
                .map(|e| {
                    json!({
                        "part_id": e.part_id,
                        "repair_process": e.process,
                        "method": e.method,
                        "repaired_watertight": e.repaired_watertight,
                        "volume_cm3": e.volume_cm3,
                        "before_open_edges": e.before.open_edges,
                        "before_non_manifold_edges": e.before.non_manifold_edges,
                        "before_flipped_edges": e.before.flipped_edges,
                        "after_boundary_edges": e.after.boundary_edges,
                        "after_triangles": e.after.triangle_count,
                        "after_shell_count": e.after.shell_count,
                        "sheet_thickness_mm": e.sheet_thickness_mm,
                        "deviation": e.deviation,
                        "steps": e.steps_applied,
                    })
                })
                .collect();
            (
                ok,
                json!({
                    "ok": ok,
                    "strategy": strategy,
                    "max_deviation_mm": limit,
                    "kernel_version": report.kernel_version,
                    "rejected_count": report.errors.len(),
                    "scope": scope,
                    "attempted_count": report.attempted_count,
                    "repaired_count": report.repaired_count,
                    "remaining_invalid_solids": report.remaining_invalid_solids,
                    "unit_tco": state.unit_budget_label(),
                    "tooling_budget": state.tooling_budget_label(),
                    "entries": summary_entries,
                    "errors": report.errors,
                    "live_state": build_state_summary(state),
                }),
                fx,
            )
        }
        Err(err) => (false, json!({ "ok": false, "error": err }), fx),
    }
}

fn handle_measure(
    state: &mut StudioState,
    args: &Value,
) -> (bool, Value, ToolUiSideEffects) {
    let fx = ToolUiSideEffects::default();
    if state.graph.is_none() {
        return (false, json!({ "ok": false, "error": "尚未载入模型" }), fx);
    }
    let kind = args.get("kind").and_then(Value::as_str).unwrap_or("part_dimensions");
    let tol = args
        .get("tolerance_mm")
        .and_then(Value::as_f64)
        .map(|v| v as f32)
        .unwrap_or(0.05);
    let resolve_or_active = |st: &StudioState, key: &str| -> Option<String> {
        if let Some(h) = args.get(key).and_then(Value::as_str).map(str::trim).filter(|s| !s.is_empty()) {
            resolve_part_id(st, h).0
        } else if !st.selected_part_id.is_empty() {
            Some(st.selected_part_id.clone())
        } else {
            st.graph.as_ref().and_then(|g| g.parts.first()).map(|p| p.part_id.clone())
        }
    };

    match kind {
        "part_dimensions" => {
            let Some(pid) = resolve_or_active(state, "part") else {
                return (false, json!({ "ok": false, "error": "未找到目标部件" }), fx);
            };
            state.select_part(&pid);
            match state.measure_part_with_3d_caliper(&pid) {
                Ok(m) => (
                    true,
                    json!({ "ok": true, "kind": kind, "measurement": m, "live_state": build_state_summary(state) }),
                    fx,
                ),
                Err(e) => (false, json!({ "ok": false, "error": e }), fx),
            }
        }
        "point_to_point" => {
            let pa = resolve_or_active(state, "part").unwrap_or_else(|| "assembly".into());
            let pb = args
                .get("part_b")
                .and_then(Value::as_str)
                .filter(|s| !s.trim().is_empty())
                .and_then(|h| resolve_part_id(state, h).0)
                .unwrap_or_else(|| pa.clone());
            let parse_pt = |key: &str| -> Option<[f32; 3]> {
                let arr = args.get(key)?.as_array()?;
                if arr.len() < 3 {
                    return None;
                }
                Some([
                    arr[0].as_f64()? as f32,
                    arr[1].as_f64()? as f32,
                    arr[2].as_f64()? as f32,
                ])
            };
            let pt_from_part = |st: &StudioState, pid: &str, max_corner: bool| -> [f32; 3] {
                st.graph
                    .as_ref()
                    .and_then(|g| g.parts.iter().find(|p| p.part_id == pid))
                    .map(|p| {
                        if max_corner {
                            p.metrics.bbox_max_mm
                        } else {
                            [
                                0.5 * (p.metrics.bbox_min_mm[0] + p.metrics.bbox_max_mm[0]),
                                0.5 * (p.metrics.bbox_min_mm[1] + p.metrics.bbox_max_mm[1]),
                                0.5 * (p.metrics.bbox_min_mm[2] + p.metrics.bbox_max_mm[2]),
                            ]
                        }
                    })
                    .unwrap_or([0.0, 0.0, 0.0])
            };
            let pt_a = parse_pt("point_a_mm").unwrap_or_else(|| pt_from_part(state, &pa, false));
            let pt_b = parse_pt("point_b_mm").unwrap_or_else(|| pt_from_part(state, &pb, pa == pb));
            let rep = state.set_ruler_points_mm(&pa, pt_a, &pb, pt_b);
            (
                true,
                json!({ "ok": true, "kind": kind, "ruler": rep, "live_state": build_state_summary(state) }),
                fx,
            )
        }
        "clear_ruler" => {
            state.clear_ruler_overlay();
            (
                true,
                json!({ "ok": true, "kind": kind, "cleared": true, "live_state": build_state_summary(state) }),
                fx,
            )
        }
        "topology_defects" => {
            let Some(pid) = resolve_or_active(state, "part") else {
                return (false, json!({ "ok": false, "error": "未找到目标部件" }), fx);
            };
            state.select_part(&pid);
            match state.diagnose_part_mesh(&pid) {
                Ok(d) => (
                    true,
                    json!({ "ok": true, "kind": kind, "part_id": pid, "defects": d, "live_state": build_state_summary(state) }),
                    fx,
                ),
                Err(e) => (false, json!({ "ok": false, "error": e }), fx),
            }
        }
        "part_pair" => {
            let Some(pa) = resolve_or_active(state, "part") else {
                return (false, json!({ "ok": false, "error": "缺少第一个部件 part" }), fx);
            };
            let Some(pb_hint) = args.get("part_b").and_then(Value::as_str).filter(|s| !s.trim().is_empty()) else {
                return (false, json!({ "ok": false, "error": "part_pair 模式需要提供 part_b" }), fx);
            };
            let Some(pb) = resolve_part_id(state, pb_hint).0 else {
                return (false, json!({ "ok": false, "error": format!("未找到第二个部件：{pb_hint}") }), fx);
            };
            state.select_part(&pa);
            match state.measure_part_pair_geometry(&pa, &pb, tol) {
                Ok(m) => {
                    state.push_receipt(format!(
                        "📏 {pa} ↔ {pb} · 最小间距 {:.2} mm · {}",
                        m.min_surface_distance_mm,
                        if m.interfering { "⚠ 存在干涉" } else { "✓ 无干涉" }
                    ));
                    (
                        true,
                        json!({ "ok": true, "kind": kind, "pair": m, "live_state": build_state_summary(state) }),
                        fx,
                    )
                }
                Err(e) => (false, json!({ "ok": false, "error": e }), fx),
            }
        }
        "interference" => match state.run_assembly_interference_highlight(tol) {
            Ok(rep) => (
                true,
                json!({ "ok": true, "kind": kind, "interference": rep, "live_state": build_state_summary(state) }),
                fx,
            ),
            Err(e) => (false, json!({ "ok": false, "error": e }), fx),
        },
        other => (
            false,
            json!({ "ok": false, "error": format!("unsupported measure kind: {other}") }),
            fx,
        ),
    }
}

fn handle_edit_geometry(
    state: &mut StudioState,
    args: &Value,
) -> (bool, Value, ToolUiSideEffects) {
    use solid_geometry::cad_ops::{BoolOp, CadOp};
    let fx = ToolUiSideEffects::default();
    if state.graph.is_none() {
        return (false, json!({ "ok": false, "error": "尚未载入模型" }), fx);
    }

    let pid = args
        .get("part")
        .and_then(Value::as_str)
        .filter(|s| !s.trim().is_empty())
        .and_then(|h| resolve_part_id(state, h).0)
        .or_else(|| (!state.selected_part_id.is_empty()).then(|| state.selected_part_id.clone()));
    let Some(pid) = pid else {
        return (false, json!({ "ok": false, "error": "未找到目标部件（请提供 part 参数）" }), fx);
    };

    // Part-with-part CSG Boolean path
    if args
        .get("op")
        .and_then(Value::as_str)
        .is_some_and(|s| s.eq_ignore_ascii_case("boolean_part"))
    {
        let Some(other_hint) = args
            .get("other_part")
            .and_then(Value::as_str)
            .filter(|s| !s.trim().is_empty())
        else {
            return (
                false,
                json!({ "ok": false, "error": "boolean_part 模式需要提供 other_part 参数" }),
                fx,
            );
        };
        let Some(other_pid) = resolve_part_id(state, other_hint).0 else {
            return (
                false,
                json!({ "ok": false, "error": format!("未找到第二个部件：{other_hint}") }),
                fx,
            );
        };
        let mode = match args
            .get("mode")
            .and_then(Value::as_str)
            .unwrap_or("subtract")
            .to_ascii_lowercase()
            .as_str()
        {
            "union" => BoolOp::Union,
            "intersect" => BoolOp::Intersect,
            _ => BoolOp::Subtract,
        };
        return match state.boolean_part_with_part(&pid, &other_pid, mode) {
            Ok(rep) => (
                true,
                json!({
                    "ok": true,
                    "edit": rep,
                    "live_state": build_state_summary(state),
                }),
                fx,
            ),
            Err(e) => (false, json!({ "ok": false, "error": e }), fx),
        };
    }

    // Single op shorthand or multi-op atomic batch
    let ops_res: Result<Vec<CadOp>, String> = if let Some(arr) = args.get("ops").and_then(Value::as_array) {
        arr.iter()
            .enumerate()
            .map(|(i, item)| {
                serde_json::from_value::<CadOp>(item.clone())
                    .map_err(|e| format!("ops[{i}] 参数格式错误：{e}"))
            })
            .collect()
    } else if args.get("op").is_some() {
        let mut single = args.clone();
        if let Some(obj) = single.as_object_mut() {
            obj.remove("part");
        }
        serde_json::from_value::<CadOp>(single)
            .map(|op| vec![op])
            .map_err(|e| format!("op 参数格式错误：{e}"))
    } else {
        Err("请提供 ops 数组或单步 op 参数".into())
    };

    let ops = match ops_res {
        Ok(v) => v,
        Err(e) => return (false, json!({ "ok": false, "error": e }), fx),
    };

    match state.edit_part_geometry(&pid, &ops) {
        Ok(rep) => (
            true,
            json!({
                "ok": true,
                "edit": rep,
                "live_state": build_state_summary(state),
            }),
            fx,
        ),
        Err(e) => (false, json!({ "ok": false, "error": e }), fx),
    }
}

fn handle_prep_process(
    state: &mut StudioState,
    args: &Value,
) -> (bool, Value, ToolUiSideEffects) {
    use solid_geometry::additive_prep::FdmOrientGoal;
    let fx = ToolUiSideEffects::default();
    if state.graph.is_none() {
        return (false, json!({ "ok": false, "error": "尚未载入模型" }), fx);
    }

    let process = args
        .get("process")
        .and_then(Value::as_str)
        .unwrap_or("fdm")
        .trim()
        .to_ascii_lowercase();
    let action = args
        .get("action")
        .and_then(Value::as_str)
        .unwrap_or(match process.as_str() {
            "sla" => "auto_prep",
            "sls" => "nest_3d",
            "cnc" => "gcode",
            "mold" => "dfm_audit",
            "sheet_metal" => "unfold",
            "vacuum_cast" => "analyze",
            _ => "nest_plates",
        })
        .trim()
        .to_ascii_lowercase();

    let resolve_single = |st: &StudioState| -> Option<String> {
        args.get("part")
            .and_then(Value::as_str)
            .filter(|s| !s.trim().is_empty())
            .and_then(|h| resolve_part_id(st, h).0)
            .or_else(|| (!st.selected_part_id.is_empty()).then(|| st.selected_part_id.clone()))
    };
    let resolve_list = |st: &StudioState| -> Vec<String> {
        let mut out = Vec::new();
        if let Some(arr) = args.get("parts").and_then(Value::as_array) {
            for item in arr {
                if let Some(h) = item.as_str().filter(|s| !s.trim().is_empty()) {
                    if let Some(pid) = resolve_part_id(st, h).0 {
                        if !out.contains(&pid) {
                            out.push(pid);
                        }
                    }
                }
            }
        }
        out
    };

    let result = match (process.as_str(), action.as_str()) {
        ("fdm", "auto_orient") => {
            let Some(pid) = resolve_single(state) else {
                return (false, json!({ "ok": false, "error": "未找到目标部件" }), fx);
            };
            let goal = match args
                .get("goal")
                .and_then(Value::as_str)
                .unwrap_or("min_support")
                .to_ascii_lowercase()
                .as_str()
            {
                "fastest" => FdmOrientGoal::Fastest,
                "max_strength" => FdmOrientGoal::MaxStrength,
                _ => FdmOrientGoal::MinSupport,
            };
            let apply = args.get("apply").and_then(Value::as_bool).unwrap_or(true);
            state.auto_orient_fdm_part(&pid, goal, apply)
        }
        ("fdm", "set_supports") => {
            let enabled = args
                .get("support_enabled")
                .and_then(Value::as_bool)
                .unwrap_or(true);
            let tree = args
                .get("tree_support")
                .and_then(Value::as_bool)
                .unwrap_or(true);
            if let Some(pid) = resolve_single(state) {
                state.select_part(&pid);
            }
            state.set_fdm_support_mode(enabled, tree);
            Ok(json!({
                "process": "fdm",
                "action": "set_supports",
                "part_id": state.selected_part_id,
                "support_enabled": state.slice_params.support_enabled,
                "tree_support": state.slice_params.tree_support,
                "support_style": if !enabled { "disabled" } else if tree { "tree_organic" } else { "normal" },
            }))
        }
        ("fdm", "nest_plates") => {
            let part_ids = resolve_list(state);
            let margin = args
                .get("margin_mm")
                .and_then(Value::as_f64)
                .map(|v| v as f32)
                .unwrap_or(5.0);
            let export_plate = args
                .get("export_plate_index")
                .and_then(Value::as_u64)
                .map(|v| v as usize);
            let tree_override = args.get("tree_support").and_then(Value::as_bool);
            if let Some(tree) = tree_override {
                state.slice_params.tree_support = tree;
            }
            state.nest_fdm_assembly_plates(&part_ids, [256.0; 3], margin, export_plate, tree_override)
        }
        ("sla", _) => {
            let Some(pid) = resolve_single(state) else {
                return (false, json!({ "ok": false, "error": "未找到目标 SLA 部件" }), fx);
            };
            let tilt = args.get("tilt_deg").and_then(Value::as_f64).map(|v| v as f32);
            let wall = args.get("wall_mm").and_then(Value::as_f64).unwrap_or(2.0);
            let hollow = args.get("hollow").and_then(Value::as_bool).unwrap_or(true);
            let drain = args.get("drain_holes").and_then(Value::as_bool).unwrap_or(true);
            let lattice = args.get("lattice").and_then(Value::as_bool).unwrap_or(true);
            let apply_geo = args
                .get("apply_geometry")
                .and_then(Value::as_bool)
                .unwrap_or(false);
            state.prep_sla_part(&pid, tilt, wall, hollow, drain, lattice, apply_geo)
        }
        ("sls", _) => {
            let part_ids = resolve_list(state);
            let grade = args.get("grade").and_then(Value::as_str);
            state.prep_sls_3d_pack(&part_ids, grade)
        }
        ("cnc", "afr") => {
            let Some(pid) = resolve_single(state) else {
                return (false, json!({ "ok": false, "error": "未找到目标 CNC 部件" }), fx);
            };
            let mat = args
                .get("material")
                .and_then(Value::as_str)
                .map(solid_geometry::cnc_cam::CncMaterial::parse_loose);
            let dia = args
                .get("tool_diameter_mm")
                .and_then(Value::as_f64)
                .map(|v| v as f32)
                .unwrap_or(6.0);
            state.run_cnc_afr(&pid, mat, dia)
        }
        ("cnc", _) => {
            let Some(pid) = resolve_single(state) else {
                return (false, json!({ "ok": false, "error": "未找到目标 CNC 部件" }), fx);
            };
            let mat = args
                .get("material")
                .and_then(Value::as_str)
                .map(solid_geometry::cnc_cam::CncMaterial::parse_loose);
            let rough = args
                .get("tool_diameter_mm")
                .and_then(Value::as_f64)
                .map(|v| v as f32);
            let finish = args
                .get("finish_tool_dia_mm")
                .and_then(Value::as_f64)
                .map(|v| v as f32);
            let post = args
                .get("post_processor")
                .and_then(Value::as_str)
                .map(solid_geometry::cnc_cam::PostProcessor::parse_loose);
            state.run_cnc_gcode(&pid, mat, rough, finish, post)
        }
        ("mold", "add_ribs") => {
            let Some(pid) = resolve_single(state) else {
                return (false, json!({ "ok": false, "error": "未找到目标注塑部件" }), fx);
            };
            let cnt = args
                .get("rib_count")
                .and_then(Value::as_u64)
                .map(|v| v as usize)
                .unwrap_or(2);
            let rib_t = args
                .get("thickness_mm")
                .and_then(Value::as_f64)
                .map(|v| v as f32);
            let rib_h = args
                .get("rib_height_mm")
                .and_then(Value::as_f64)
                .map(|v| v as f32);
            state.add_mold_ribs(&pid, cnt, rib_t, rib_h)
        }
        ("mold", _) => {
            let Some(pid) = resolve_single(state) else {
                return (false, json!({ "ok": false, "error": "未找到目标注塑部件" }), fx);
            };
            let axis = args.get("pull_axis").and_then(Value::as_str);
            let draft = args
                .get("min_draft_deg")
                .and_then(Value::as_f64)
                .map(|v| v as f32)
                .unwrap_or(1.0);
            state.run_mold_dfm_audit(&pid, axis, draft)
        }
        ("sheet_metal", "make_bracket") => {
            let Some(pid) = resolve_single(state) else {
                return (false, json!({ "ok": false, "error": "未找到目标钣金部件" }), fx);
            };
            let mat = args
                .get("material")
                .and_then(Value::as_str)
                .map(solid_geometry::sheet_metal::SheetMaterial::parse_loose);
            let t = args
                .get("thickness_mm")
                .and_then(Value::as_f64)
                .map(|v| v as f32)
                .unwrap_or(2.0);
            let fh = args
                .get("flange_height_mm")
                .and_then(Value::as_f64)
                .map(|v| v as f32)
                .unwrap_or(16.0);
            let add_pems = args
                .get("add_pem_holes")
                .and_then(Value::as_bool)
                .unwrap_or(true);
            let export_dxf = args
                .get("export_dxf")
                .and_then(Value::as_bool)
                .unwrap_or(true);
            state.convert_part_to_bent_sheet_metal(&pid, mat, t, fh, add_pems, export_dxf)
        }
        ("sheet_metal", _) => {
            let Some(pid) = resolve_single(state) else {
                return (false, json!({ "ok": false, "error": "未找到目标钣金部件" }), fx);
            };
            let mat = args
                .get("material")
                .and_then(Value::as_str)
                .map(solid_geometry::sheet_metal::SheetMaterial::parse_loose);
            let t_ov = args
                .get("thickness_mm")
                .and_then(Value::as_f64)
                .map(|v| v as f32);
            let k_ov = args
                .get("k_factor")
                .and_then(Value::as_f64)
                .map(|v| v as f32);
            let export_dxf = args
                .get("export_dxf")
                .and_then(Value::as_bool)
                .unwrap_or(action == "export_dxf");
            let assign = args
                .get("assign")
                .and_then(Value::as_bool)
                .unwrap_or(false);
            state.run_sheet_metal_unfold(&pid, mat, t_ov, k_ov, export_dxf, assign)
        }
        ("vacuum_cast", _) => {
            let Some(pid) = resolve_single(state) else {
                return (false, json!({ "ok": false, "error": "未找到目标硅胶复模部件" }), fx);
            };
            let resin = args
                .get("resin")
                .and_then(Value::as_str)
                .map(solid_geometry::vacuum_casting::VacuumResin::parse_loose);
            let qty = args
                .get("batch_qty")
                .and_then(Value::as_u64)
                .map(|v| v as u32);
            let assign = args
                .get("assign")
                .and_then(Value::as_bool)
                .unwrap_or(false);
            state.run_vacuum_casting_analysis(&pid, resin, qty, assign)
        }
        _ => Err(format!("不支持的工艺前处理组合：{process}/{action}")),
    };

    match result {
        Ok(prep) => (
            true,
            json!({
                "ok": true,
                "process": process,
                "action": action,
                "prep": prep,
                "live_state": build_state_summary(state),
            }),
            fx,
        ),
        Err(e) => (false, json!({ "ok": false, "error": e }), fx),
    }
}

fn handle_export_deliverable(
    state: &mut StudioState,
    args: &Value,
) -> (bool, Value, ToolUiSideEffects) {
    let fx = ToolUiSideEffects::default();
    let kind = args
        .get("kind")
        .and_then(Value::as_str)
        .unwrap_or("factory_pack")
        .trim()
        .to_ascii_lowercase();

    let resolve_part = |st: &StudioState| -> Option<String> {
        args.get("part")
            .and_then(Value::as_str)
            .filter(|s| !s.trim().is_empty())
            .and_then(|h| resolve_part_id(st, h).0)
            .or_else(|| (!st.selected_part_id.is_empty()).then(|| st.selected_part_id.clone()))
    };

    let result: Result<Value, String> = match kind.as_str() {
        "brep_step" => {
            let Some(pid) = resolve_part(state) else {
                return (false, json!({ "ok": false, "error": "未找到目标解析 STEP 部件" }), fx);
            };
            state.export_analytic_brep_step_part(&pid)
        }
        "drawing_gdt" => {
            let Some(pid) = resolve_part(state) else {
                return (false, json!({ "ok": false, "error": "未找到目标工程图部件" }), fx);
            };
            let sec_ax = args.get("section_axis").and_then(Value::as_str);
            let sec_ratio = args.get("section_ratio").and_then(Value::as_f64).map(|v| v as f32);
            let ra = args.get("surface_ra_um").and_then(Value::as_f64).map(|v| v as f32);
            let gen_tol = args.get("general_tolerance").and_then(Value::as_str);
            let custom_gdts = args
                .get("gdt_callouts")
                .and_then(Value::as_array)
                .map(|arr| {
                    arr.iter()
                        .filter_map(|item| {
                            let sym = solid_geometry::drawing_2d::GdtSymbol::parse_loose(
                                item.get("symbol").and_then(Value::as_str).unwrap_or("flatness"),
                            );
                            let tol = item
                                .get("tolerance_mm")
                                .and_then(Value::as_f64)
                                .unwrap_or(0.05) as f32;
                            Some(solid_geometry::drawing_2d::GdtCallout {
                                symbol: sym,
                                tolerance_mm: tol,
                                diameter_zone: item
                                    .get("diameter_zone")
                                    .and_then(Value::as_bool)
                                    .unwrap_or(false),
                                datum_ref: item
                                    .get("datum_ref")
                                    .and_then(Value::as_str)
                                    .unwrap_or("A")
                                    .to_string(),
                                feature_note: item
                                    .get("feature_note")
                                    .and_then(Value::as_str)
                                    .unwrap_or("CRITICAL FEATURE")
                                    .to_string(),
                            })
                        })
                        .collect::<Vec<_>>()
                });
            state.export_part_drawing_gdt(&pid, sec_ax, sec_ratio, ra, gen_tol, custom_gdts)
        }
        "cad_export" => {
            let fmt = args.get("format").and_then(Value::as_str).unwrap_or("glb");
            let part_opt = args
                .get("part")
                .and_then(Value::as_str)
                .filter(|s| !s.trim().is_empty())
                .and_then(|h| resolve_part_id(state, h).0);
            let whole = args
                .get("whole_assembly")
                .and_then(Value::as_bool)
                .unwrap_or(part_opt.is_none());
            state.export_cad_format(fmt, part_opt.as_deref(), whole)
        }
        "factory_pack" => {
            let pname = args.get("pack_name").and_then(Value::as_str);
            state.export_complete_factory_pack(pname)
        }
        "printer_probe" => {
            let proto = args
                .get("protocol")
                .and_then(Value::as_str)
                .map(solid_geometry::printer_link::PrinterProtocol::parse_loose);
            let host = args.get("host").and_then(Value::as_str);
            let port = args.get("port").and_then(Value::as_u64).map(|v| v as u16);
            let api_key = args.get("api_key").and_then(Value::as_str);
            let access = args.get("access_code").and_then(Value::as_str);
            let serial = args.get("serial_number").and_then(Value::as_str);
            Ok(state.probe_lan_printer(proto, host, port, api_key, access, serial))
        }
        "printer_send" => {
            let proto = args
                .get("protocol")
                .and_then(Value::as_str)
                .map(solid_geometry::printer_link::PrinterProtocol::parse_loose);
            let host = args.get("host").and_then(Value::as_str);
            let port = args.get("port").and_then(Value::as_u64).map(|v| v as u16);
            let api_key = args.get("api_key").and_then(Value::as_str);
            let access = args.get("access_code").and_then(Value::as_str);
            let fp = args.get("file_path").and_then(Value::as_str);
            let start = args
                .get("start_print")
                .and_then(Value::as_bool)
                .unwrap_or(false);
            state.send_to_lan_printer(proto, host, port, api_key, access, fp, start)
        }
        "printer_telemetry" => {
            if let Some(p) = args
                .get("protocol")
                .and_then(Value::as_str)
                .map(solid_geometry::printer_link::PrinterProtocol::parse_loose)
            {
                state.phase5.printer_endpoint.protocol = p;
            }
            if let Some(h) = args.get("host").and_then(Value::as_str).filter(|s| !s.trim().is_empty()) {
                state.phase5.printer_endpoint.host = h.trim().to_string();
            }
            if let Some(pt) = args.get("port").and_then(Value::as_u64) {
                state.phase5.printer_endpoint.port = pt as u16;
            }
            if let Some(k) = args.get("api_key").and_then(Value::as_str) {
                state.phase5.printer_endpoint.api_key = k.trim().to_string();
            }
            let mode = args
                .get("action")
                .and_then(Value::as_str)
                .unwrap_or("poll")
                .trim()
                .to_ascii_lowercase();
            match mode.as_str() {
                "start" => state.start_printer_telemetry_twin(),
                "stop" => {
                    state.stop_printer_telemetry_twin();
                    Ok(json!({ "active": false }))
                }
                _ => {
                    let tel = solid_geometry::printer_link::poll_printer_telemetry(
                        &state.phase5.printer_endpoint,
                    );
                    state.phase5.printer_lan_status = tel.detail.clone();
                    state.phase9.printer_live = Some(tel.clone());
                    serde_json::to_value(tel).map_err(|e| e.to_string())
                }
            }
        }
        "printer_control" => {
            if let Some(p) = args
                .get("protocol")
                .and_then(Value::as_str)
                .map(solid_geometry::printer_link::PrinterProtocol::parse_loose)
            {
                state.phase5.printer_endpoint.protocol = p;
            }
            if let Some(h) = args.get("host").and_then(Value::as_str).filter(|s| !s.trim().is_empty()) {
                state.phase5.printer_endpoint.host = h.trim().to_string();
            }
            if let Some(pt) = args.get("port").and_then(Value::as_u64) {
                state.phase5.printer_endpoint.port = pt as u16;
            }
            let act = args
                .get("action")
                .and_then(Value::as_str)
                .unwrap_or("pause");
            state.control_lan_printer(act)
        }
        other => Err(format!("不支持的交付导出类型：{other}")),
    };

    match result {
        Ok(deliverable) => (
            true,
            json!({
                "ok": true,
                "kind": kind,
                "deliverable": deliverable,
                "live_state": build_state_summary(state),
            }),
            fx,
        ),
        Err(e) => (false, json!({ "ok": false, "error": e }), fx),
    }
}

fn handle_kinematics(
    state: &mut StudioState,
    args: &Value,
) -> (bool, Value, ToolUiSideEffects) {
    let fx = ToolUiSideEffects::default();
    let action = args
        .get("action")
        .and_then(Value::as_str)
        .unwrap_or("inspect_joints")
        .trim()
        .to_ascii_lowercase();

    let resolve_part = |st: &StudioState| -> Option<String> {
        args.get("part")
            .and_then(Value::as_str)
            .filter(|s| !s.trim().is_empty())
            .and_then(|h| resolve_part_id(st, h).0)
            .or_else(|| (!st.selected_part_id.is_empty()).then(|| st.selected_part_id.clone()))
    };

    let result: Result<Value, String> = match action.as_str() {
        "inspect_joints" => match state.ensure_urdf_kinematics().cloned() {
            Ok(model) => {
                let movable = model.movable_joints();
                let joints: Vec<Value> = movable
                    .iter()
                    .map(|j| {
                        let cur = state
                            .phase7
                            .joint_angles
                            .get(&j.name)
                            .copied()
                            .unwrap_or(0.0);
                        json!({
                            "name": j.name,
                            "kind": j.kind,
                            "parent": j.parent,
                            "child": j.child,
                            "unit": if j.kind == "prismatic" { "mm" } else { "deg" },
                            "lower": j.to_user_unit(j.lower),
                            "upper": j.to_user_unit(j.upper),
                            "current": j.to_user_unit(cur),
                            "current_display": j.display_value(cur),
                        })
                    })
                    .collect();
                Ok(json!({
                    "robot_name": model.robot_name,
                    "link_count": model.links.len(),
                    "movable_count": joints.len(),
                    "active_joint_count": state.phase7.joint_angles.len(),
                    "joints": joints,
                }))
            }
            Err(e) => Err(e),
        },
        "set_pose" => {
            let mut map = std::collections::HashMap::new();
            if let Some(obj) = args.get("poses").and_then(Value::as_object) {
                for (k, v) in obj {
                    if let Some(num) = v.as_f64() {
                        map.insert(k.clone(), num);
                    }
                }
            }
            if let Some(j) = args
                .get("joint")
                .and_then(Value::as_str)
                .filter(|s| !s.trim().is_empty())
            {
                let v = args
                    .get("value")
                    .or_else(|| args.get("value_deg"))
                    .or_else(|| args.get("value_mm"))
                    .and_then(Value::as_f64)
                    .ok_or_else(|| "set_pose 需要提供 value（deg/mm）或 poses 映射".to_string());
                match v {
                    Ok(num) => {
                        map.insert(j.trim().to_string(), num);
                    }
                    Err(e) => return (false, json!({ "ok": false, "error": e }), fx),
                }
            }
            if map.is_empty() {
                Err("set_pose 需要提供 `joint`+`value` 或 `poses` 对象".into())
            } else {
                state.set_multi_joint_pose(&map)
            }
        }
        "reset_pose" => {
            state.reset_kinematics_pose();
            Ok(json!({
                "reset": true,
                "active_joint_count": state.phase7.joint_angles.len(),
            }))
        }
        "sweep_collisions" => {
            let joint = args
                .get("joint")
                .and_then(Value::as_str)
                .filter(|s| !s.trim().is_empty());
            let steps = args
                .get("steps")
                .and_then(Value::as_u64)
                .map(|v| (v as usize).clamp(5, 36))
                .unwrap_or(12);
            let jump = args
                .get("jump_to_worst")
                .and_then(Value::as_bool)
                .unwrap_or(true);
            state.run_kinematic_collision_sweep(joint, steps, jump)
        }
        "inspect_features" => {
            let Some(pid) = resolve_part(state) else {
                return (
                    false,
                    json!({ "ok": false, "error": "未找到目标部件以查看特征树" }),
                    fx,
                );
            };
            Ok(state.inspect_part_features(&pid))
        }
        "suppress_feature" => {
            let Some(pid) = resolve_part(state) else {
                return (
                    false,
                    json!({ "ok": false, "error": "未找到目标部件以切换特征抑制" }),
                    fx,
                );
            };
            let Some(fid) = args.get("feature_id").and_then(Value::as_u64).map(|v| v as u32) else {
                return (
                    false,
                    json!({ "ok": false, "error": "suppress_feature 缺少 feature_id 参数" }),
                    fx,
                );
            };
            let suppressed = args
                .get("suppressed")
                .and_then(Value::as_bool)
                .unwrap_or(true);
            state.toggle_feature_suppressed(&pid, fid, suppressed)
        }
        "tweak_feature" => {
            let Some(pid) = resolve_part(state) else {
                return (
                    false,
                    json!({ "ok": false, "error": "未找到目标部件以微调特征参数" }),
                    fx,
                );
            };
            let Some(fid) = args.get("feature_id").and_then(Value::as_u64).map(|v| v as u32) else {
                return (
                    false,
                    json!({ "ok": false, "error": "tweak_feature 缺少 feature_id 参数" }),
                    fx,
                );
            };
            let delta = args
                .get("delta_mm")
                .and_then(Value::as_f64)
                .unwrap_or(1.0) as f32;
            state.tweak_feature_param(&pid, fid, delta)
        }
        "delete_feature" => {
            let Some(pid) = resolve_part(state) else {
                return (
                    false,
                    json!({ "ok": false, "error": "未找到目标部件以删除特征" }),
                    fx,
                );
            };
            let Some(fid) = args.get("feature_id").and_then(Value::as_u64).map(|v| v as u32) else {
                return (
                    false,
                    json!({ "ok": false, "error": "delete_feature 缺少 feature_id 参数" }),
                    fx,
                );
            };
            state.delete_feature_node(&pid, fid)
        }
        "pose_fea" => {
            if let Some(obj) = args.get("poses").and_then(Value::as_object) {
                let mut map = std::collections::HashMap::new();
                for (k, v) in obj {
                    if let Some(num) = v.as_f64() {
                        map.insert(k.clone(), num);
                    }
                }
                if !map.is_empty() {
                    if let Err(e) = state.set_multi_joint_pose(&map) {
                        return (false, json!({ "ok": false, "error": e }), fx);
                    }
                }
            }
            let payload = args
                .get("payload_kg")
                .and_then(Value::as_f64)
                .map(|v| v as f32)
                .unwrap_or(state.fea_load_kg);
            state.run_kinematic_pose_fea(payload)
        }
        "twin_status" => Ok(state.live_twin_status_json()),
        "twin_journal" => Ok(state.export_action_journal()),
        other => Err(format!("不支持的 studio_kinematics 动作：{other}")),
    };

    match result {
        Ok(kinematics) => (
            true,
            json!({
                "ok": true,
                "action": action,
                "kinematics": kinematics,
                "live_state": build_state_summary(state),
            }),
            fx,
        ),
        Err(e) => (false, json!({ "ok": false, "error": e }), fx),
    }
}

fn expand_part_aliases(query: &str) -> Vec<String> {
    let q = query.trim().to_ascii_lowercase();
    let mut terms = vec![q.clone()];
    for (zh, en) in [
        ("底座", "base"),
        ("基座", "base"),
        ("底壳", "base"),
        ("上盖", "cover"),
        ("外壳", "shell"),
        ("机械臂", "arm"),
        ("上臂", "upper"),
        ("前臂", "forearm"),
        ("腕", "wrist"),
        ("夹爪", "gripper"),
        ("头", "head"),
        ("轮", "wheel"),
        ("支架", "bracket"),
    ] {
        if q.contains(zh) {
            terms.push(en.to_string());
        }
    }
    terms
}

/// Resolve a user/Codex part hint (`"base"`, `"base_link"`, `"底座"`) against the loaded graph.
/// Returns `(best_part_id, candidate_part_ids)`.
pub(crate) fn resolve_part_id(
    state: &StudioState,
    query: &str,
) -> (Option<String>, Vec<String>) {
    let Some(g) = &state.graph else {
        return (None, Vec::new());
    };
    let q = query.trim().to_ascii_lowercase();
    if q.is_empty() {
        return (None, Vec::new());
    }
    // 1. Exact case-insensitive match on part_id or display_name
    if let Some(p) = g
        .parts
        .iter()
        .find(|p| p.part_id.eq_ignore_ascii_case(&q) || p.display_name.eq_ignore_ascii_case(&q))
    {
        return (Some(p.part_id.clone()), vec![p.part_id.clone()]);
    }
    let terms = expand_part_aliases(&q);
    // 2. Prefix match on part_id (preferring shortest / primary link like `*_link` or exact stem)
    let mut prefix: Vec<&crate::model::PartNode> = g
        .parts
        .iter()
        .filter(|p| {
            let pid = p.part_id.to_ascii_lowercase();
            terms.iter().any(|t| pid.starts_with(t))
        })
        .collect();
    if !prefix.is_empty() {
        prefix.sort_by_key(|p| {
            let pid = p.part_id.to_ascii_lowercase();
            let link_rank = if pid.ends_with("_link") { 0usize } else { 1 };
            (link_rank, pid.len(), pid)
        });
        let ids: Vec<String> = prefix.iter().map(|p| p.part_id.clone()).collect();
        return (ids.first().cloned(), ids);
    }
    // 3. Substring match on part_id or display_name
    let mut contains: Vec<&crate::model::PartNode> = g
        .parts
        .iter()
        .filter(|p| {
            let pid = p.part_id.to_ascii_lowercase();
            let name = p.display_name.to_ascii_lowercase();
            terms.iter().any(|t| pid.contains(t) || name.contains(t))
        })
        .collect();
    contains.sort_by_key(|p| (p.part_id.len(), p.part_id.clone()));
    let ids: Vec<String> = contains.iter().map(|p| p.part_id.clone()).collect();
    (ids.first().cloned(), ids)
}

fn parse_adapt_process(s: &str) -> Option<AdaptProcess> {
    match s.trim().to_ascii_lowercase().as_str() {
        "fdm" | "fff" => Some(AdaptProcess::Fdm),
        "mold" | "injection" | "注塑" => Some(AdaptProcess::Mold),
        "cnc" | "mill" | "machining" => Some(AdaptProcess::Cnc),
        "sla" | "resin" | "msla" => Some(AdaptProcess::Sla),
        "sls" | "mjf" | "powder" => Some(AdaptProcess::Sls),
        "sheet_metal" | "sheet" | "钣金" => Some(AdaptProcess::SheetMetal),
        "vacuum_cast" | "vacuum" | "silicone" | "复模" | "硅胶复模" => Some(AdaptProcess::VacuumCast),
        _ => None,
    }
}

fn parse_process_kind(s: &str) -> Option<ProcessKind> {
    match s.trim().to_ascii_lowercase().as_str() {
        "fdm" | "fff" => Some(ProcessKind::Fdm),
        "mold" | "injection" | "注塑" => Some(ProcessKind::Mold),
        "cnc" | "mill" | "machining" => Some(ProcessKind::Cnc),
        "sla" | "resin" | "msla" => Some(ProcessKind::Sla),
        "sls" | "mjf" | "sls_mjf" => Some(ProcessKind::SlsMjf),
        _ => None,
    }
}

fn build_fea_summary_json(state: &StudioState) -> Value {
    let solved_parts: Vec<Value> = state
        .fea_cache
        .parts
        .values()
        .map(|p| {
            json!({
                "part_id": p.part_id,
                "display_name": p.display_name,
                "governing_stress_mpa": (p.governing_stress_mpa * 100.0).round() / 100.0,
                "yield_mpa": p.yield_mpa,
                "min_fos": (p.min_fos * 100.0).round() / 100.0,
                "tip_deflection_mm": (p.tip_deflection_mm * 1000.0).round() / 1000.0,
                "deflection_limit_mm": p.deflection_limit_mm,
                "at_risk": p.at_risk,
            })
        })
        .collect();
    json!({
        "complete": state.fea_cache.complete,
        "load_kg": state.fea_load_kg,
        "target_fos": state.fea_cache.target,
        "solved_count": state.fea_cache.parts.len(),
        "failed_count": state.fea_cache.part_errors.len(),
        "weakest_part_id": state.fea_cache.weakest_part_id,
        "weakest_part_name": state.fea_cache.weakest_part_name,
        "weakest_fos": (state.fea_cache.weakest_fos * 100.0).round() / 100.0,
        "peak_stress_mpa": (state.fea_cache.peak_stress_mpa * 100.0).round() / 100.0,
        "risk_count": state.fea_cache.risk_count,
        "fracture_count": state.fea_cache.fracture_count,
        "all_safe": state.fea_cache.all_safe,
        "note": state.fea_cache.note,
        "label": state.fea_cache.label(),
        "solved_parts": solved_parts,
        "failed_parts": state.fea_cache.part_errors,
    })
}

fn build_state_summary(state: &StudioState) -> Value {
    let ctx = state.context();
    let fdm_preview = match state.fdm_preview() {
        FdmPreview::Ready(sum) => json!({
            "status": "ready",
            "part_id": sum.part_id,
            "layer_count": sum.layer_count,
            "active_layer": state.active_layer,
            "total_moves": sum.total_moves,
            "print_time_min": (sum.print_time_min * 10.0).round() / 10.0,
            "filament_g": (sum.filament_g * 10.0).round() / 10.0,
            "material_cost_cny": (sum.material_cost_cny * 100.0).round() / 100.0,
            "infill_pct": state.slice_params.infill_pct,
            "infill_pattern": state.slice_params.infill_pattern,
            "nozzle_mm": state.slice_params.nozzle_mm,
        }),
        FdmPreview::Running(sec) => json!({
            "status": "running",
            "elapsed_sec": sec,
            "infill_pct": state.slice_params.infill_pct,
            "infill_pattern": state.slice_params.infill_pattern,
        }),
        FdmPreview::Blocked(edges) => json!({
            "status": "blocked_non_watertight",
            "boundary_edges": edges,
        }),
        FdmPreview::Failed(reason) => json!({
            "status": "failed",
            "reason": reason,
        }),
        FdmPreview::Idle => json!({
            "status": "idle",
            "layer_count": state.active_beads.as_ref().map_or(0, |b| b.layer_count),
            "infill_pct": state.slice_params.infill_pct,
            "infill_pattern": state.slice_params.infill_pattern,
        }),
    };

    let (view_mode, color_mode, peel_factor, assembly_name, part_count, invalid_solids) =
        if let Some(g) = &state.graph {
            (
                format!("{:?}", g.view_mode),
                format!("{:?}", g.color_mode),
                g.peel_factor,
                g.assembly_name.clone(),
                g.parts.len(),
                g.invalid_solids(),
            )
        } else {
            (
                "None".into(),
                "None".into(),
                0.0,
                String::new(),
                0,
                0,
            )
        };

    let active_part = state.active_part().map(|p| {
        let spec = state.phase4.specialty_assignments.get(&p.part_id);
        let assigned_lbl = spec
            .map(|s| s.process_label.as_str())
            .unwrap_or_else(|| p.assigned_process.display_label());
        json!({
            "part_id": p.part_id,
            "display_name": p.display_name,
            "unit_id": p.unit_id,
            "assigned_process": assigned_lbl,
            "specialty_assignment": spec,
            "repair_process": state.repair_process(p),
            "repair_guidance": state.repair_process(p).map(|r| r.guidance()),
            "recommended_process": p.recommended_process.display_label(),
            "bbox_mm": p.metrics.bbox_size_mm,
            "volume_cm3": (p.metrics.volume_cm3 * 100.0).round() / 100.0,
            "watertight": p.metrics.printable_solid(),
            "current_price": p.current_price,
        })
    });

    json!({
        "loaded": state.graph.is_some(),
        "assembly_name": assembly_name,
        "part_count": part_count,
        "invalid_solids": invalid_solids,
        "screen": format!("{:?}", state.screen),
        "top_stage": format!("{:?}", state.top_stage),
        "zoom_level": ctx.level,
        "zoom_title": ctx.title,
        "selected_part_id": state.selected_part_id,
        "expanded_unit_id": state.expanded_unit_id,
        "active_part": active_part,
        "adapt_process": format!("{:?}", state.adapt_process),
        "adapt_sub_tab": format!("{:?}", state.adapt_sub_tab),
        "adapt_scope": format!("{:?}", state.adapt_scope),
        "mold_sub_mode": format!("{:?}", state.mold.sub_mode),
        "mold_material": state.mold.material_id,
        "mold_cooling": state.mold.cooling_type.label(),
        "cnc_sub_mode": format!("{:?}", state.cnc.sub_mode),
        "sla_sub_mode": format!("{:?}", state.sla.sub_mode),
        "ship_view_mode": format!("{:?}", state.ship_view_mode),
        "view_mode": view_mode,
        "color_mode": color_mode,
        "peel_factor": (peel_factor * 100.0).round() / 100.0,
        "orthographic": state.orthographic,
        "fullscreen": state.fullscreen,
        "batch_qty": state.batch_qty,
        "strategy": format!("{:?}", state.strategy),
        "tco": {
            "unit_tco_cny": (state.tco_cache.active_unit_tco_cny * 100.0).round() / 100.0,
            "tooling_cny": (state.tco_cache.active_tooling_cny * 100.0).round() / 100.0,
            "zero_mold_tco_cny": (state.tco_cache.zero_mold_tco_at_batch * 100.0).round() / 100.0,
            "hybrid_tco_cny": (state.tco_cache.hybrid_tco_at_batch * 100.0).round() / 100.0,
            "steel_tco_cny": (state.tco_cache.steel_tco_at_batch * 100.0).round() / 100.0,
            "unpriced": state.tco_cache.unpriced,
            "unit_budget_label": state.unit_budget_label(),
            "tooling_budget_label": state.tooling_budget_label(),
        },
        "fea": build_fea_summary_json(state),
        "fdm_slice": fdm_preview,
        "kinematics": {
            "movable_joint_count": state.phase7.kinematics.as_ref().map_or(0, |m| m.movable_joints().len()),
            "active_joint_count": state.phase7.joint_angles.len(),
            "async_job_active": state.phase7.job_active,
        },
    })
}

fn handle_inspect_model(
    state: &mut StudioState,
    args: &Value,
) -> (bool, Value, ToolUiSideEffects) {
    let query = args
        .get("query")
        .and_then(Value::as_str)
        .unwrap_or("")
        .trim();
    let include_parts = args
        .get("include_parts")
        .and_then(Value::as_bool)
        .unwrap_or(true);
    let mut summary = build_state_summary(state);
    if let Some(g) = &state.graph {
        let units: Vec<Value> = g
            .units
            .iter()
            .map(|u| {
                json!({
                    "unit_id": u.unit_id,
                    "display_name": u.display_name,
                    "process": u.process.display_label(),
                    "part_count": u.part_ids.len(),
                    "locked_indivisible": u.locked_indivisible,
                    "unit_cost_cny": (u.unit_cost_cny * 100.0).round() / 100.0,
                    "tooling_cost_cny": (u.tooling_cost_cny * 100.0).round() / 100.0,
                })
            })
            .collect();
        summary["units"] = Value::Array(units);
        summary["subsystems"] = state.subsystems_inspect_json();

        if include_parts {
            let terms = if query.is_empty() {
                Vec::new()
            } else {
                expand_part_aliases(query)
            };
            let parts: Vec<Value> = g
                .parts
                .iter()
                .filter(|p| {
                    if terms.is_empty() {
                        return true;
                    }
                    let pid = p.part_id.to_ascii_lowercase();
                    let name = p.display_name.to_ascii_lowercase();
                    let uid = p.unit_id.to_ascii_lowercase();
                    let proc = p.assigned_process.short_tag().to_ascii_lowercase();
                    terms.iter().any(|t| {
                        pid.contains(t) || name.contains(t) || uid.contains(t) || proc.contains(t)
                    })
                })
                .take(60)
                .map(|p| {
                    let fea = state.fea_cache.parts.get(&p.part_id).map(|f| {
                        json!({
                            "stress_mpa": (f.governing_stress_mpa * 100.0).round() / 100.0,
                            "min_fos": (f.min_fos * 100.0).round() / 100.0,
                            "tip_deflection_mm": (f.tip_deflection_mm * 1000.0).round() / 1000.0,
                            "at_risk": f.at_risk,
                        })
                    });
                    let spec = state.phase4.specialty_assignments.get(&p.part_id);
                    let assigned_lbl = spec
                        .map(|s| s.process_label.as_str())
                        .unwrap_or_else(|| p.assigned_process.display_label());
                    json!({
                        "part_id": p.part_id,
                        "display_name": p.display_name,
                        "unit_id": p.unit_id,
                        "subsystem_path": state.subsystems.path(&p.part_id),
                        "assigned_process": assigned_lbl,
                        "specialty_assignment": spec,
                        "repair_process": state.repair_process(p),
                        "repair_guidance": state.repair_process(p).map(|r| r.guidance()),
                        "recommended_process": p.recommended_process.display_label(),
                        "bbox_mm": [
                            (p.metrics.bbox_size_mm[0] * 10.0).round() / 10.0,
                            (p.metrics.bbox_size_mm[1] * 10.0).round() / 10.0,
                            (p.metrics.bbox_size_mm[2] * 10.0).round() / 10.0,
                        ],
                        "volume_cm3": (p.metrics.volume_cm3 * 100.0).round() / 100.0,
                        "watertight": p.metrics.printable_solid(),
                        "boundary_edges": p.metrics.boundary_edges,
                        "current_price": p.current_price,
                        "fea": fea,
                        "fea_error": state.fea_cache.part_errors.get(&p.part_id),
                    })
                })
                .collect();
            summary["matched_part_count"] = json!(parts.len());
            summary["parts"] = Value::Array(parts);
        }
    }
    summary["ok"] = json!(true);
    (true, summary, ToolUiSideEffects::default())
}

fn handle_navigate(
    state: &mut StudioState,
    args: &Value,
) -> (bool, Value, ToolUiSideEffects) {
    if state.graph.is_none() {
        return (
            false,
            json!({ "ok": false, "error": "当前未载入 3D 装配模型，无法切换舞台或部件。" }),
            ToolUiSideEffects::default(),
        );
    }

    let mut effects = ToolUiSideEffects::default();
    let mut actions_taken: Vec<String> = Vec::new();
    let mut resolved_part: Option<String> = None;
    let mut candidates: Vec<String> = Vec::new();

    if let Some(part_hint) = args.get("part").and_then(Value::as_str).filter(|s| !s.trim().is_empty()) {
        let (best, cands) = resolve_part_id(state, part_hint);
        candidates = cands;
        let Some(pid) = best else {
            return (
                false,
                json!({
                    "ok": false,
                    "error": format!("未在当前模型中找到匹配 '{part_hint}' 的部件，请先调用 studio_inspect_model 查看部件列表。"),
                }),
                effects,
            );
        };
        resolved_part = Some(pid);
    }

    let stage_arg = args.get("stage").and_then(Value::as_str).map(str::to_ascii_lowercase);
    let process_arg = args.get("process").and_then(Value::as_str).and_then(parse_adapt_process);
    let sub_tab_arg = args.get("sub_tab").and_then(Value::as_str).map(str::to_ascii_lowercase);
    let mold_sub = args.get("mold_sub_mode").and_then(Value::as_str).map(str::to_ascii_lowercase);
    let cnc_sub = args.get("cnc_sub_mode").and_then(Value::as_str).map(str::to_ascii_lowercase);
    let sla_sub = args.get("sla_sub_mode").and_then(Value::as_str).map(str::to_ascii_lowercase);
    let ship_view = args.get("ship_view").and_then(Value::as_str).map(str::to_ascii_lowercase);
    let scope_arg = args.get("scope").and_then(Value::as_str).map(str::to_ascii_lowercase);
    let panel_arg = args.get("panel").and_then(Value::as_str).map(str::to_ascii_lowercase);
    let zoom_level = args.get("zoom_level").and_then(Value::as_u64).map(|v| v.min(3) as u8);

    // Infer target process from explicit sub-mode if `process` was omitted.
    let inferred_process = process_arg
        .or_else(|| mold_sub.as_ref().map(|_| AdaptProcess::Mold))
        .or_else(|| cnc_sub.as_ref().map(|_| AdaptProcess::Cnc))
        .or_else(|| sla_sub.as_ref().map(|_| AdaptProcess::Sla));

    if let Some(sv) = ship_view.as_deref() {
        state.enter_ship_stage();
        let mode = match sv {
            "assembly_guide" => ShipViewMode::AssemblyGuide,
            "bom_rfq" => ShipViewMode::BomRfq,
            _ => ShipViewMode::Dual3D2D,
        };
        state.set_ship_view_mode(mode);
        actions_taken.push(format!("4 Ship / {}", mode.label()));
    } else if let Some(proc) = inferred_process {
        if let Some(m) = mold_sub.as_deref() {
            state.mold.sub_mode = match m {
                "dfm_morph" => MoldSubMode::DfmMorph,
                "moldflow" => MoldSubMode::Moldflow,
                "cooling_warpage" => MoldSubMode::CoolingWarpage,
                _ => MoldSubMode::Demold,
            };
        }
        if let Some(c) = cnc_sub.as_deref() {
            state.cnc.sub_mode = match c {
                "three_axis_flip" => CncSubMode::ThreeAxisFlip,
                "collision_check" => CncSubMode::CollisionCheck,
                _ => CncSubMode::FiveAxis,
            };
        }
        state.enter_adapt_process(proc, resolved_part.as_deref());
        if let Some(sl) = sla_sub.as_deref() {
            let sm = match sl {
                "hollow_section" => SlaSubMode::HollowSection,
                "support_contacts" => SlaSubMode::SupportContacts,
                _ => SlaSubMode::VatPullUp,
            };
            state.set_sla_sub_mode(sm);
        }
        actions_taken.push(format!(
            "3 Adapt / {} ({})",
            proc.label(),
            state.selected_part_id
        ));
        effects.start_animation = state.is_any_sim_playing();
    } else if let Some(st) = sub_tab_arg.as_deref() {
        if let Some(pid) = resolved_part.as_deref() {
            state.select_part(pid);
        }
        let tab = match st {
            "wall_sizing" => AdaptSubTab::WallSizing,
            "datum_lock" => AdaptSubTab::DatumLock,
            "physical_fit" => AdaptSubTab::PhysicalFit,
            _ => AdaptSubTab::ProcessSim,
        };
        state.enter_adapt_sub_tab(tab);
        actions_taken.push(format!("3 Adapt / {}", tab.label()));
    } else if let Some(stage) = stage_arg.as_deref() {
        match stage {
            "import" => {
                state.enter_import_stage();
                actions_taken.push("1 Import".into());
            }
            "allocate" => {
                state.enter_allocate_stage();
                actions_taken.push("2 Allocate".into());
            }
            "adapt" => {
                state.enter_adapt_process(state.adapt_process, resolved_part.as_deref());
                actions_taken.push(format!(
                    "3 Adapt / {} ({})",
                    state.adapt_process.label(),
                    state.selected_part_id
                ));
            }
            "ship" => {
                state.enter_ship_stage();
                actions_taken.push("4 Ship".into());
            }
            other => {
                return (
                    false,
                    json!({ "ok": false, "error": format!("unknown stage: {other}") }),
                    effects,
                );
            }
        }
        if let Some(pid) = resolved_part.as_deref() {
            if stage != "adapt" {
                state.select_part(pid);
                actions_taken.push(format!("选中 {pid}"));
            }
        }
    } else if let Some(pid) = resolved_part.as_deref() {
        if state.top_stage == TopStage::Adapt {
            state.select_part_in_adapt(pid);
        } else {
            state.select_part(pid);
        }
        actions_taken.push(format!("选中 {pid}"));
    }

    if let Some(sc) = scope_arg.as_deref() {
        let scope = match sc {
            "indivisible_unit" => AdaptScopeMode::IndivisibleUnit,
            _ => AdaptScopeMode::SinglePart,
        };
        state.set_adapt_scope(scope);
        actions_taken.push(format!("范围 {:?}", scope));
    }

    if let Some(panel) = panel_arg.as_deref() {
        state.left_open = true;
        match panel {
            "goals" => {
                state.set_panel(crate::state::brief::Panel::Goals);
                actions_taken.push("面板: 目标".into());
            }
            "assets" | "tree" => {
                state.set_panel(crate::state::brief::Panel::Assets);
                actions_taken.push("面板: 装配树".into());
            }
            "zones" => {
                state.set_panel(crate::state::brief::Panel::Zones);
                actions_taken.push("面板: 区域".into());
            }
            "load" | "fea" => {
                state.set_panel(crate::state::brief::Panel::Assets);
                state.set_color_mode(ColorCodeMode::StressHeatmap);
                actions_taken.push("面板: 受力".into());
            }
            _ => {}
        }
    }

    if let Some(zl) = zoom_level {
        let id = resolved_part
            .as_deref()
            .filter(|_| zl >= 2)
            .unwrap_or(if zl == 3 {
                state.selected_part_id.as_str()
            } else {
                ""
            })
            .to_string();
        state.zoom_to(zl, &id);
        actions_taken.push(format!("L{zl}"));
    }

    if !actions_taken.is_empty() {
        state.push_receipt(format!("✦ Codex 已切换 · {}", actions_taken.join(" · ")));
    }

    (
        true,
        json!({
            "ok": true,
            "actions": actions_taken,
            "resolved_part": resolved_part,
            "matched_candidates": candidates,
            "state": build_state_summary(state),
        }),
        effects,
    )
}

fn handle_view_control(
    state: &mut StudioState,
    args: &Value,
) -> (bool, Value, ToolUiSideEffects) {
    let mut effects = ToolUiSideEffects::default();
    let mut actions_taken: Vec<String> = Vec::new();

    if let Some(peel) = args.get("peel_percent").and_then(Value::as_f64) {
        let pct = (peel as f32).clamp(0.0, 100.0);
        if !matches!(state.top_stage, TopStage::Import | TopStage::Allocate) {
            state.enter_import_stage();
        }
        state.set_peel_factor(pct / 100.0);
        actions_taken.push(format!("掀开 {pct:.0}%"));
        effects.start_animation = true;
    }

    if let Some(vm) = args.get("view_mode").and_then(Value::as_str) {
        let mode = match vm.to_ascii_lowercase().as_str() {
            "full" => Some(PeelViewMode::Full),
            "peel" => Some(PeelViewMode::Peel),
            "interior" => Some(PeelViewMode::Interior),
            "section" => Some(PeelViewMode::Section),
            _ => None,
        };
        if let Some(m) = mode {
            state.set_view_mode(m);
            actions_taken.push(format!("视图 {:?}", m));
            effects.start_animation = true;
        }
    }

    if let Some(cm) = args.get("color_mode").and_then(Value::as_str) {
        let mode = match cm.to_ascii_lowercase().as_str() {
            "process" => Some(ColorCodeMode::Process),
            "progress" => Some(ColorCodeMode::Progress),
            "material" => Some(ColorCodeMode::Material),
            "cost" => Some(ColorCodeMode::CostHeatmap),
            "stress" => Some(ColorCodeMode::StressHeatmap),
            _ => None,
        };
        if let Some(m) = mode {
            state.set_color_mode(m);
            actions_taken.push(m.label().to_string());
        }
    }

    if let Some(cam) = args.get("camera_view").and_then(Value::as_str) {
        let view = match cam.to_ascii_lowercase().as_str() {
            "front" => Some(CameraView::Front),
            "back" => Some(CameraView::Back),
            "top" => Some(CameraView::Top),
            "bottom" => Some(CameraView::Bottom),
            "left" => Some(CameraView::Left),
            "right" => Some(CameraView::Right),
            "home" => Some(CameraView::Home),
            "orthographic" => Some(CameraView::Orthographic),
            "perspective" => Some(CameraView::Perspective),
            _ => None,
        };
        if let Some(v) = view {
            if !matches!(state.top_stage, TopStage::Import | TopStage::Allocate) {
                state.enter_import_stage();
            }
            state.change_camera(v);
            actions_taken.push(v.label().to_string());
        }
    }

    if let Some(axis_s) = args.get("section_axis").and_then(Value::as_str) {
        let low = axis_s.to_ascii_lowercase();
        if low == "off" {
            state.hide_section();
            actions_taken.push("关闭剖切".into());
        } else {
            let axis = match low.as_str() {
                "x" => Some(SectionAxis::X),
                "y" => Some(SectionAxis::Y),
                "z" => Some(SectionAxis::Z),
                _ => None,
            };
            if let Some(a) = axis {
                if !matches!(state.top_stage, TopStage::Import | TopStage::Allocate) {
                    state.enter_import_stage();
                }
                let ratio = args
                    .get("section_percent")
                    .and_then(Value::as_f64)
                    .map(|p| (p as f32 / 100.0).clamp(0.01, 0.99))
                    .unwrap_or(0.5);
                let rev = args
                    .get("section_reverse")
                    .and_then(Value::as_bool)
                    .unwrap_or(false);
                state.move_section(a, ratio, rev, true);
                actions_taken.push(format!("{:?} 轴剖切 {:.0}%", a, ratio * 100.0));
            }
        }
    }

    if let Some(fs) = args.get("fullscreen").and_then(Value::as_bool) {
        state.fullscreen = fs;
        actions_taken.push(if fs { "全屏" } else { "退出全屏" }.into());
    }

    if let Some(phase) = args.get("sim_phase").and_then(Value::as_f64) {
        state.set_sim_phase(phase as f32);
        actions_taken.push(format!("进度 {:.0}%", (phase * 100.0).clamp(0.0, 100.0)));
    }

    if let Some(layer) = args.get("fdm_layer").and_then(Value::as_u64) {
        state.set_active_layer(layer as u32);
        actions_taken.push(format!("第 {layer} 层"));
    }

    if let Some(play) = args.get("play_sim").and_then(Value::as_bool) {
        let playing = state.is_any_sim_playing();
        if play != playing {
            state.toggle_sim_play();
        }
        effects.start_animation = state.is_any_sim_playing();
        actions_taken.push(if play { "播放仿真" } else { "暂停仿真" }.into());
    }

    if !actions_taken.is_empty() {
        state.push_receipt(format!("✦ Codex 调视口 · {}", actions_taken.join(" · ")));
    }

    (
        true,
        json!({
            "ok": true,
            "actions": actions_taken,
            "state": build_state_summary(state),
        }),
        effects,
    )
}

fn handle_run_analysis(
    state: &mut StudioState,
    args: &Value,
) -> (bool, Value, ToolUiSideEffects) {
    if state.graph.is_none() {
        return (
            false,
            json!({ "ok": false, "error": "当前未载入 3D 模型，无法运行工程分析。" }),
            ToolUiSideEffects::default(),
        );
    }
    let Some(kind) = args.get("kind").and_then(Value::as_str) else {
        return (
            false,
            json!({ "ok": false, "error": "missing required parameter: kind" }),
            ToolUiSideEffects::default(),
        );
    };
    let mut effects = ToolUiSideEffects::default();

    let resolved_part = if let Some(hint) = args
        .get("part")
        .and_then(Value::as_str)
        .filter(|s| !s.trim().is_empty())
    {
        let (best, _) = resolve_part_id(state, hint);
        if best.is_none() {
            return (
                false,
                json!({
                    "ok": false,
                    "error": format!("未找到匹配 '{hint}' 的部件，请先调用 studio_inspect_model 确认 part_id。"),
                }),
                effects,
            );
        }
        best
    } else {
        None
    };

    let analysis_detail = match kind.to_ascii_lowercase().as_str() {
        "fea_stress" => {
            let load = args
                .get("load_kg")
                .and_then(Value::as_f64)
                .map(|v| (v as f32).clamp(0.01, 20.0))
                .unwrap_or(state.fea_load_kg);
            let scope_arg = args
                .get("scope")
                .and_then(Value::as_str)
                .map(str::to_ascii_lowercase);
            if !matches!(state.top_stage, TopStage::Import | TopStage::Allocate) {
                state.enter_import_stage();
            }
            // Open Studio's native `受力` left workbench (Panel::Assets + StressHeatmap) so
            // per-part FEA cards & colored stress badges appear right beside the 3D heatmap!
            state.left_open = true;
            state.set_panel(crate::state::brief::Panel::Assets);
            if let Some(pid) = resolved_part.as_deref() {
                state.select_part(pid);
                let target_zoom = match scope_arg.as_deref() {
                    Some("assembly") => 0u8,
                    Some("part") => 3u8,
                    _ => 1u8, // Default: focus the part's L1 subsystem/branch (e.g. entire base)!
                };
                if target_zoom == 0 {
                    state.zoom_to(0, "");
                } else {
                    state.zoom_to(target_zoom, pid);
                }
            } else if state.context().level > 0 {
                state.zoom_to(0, "");
            }

            let scenario_arg = args.get("scenario").and_then(Value::as_str);
            let axis_arg = args.get("force_axis").and_then(Value::as_str);
            let fixed_arg = args.get("fixed_face").and_then(Value::as_str);
            let loaded_arg = args.get("loaded_face").and_then(Value::as_str);
            let fos_arg = args.get("target_fos").and_then(Value::as_f64).map(|v| v as f32);
            let disp_arg = args.get("max_deflection_mm").and_then(Value::as_f64);
            let fdm_deg_arg = args.get("fdm_orientation_deg").and_then(Value::as_u64).map(|v| v as u16);

            let has_custom_bc = scenario_arg.is_some()
                || axis_arg.is_some()
                || fixed_arg.is_some()
                || loaded_arg.is_some()
                || fos_arg.is_some()
                || disp_arg.is_some()
                || fdm_deg_arg.is_some();

            let boundary_applied = if has_custom_bc {
                match state.configure_fea_boundary(
                    resolved_part.as_deref(),
                    scenario_arg,
                    axis_arg,
                    fixed_arg,
                    loaded_arg,
                    Some(load),
                    fos_arg,
                    disp_arg,
                    fdm_deg_arg,
                ) {
                    Ok(v) => Some(v),
                    Err(e) => return (false, json!({ "ok": false, "error": e }), ToolUiSideEffects::default()),
                }
            } else {
                state.set_fea_load_kg(load);
                None
            };
            state.refresh_v3_analyses();
            let part_stress = resolved_part
                .as_deref()
                .or((!state.selected_part_id.is_empty()).then_some(state.selected_part_id.as_str()))
                .and_then(|pid| state.fea_cache.parts.get(pid))
                .map(|p| {
                    json!({
                        "part_id": p.part_id,
                        "display_name": p.display_name,
                        "governing_stress_mpa": (p.governing_stress_mpa * 100.0).round() / 100.0,
                        "yield_mpa": p.yield_mpa,
                        "min_fos": (p.min_fos * 100.0).round() / 100.0,
                        "tip_deflection_mm": (p.tip_deflection_mm * 1000.0).round() / 1000.0,
                        "deflection_limit_mm": p.deflection_limit_mm,
                        "at_risk": p.at_risk,
                        "fracture_danger": p.fracture_danger,
                    })
                });
            state.push_receipt(format!("✦ Codex 受力分析 · {load:.2} kg 热图已开启"));
            let solving_async = state.fea_cache.note == "正在逐件求解";
            let fea_detail = build_fea_summary_json(state);
            json!({
                "kind": "fea_stress",
                "status": if solving_async { "solving_async" } else if state.fea_cache.complete { "complete" } else if !state.fea_cache.parts.is_empty() { "partial_results_visible" } else { "incomplete" },
                "boundary_case": boundary_applied,
                "critical_check": state.fea_cache.critical_check(),
                "selected_part_stress": part_stress,
                "fea": fea_detail,
            })
        }
        "wall_sizing" => {
            if let Some(pid) = resolved_part.as_deref() {
                state.select_part(pid);
            }
            if let Some(load) = args.get("load_kg").and_then(Value::as_f64) {
                state.set_fea_load_kg((load as f32).clamp(0.01, 20.0));
            }
            state.enter_adapt_sub_tab(AdaptSubTab::WallSizing);
            state.push_receipt("✦ Codex 已启动壁厚与加强筋反算");
            let ws = &state.wall_sizing;
            json!({
                "kind": "wall_sizing",
                "part_id": ws.part_id,
                "load_kg": ws.load_kg,
                "target_safety": ws.target_safety,
                "orig_wall_mm": ws.orig_wall_mm,
                "orig_safety": ws.orig_safety,
                "orig_deflection_mm": ws.orig_deflection_mm,
                "max_deflection_mm": ws.max_deflection_mm,
            })
        }
        "datum_lock" => {
            if let Some(pid) = resolved_part.as_deref() {
                state.select_part(pid);
            }
            state.enter_adapt_sub_tab(AdaptSubTab::DatumLock);
            state.push_receipt("✦ Codex 已打开基准与公差锁");
            json!({
                "kind": "datum_lock",
                "datum_count": state.datum_lock.datums.len(),
                "clearance_rows": state.datum_lock.clearance_rows.len(),
                "all_locked": state.datum_lock.all_locked,
            })
        }
        "physical_fit" | "try_snap" | "try_sweep" => {
            if let Some(pid) = resolved_part.as_deref() {
                state.select_part(pid);
            }
            state.enter_adapt_sub_tab(AdaptSubTab::PhysicalFit);
            if kind.eq_ignore_ascii_case("try_snap") {
                state.trigger_try_snap();
                effects.start_animation = true;
            } else if kind.eq_ignore_ascii_case("try_sweep") {
                state.trigger_try_sweep();
                effects.start_animation = true;
            }
            state.push_receipt(format!("✦ Codex 已启动物理试装 ({kind})"));
            json!({
                "kind": kind,
                "nominal_ok": state.physical_fit.nominal_ok,
                "predicted_ok": state.physical_fit.predicted_ok,
                "measured_min_mm": state.physical_fit.measured_min,
                "has_selected_joint": state.physical_fit.selected_joint.is_some(),
                "trace_frames": state.physical_fit.trace.len(),
            })
        }
        "fdm_slice" => {
            state.enter_adapt_process(AdaptProcess::Fdm, resolved_part.as_deref());
            let infill = args.get("infill_pct").and_then(Value::as_f64);
            let pattern = args.get("infill_pattern").and_then(Value::as_str);
            if infill.is_some() || pattern.is_some() {
                let pct = infill
                    .map(|v| (v as f32).clamp(5.0, 95.0))
                    .unwrap_or(state.slice_params.infill_pct);
                let pat = pattern.unwrap_or(state.slice_params.infill_pattern.as_str()).to_string();
                state.reslice_active_node(pct, &pat);
            }
            state.push_receipt(format!("✦ Codex 已启动 FDM 切片 · {}", state.selected_part_id));
            json!({
                "kind": "fdm_slice",
                "part_id": state.selected_part_id,
                "infill_pct": state.slice_params.infill_pct,
                "infill_pattern": state.slice_params.infill_pattern,
            })
        }
        "sla_slice" => {
            state.enter_adapt_process(AdaptProcess::Sla, resolved_part.as_deref());
            state.dispatch_sla_slice_for_active_part();
            state.push_receipt(format!("✦ Codex 已启动 SLA 切片 · {}", state.selected_part_id));
            json!({
                "kind": "sla_slice",
                "part_id": state.selected_part_id,
                "slicing_in_progress": state.sla_slicing_in_progress,
                "slab_count": state.active_sla_stack.as_ref().map_or(0, |s| s.slab_count()),
            })
        }
        "mold_demold" | "mold_cooling" | "moldflow" | "mold_dfm" => {
            let sub = match kind.to_ascii_lowercase().as_str() {
                "mold_cooling" => MoldSubMode::CoolingWarpage,
                "moldflow" => MoldSubMode::Moldflow,
                "mold_dfm" => MoldSubMode::DfmMorph,
                _ => MoldSubMode::Demold,
            };
            state.mold.sub_mode = sub;
            state.enter_adapt_process(AdaptProcess::Mold, resolved_part.as_deref());
            state.push_receipt(format!(
                "✦ Codex 已进入注塑分析 · {:?} ({})",
                sub, state.selected_part_id
            ));
            json!({
                "kind": kind,
                "part_id": state.selected_part_id,
                "mold_sub_mode": format!("{:?}", state.mold.sub_mode),
                "material_id": state.mold.material_id,
                "cooling_type": state.mold.cooling_type.label(),
            })
        }
        "optimize" => {
            let prompt = args
                .get("prompt")
                .and_then(Value::as_str)
                .filter(|s| !s.trim().is_empty())
                .unwrap_or("按当前批量和目标寻优");
            state.run_autonomous_optimizer(prompt);
            let plans: Vec<Value> = state
                .optimizer_result
                .as_ref()
                .map(|r| {
                    r.plans
                        .iter()
                        .map(|p| {
                            json!({
                                "plan_id": p.plan_id,
                                "title": p.title_zh,
                                "recommended": p.recommended,
                                "unit_tco_cny": (p.unit_tco_cny * 100.0).round() / 100.0,
                                "mold_capex_cny": (p.mold_capex_cny * 100.0).round() / 100.0,
                                "min_fos": (p.min_fos * 100.0).round() / 100.0,
                                "meets_cost_target": p.meets_cost_target,
                                "meets_fos_target": p.meets_fos_target,
                            })
                        })
                        .collect()
                })
                .unwrap_or_default();
            json!({
                "kind": "optimize",
                "plans": plans,
            })
        }
        other => {
            return (
                false,
                json!({ "ok": false, "error": format!("unsupported analysis kind: {other}") }),
                effects,
            );
        }
    };

    (
        true,
        json!({
            "ok": true,
            "analysis": analysis_detail,
            "state": build_state_summary(state),
        }),
        effects,
    )
}

fn handle_modify_design(
    state: &mut StudioState,
    args: &Value,
) -> (bool, Value, ToolUiSideEffects) {
    let mut effects = ToolUiSideEffects::default();
    let mut changes: Vec<String> = Vec::new();
    if let Some(proposal)=args.get("subsystem_proposal"){
        let result=serde_json::from_value(proposal["members"].clone()).map_err(|e|e.to_string())
            .and_then(|ids|state.propose_members(proposal["path"].as_str().unwrap_or("").into(),ids));
        return match result {
            Ok(message)=>(true,json!({"ok":true,"applied":false,"message":message}),effects),
            Err(error)=>(false,json!({"ok":false,"error":error}),effects),
        }
    }

    if args.get("undo").and_then(Value::as_bool) == Some(true) {
        let ok = state.undo_engineering_change();
        changes.push(if ok { "已撤销" } else { "无可撤销历史" }.into());
    }
    if args.get("redo").and_then(Value::as_bool) == Some(true) {
        let ok = state.redo_engineering_change();
        changes.push(if ok { "已重做" } else { "无可重做历史" }.into());
    }

    if let Some(qty) = args.get("batch_qty").and_then(Value::as_u64) {
        let qty = (qty as u32).clamp(1, 50_000);
        state.set_global_batch(qty);
        changes.push(format!("批量设为 {qty} 台"));
    }

    if let Some(strat_s) = args.get("strategy").and_then(Value::as_str) {
        let strat = match strat_s.to_ascii_lowercase().as_str() {
            "zero_mold" => Some(GlobalStrategy::ZeroMold),
            "hybrid_optimal" => Some(GlobalStrategy::HybridOptimal),
            "all_steel" => Some(GlobalStrategy::AllSteel),
            _ => None,
        };
        if let Some(k) = strat {
            state.apply_global_strategy(k);
            changes.push(format!("全机策略 {:?}", k));
        }
    }

    if let Some(proc_s) = args.get("assign_process").and_then(Value::as_str) {
        let target_pid = if let Some(hint) = args
            .get("part")
            .and_then(Value::as_str)
            .filter(|s| !s.trim().is_empty())
        {
            match resolve_part_id(state, hint).0 {
                Some(pid) => pid,
                None => {
                    return (
                        false,
                        json!({ "ok": false, "error": format!("未找到部件 '{hint}'") }),
                        effects,
                    );
                }
            }
        } else {
            state.selected_part_id.clone()
        };
        let proc_norm = proc_s.trim().to_ascii_lowercase();
        if matches!(proc_norm.as_str(), "sheet_metal" | "sheet" | "钣金") {
            match state.run_sheet_metal_unfold(&target_pid, None, None, None, true, true) {
                Ok(_) => changes.push(format!("{target_pid} → 钣金折弯（已导出 DXF）")),
                Err(e) => return (false, json!({ "ok": false, "error": e }), effects),
            }
        } else if matches!(
            proc_norm.as_str(),
            "vacuum_cast" | "vacuum" | "silicone" | "复模" | "硅胶复模"
        ) {
            match state.run_vacuum_casting_analysis(&target_pid, None, None, true) {
                Ok(_) => changes.push(format!("{target_pid} → 硅胶复模")),
                Err(e) => return (false, json!({ "ok": false, "error": e }), effects),
            }
        } else {
            let Some(kind) = parse_process_kind(proc_s) else {
                return (
                    false,
                    json!({ "ok": false, "error": format!("unknown process: {proc_s}") }),
                    effects,
                );
            };
            if let Some(mut g) = state.graph.clone() {
                let group = state.adapt_scope == AdaptScopeMode::IndivisibleUnit;
                match g.assign_member(
                    &target_pid,
                    kind,
                    crate::model::DecisionState::Exploring,
                    group,
                    state.assignment_rules(),
                ) {
                    Ok(_) => {
                        state.push_undo_snapshot();
                        state.graph = Some(g);
                        state.refresh_tco();
                        changes.push(format!("{target_pid} → {}", kind.display_label()));
                    }
                    Err(e) => {
                        return (
                            false,
                            json!({ "ok": false, "error": e }),
                            effects,
                        );
                    }
                }
            }
        }
    }

    if let Some(mat) = args.get("mold_material").and_then(Value::as_str) {
        state.set_mold_material(mat);
        changes.push(format!("注塑树脂 {}", state.mold.material_id));
    }

    if let Some(cool) = args.get("cooling_type").and_then(Value::as_str) {
        let kind = match cool.to_ascii_lowercase().as_str() {
            "straight" => CoolingChannelKind::StraightDrilled,
            _ => CoolingChannelKind::Conformal,
        };
        state.set_mold_cooling_type(kind);
        changes.push(format!("水路 {}", kind.label()));
    }

    if args.get("open_quote").and_then(Value::as_bool) == Some(true) {
        effects.open_quote = true;
        changes.push("打开报价单".into());
    }

    if !changes.is_empty() {
        state.refresh_tco();
        state.push_receipt(format!("✦ Codex 已更新设计 · {}（可撤销）", changes.join(" · ")));
    }

    (
        true,
        json!({
            "ok": true,
            "changes": changes,
            "state": build_state_summary(state),
        }),
        effects,
    )
}

#[cfg(test)]
mod codex_tools_tests {
    use super::*;
    use crate::model::{AssemblyGraph, ManufacturingUnit, PartGeometryMetrics, PartNode};

    fn sample_state() -> StudioState {
        let mut st = StudioState::new();
        let make_part = |id: &str, name: &str, unit: &str, proc: ProcessKind| PartNode {
            part_id: id.into(),
            display_name: name.into(),
            unit_id: unit.into(),
            assigned_process: proc,
            recommended_process: proc,
            metrics: PartGeometryMetrics {
                bbox_min_mm: [0.0, 0.0, 0.0],
                bbox_max_mm: [120.0, 80.0, 40.0],
                bbox_size_mm: [120.0, 80.0, 40.0],
                centroid_mm: [60.0, 40.0, 20.0],
                volume_cm3: 48.0,
                surface_area_cm2: 190.0,
                tri_count: 120,
                overhang_ratio: 0.1,
                is_thin_shell: false,
                is_watertight: true,
                boundary_edges: Some(0),
                sla_fits: Some([true, true, true]),
                ..Default::default()
            },
            ..Default::default()
        };
        let mut g = AssemblyGraph {
            assembly_name: "demo_rig".into(),
            parts: vec![
                make_part("chassis_base_link", "底座主体", "u_base", ProcessKind::Fdm),
                make_part("chassis_base_cover", "底座顶盖", "u_base", ProcessKind::Mold),
                make_part("arm_link_1", "一号机械臂", "u_arm", ProcessKind::Cnc),
            ],
            units: vec![
                ManufacturingUnit {
                    unit_id: "u_base".into(),
                    display_name: "底座单元".into(),
                    process: ProcessKind::Fdm,
                    part_ids: vec!["chassis_base_link".into(), "chassis_base_cover".into()],
                    total_count: 2,
                    ..Default::default()
                },
                ManufacturingUnit {
                    unit_id: "u_arm".into(),
                    display_name: "机械臂单元".into(),
                    process: ProcessKind::Cnc,
                    part_ids: vec!["arm_link_1".into()],
                    total_count: 1,
                    ..Default::default()
                },
            ],
            ..Default::default()
        };
        g.recompute_rollup();
        st.graph = Some(g);
        st.screen = ScreenMode::Workspace;
        st.selected_part_id = "arm_link_1".into();
        st.expanded_unit_id = "u_arm".into();
        st.refresh_tco();
        st
    }

    #[test]
    fn codex_tools_drive_navigation_analysis_view_and_batch() {
        let mut st = sample_state();

        // 1. Inspect with Chinese alias ("底座") finds both base parts
        let (ok, val, _) = dispatch_state_tool(
            &mut st,
            "studio_inspect_model",
            &json!({ "query": "底座" }),
        );
        assert!(ok);
        assert_eq!(val["matched_part_count"], 2);

        // 2. Navigate to FDM of fuzzy "chassis_base" selects `chassis_base_link` and enters Adapt/Fdm
        let (ok, val, _) = dispatch_state_tool(
            &mut st,
            "studio_navigate",
            &json!({ "part": "chassis_base", "process": "fdm" }),
        );
        assert!(ok);
        assert_eq!(st.top_stage, TopStage::Adapt);
        assert_eq!(st.adapt_process, AdaptProcess::Fdm);
        assert_eq!(st.selected_part_id, "chassis_base_link");
        assert_eq!(val["resolved_part"], "chassis_base_link");

        // 3. Run 2.0 kg FEA stress switches back to Import + StressHeatmap + load_kg=2.0
        let (ok, val, _) = dispatch_state_tool(
            &mut st,
            "studio_run_analysis",
            &json!({ "kind": "fea_stress", "load_kg": 2.0 }),
        );
        assert!(ok);
        assert_eq!(st.top_stage, TopStage::Import);
        assert!((st.fea_load_kg - 2.0).abs() < 1e-3);
        assert_eq!(
            st.graph.as_ref().unwrap().color_mode,
            ColorCodeMode::StressHeatmap
        );
        assert_eq!(val["analysis"]["fea"]["load_kg"], 2.0);

        // 4. Modify batch to 1000 and navigate to Allocate
        let (ok, _, _) = dispatch_state_tool(
            &mut st,
            "studio_modify_design",
            &json!({ "batch_qty": 1000 }),
        );
        assert!(ok);
        assert_eq!(st.batch_qty, 1000);
        let (ok, _, _) = dispatch_state_tool(
            &mut st,
            "studio_navigate",
            &json!({ "stage": "allocate" }),
        );
        assert!(ok);
        assert_eq!(st.top_stage, TopStage::Allocate);

        // 5. View control peel + section
        let (ok, _, _) = dispatch_state_tool(
            &mut st,
            "studio_view_control",
            &json!({ "peel_percent": 60, "color_mode": "progress" }),
        );
        assert!(ok);
        assert!((st.graph.as_ref().unwrap().peel_factor - 0.60).abs() < 0.02);
        assert_eq!(st.graph.as_ref().unwrap().color_mode, ColorCodeMode::Progress);

        // 6. Undo reverts batch back from 1000
        let (ok, _, _) = dispatch_state_tool(
            &mut st,
            "studio_modify_design",
            &json!({ "undo": true }),
        );
        assert!(ok);
        assert_ne!(st.batch_qty, 1000);
    }

    #[test]
    fn studio_repair_and_measure_tools_fix_broken_mesh_and_detect_interference() {
        let dir = std::env::temp_dir().join(format!("solid-repair-tool-test-{}", std::process::id()));
        let _ = std::fs::create_dir_all(&dir);
        let box_tris = |ox: f32, oy: f32, oz: f32, lx: f32, ly: f32, lz: f32| -> Vec<solid_geometry::Triangle> {
            let v = [
                [ox, oy, oz], [ox + lx, oy, oz], [ox + lx, oy + ly, oz], [ox, oy + ly, oz],
                [ox, oy, oz + lz], [ox + lx, oy, oz + lz], [ox + lx, oy + ly, oz + lz], [ox, oy + ly, oz + lz],
            ];
            [
                [0, 2, 1], [0, 3, 2], [4, 5, 6], [4, 6, 7],
                [0, 1, 5], [0, 5, 4], [2, 3, 7], [2, 7, 6],
                [1, 2, 6], [1, 6, 5], [3, 0, 4], [3, 4, 7],
            ]
            .into_iter()
            .map(|[a, b, c]| [v[a], v[b], v[c]])
            .collect()
        };

        // Part A: broken box with flipped winding + missing top face (open hole!)
        let mut broken = box_tris(0.0, 0.0, 0.0, 40.0, 30.0, 20.0);
        broken.remove(2);
        broken.remove(2);
        broken[0].swap(1, 2);
        let path_a = dir.join("part_a.meshbin");
        crate::cad_loader::triangles_to_trimesh(&broken).write_meshbin(&path_a).unwrap();

        // Part B: solid box colliding with Part A by 5mm!
        let solid_b = box_tris(20.0, 10.0, 15.0, 25.0, 20.0, 20.0);
        let path_b = dir.join("part_b.meshbin");
        crate::cad_loader::triangles_to_trimesh(&solid_b).write_meshbin(&path_b).unwrap();

        let mut st = sample_state();
        if let Some(g) = &mut st.graph {
            g.parts[0].meshbin_path = path_a.display().to_string();
            g.parts[0].metrics = crate::cad_loader::compute_part_metrics(&broken, &g.parts[0].part_id, None);
            g.parts[1].meshbin_path = path_b.display().to_string();
            g.parts[1].metrics = crate::cad_loader::compute_part_metrics(&solid_b, &g.parts[1].part_id, None);
            g.parts.truncate(2);
            g.recompute_rollup();
        }
        assert_eq!(st.graph.as_ref().unwrap().invalid_solids(), 1);

        // 1. Diagnose topology defects via studio_measure
        let (ok, diag, _) = dispatch_state_tool(
            &mut st,
            "studio_measure",
            &json!({ "kind": "topology_defects", "part": "chassis_base_link" }),
        );
        assert!(ok);
        assert_eq!(diag["defects"]["is_watertight"], false);

        // This large opening can be capped, but the cap is outside tolerance.
        let undo_len = st.undo_stack.len();
        let (ok, rejected, _) = dispatch_state_tool(
            &mut st,
            "studio_repair_geometry",
            &json!({"max_deviation_mm":0.01}),
        );
        assert!(!ok, "{rejected}");
        assert_eq!(rejected["strategy"], "precision");
        assert_eq!(rejected["rejected_count"], 1);
        assert!(rejected["errors"][0].as_str().unwrap().contains("偏差超限"));
        assert_eq!(st.undo_stack.len(), undo_len);
        assert!(st.repaired_meshes.is_empty());
        assert_eq!(std::fs::read_dir(&dir).unwrap().count(), 2);
        assert_eq!(st.read_part_triangles("chassis_base_link").unwrap(), broken);

        // 2. Repair all invalid via studio_repair_geometry -> invalid_solids drops 1 -> 0!
        let (ok, rep, _) = dispatch_state_tool(
            &mut st,
            "studio_repair_geometry",
            &json!({ "scope": "all_invalid", "strategy": "topology_only" }),
        );
        assert!(ok, "repair failed: {rep}");
        assert_eq!(rep["repaired_count"], 1);
        assert_eq!(rep["remaining_invalid_solids"], 0);
        assert_eq!(st.graph.as_ref().unwrap().invalid_solids(), 0);
        assert!(st.graph.as_ref().unwrap().parts[0].metrics.volume_cm3 > 20.0);

        // 3. Global interference check catches real overlap between part_a and part_b!
        let (ok, hit, _) = dispatch_state_tool(
            &mut st,
            "studio_measure",
            &json!({ "kind": "interference", "tolerance_mm": 0.1 }),
        );
        assert!(ok);
        assert_eq!(hit["interference"]["interfering_pairs"].as_array().unwrap().len(), 1);

        // 4. Undo reverts part_a back to original invalid meshbin cleanly!
        let (ok, _, _) = dispatch_state_tool(&mut st, "studio_modify_design", &json!({ "undo": true }));
        assert!(ok);
        assert_eq!(st.graph.as_ref().unwrap().invalid_solids(), 1);

        // Background precision repair must only commit the reversible winding fix.
        let mut flipped = solid_b.clone();
        flipped[0].swap(1, 2);
        crate::cad_loader::triangles_to_trimesh(&flipped).write_meshbin(&path_b).unwrap();
        let g = st.graph.as_mut().unwrap();
        g.parts[1].metrics = crate::cad_loader::compute_part_metrics(&flipped, &g.parts[1].part_id, None);
        g.recompute_rollup();
        st.start_repair_all_async().unwrap();
        let start = std::time::Instant::now();
        while st.phase7.job_active {
            st.poll_async_job();
            assert!(start.elapsed().as_secs() < 15, "repair timeout");
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        assert_eq!(st.repaired_meshes.len(), 1, "{}", st.last_dcad_summary);
        assert_eq!(st.read_part_triangles("chassis_base_link").unwrap(), broken);
        assert!(st.last_dcad_summary.contains("双向偏差上界"));
        assert!(st.last_dcad_summary.contains("偏差超限"));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn studio_edit_geometry_and_fea_boundary_tools_work_and_undo_cleanly() {
        let dir = std::env::temp_dir().join(format!(
            "solid_studio_phase2_cad_test_{}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();

        let base = solid_geometry::cad_ops::apply_cad_op(
            &[
                [[0.0, 0.0, 0.0], [100.0, 60.0, 0.0], [100.0, 0.0, 0.0]],
                [[0.0, 0.0, 0.0], [0.0, 60.0, 0.0], [100.0, 60.0, 0.0]],
                [[0.0, 0.0, 20.0], [100.0, 0.0, 20.0], [100.0, 60.0, 20.0]],
                [[0.0, 0.0, 20.0], [100.0, 60.0, 20.0], [0.0, 60.0, 20.0]],
                [[0.0, 0.0, 0.0], [100.0, 0.0, 0.0], [100.0, 0.0, 20.0]],
                [[0.0, 0.0, 0.0], [100.0, 0.0, 20.0], [0.0, 0.0, 20.0]],
                [[100.0, 60.0, 0.0], [0.0, 60.0, 0.0], [0.0, 60.0, 20.0]],
                [[100.0, 60.0, 0.0], [0.0, 60.0, 20.0], [100.0, 60.0, 20.0]],
                [[100.0, 0.0, 0.0], [100.0, 60.0, 0.0], [100.0, 60.0, 20.0]],
                [[100.0, 0.0, 0.0], [100.0, 60.0, 20.0], [100.0, 0.0, 20.0]],
                [[0.0, 60.0, 0.0], [0.0, 0.0, 0.0], [0.0, 0.0, 20.0]],
                [[0.0, 60.0, 0.0], [0.0, 0.0, 20.0], [0.0, 60.0, 20.0]],
            ],
            &solid_geometry::cad_ops::CadOp::Translate {
                delta_mm: [0.0, 0.0, 0.0],
            },
        )
        .unwrap()
        .triangles;
        let path_a = dir.join("base.meshbin");
        crate::cad_loader::triangles_to_trimesh(&base)
            .write_meshbin(&path_a)
            .unwrap();

        let mut st = sample_state();
        if let Some(g) = &mut st.graph {
            g.parts[0].meshbin_path = path_a.display().to_string();
            g.parts[0].metrics =
                crate::cad_loader::compute_part_metrics(&base, &g.parts[0].part_id, None);
            g.recompute_rollup();
        }
        let orig_vol = st.graph.as_ref().unwrap().parts[0].metrics.volume_cm3;
        assert!((orig_vol - 120.0).abs() < 0.2);

        // 1. Atomic multi-op direct CAD edit: trim 20mm ear + add 2mm top plate + drill 4x M3 holes!
        let (ok, rep, _) = dispatch_state_tool(
            &mut st,
            "studio_edit_geometry",
            &json!({
                "part": "chassis_base_link",
                "ops": [
                    { "op": "trim_plane", "side": "max_x", "trim_mm": 20.0 },
                    { "op": "add_plate", "face": "top", "thickness_mm": 2.0 },
                    {
                        "op": "drill_hole",
                        "axis": "z",
                        "diameter_mm": 3.2,
                        "centers_mm": [[12.0, 12.0, 0.0], [68.0, 12.0, 0.0], [68.0, 48.0, 0.0], [12.0, 48.0, 0.0]]
                    }
                ]
            }),
        );
        assert!(ok, "edit failed: {rep}");
        assert_eq!(rep["edit"]["is_watertight"], true);
        assert_eq!(rep["edit"]["boundary_edges"], 0);
        let new_z = st.graph.as_ref().unwrap().parts[0].metrics.bbox_size_mm[2];
        assert!((new_z - 22.0).abs() < 0.2, "new_z={new_z}");

        // 2. Configure custom FEA boundary via studio_run_analysis
        let (ok, fea_rep, _) = dispatch_state_tool(
            &mut st,
            "studio_run_analysis",
            &json!({
                "kind": "fea_stress",
                "part": "chassis_base_link",
                "scenario": "torque",
                "force_axis": "+z",
                "fixed_face": "bottom",
                "load_kg": 1.5
            }),
        );
        assert!(ok, "fea boundary failed: {fea_rep}");
        assert_eq!(fea_rep["analysis"]["boundary_case"]["scenario"], "torque");
        assert_eq!(fea_rep["analysis"]["boundary_case"]["fixed_face"], "min_z");
        assert!((st.fea_load_kg - 1.5).abs() < 1e-3);

        // 3. Undo twice -> restores original boundary AND original 120 cm³ geometry!
        let (ok, _, _) = dispatch_state_tool(&mut st, "studio_modify_design", &json!({ "undo": true }));
        assert!(ok);
        let (ok, _, _) = dispatch_state_tool(&mut st, "studio_modify_design", &json!({ "undo": true }));
        assert!(ok);
        let restored_vol = st.graph.as_ref().unwrap().parts[0].metrics.volume_cm3;
        assert!((restored_vol - 120.0).abs() < 0.2, "restored={restored_vol}");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn studio_prep_process_fdm_sla_sls_works_end_to_end() {
        let dir = std::env::temp_dir().join(format!(
            "solid_studio_phase3_prep_test_{}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();

        let make_box = |lx: f32, ly: f32, lz: f32| {
            solid_geometry::cad_ops::apply_cad_op(
                &[
                    [[0.0, 0.0, 0.0], [lx, ly, 0.0], [lx, 0.0, 0.0]],
                    [[0.0, 0.0, 0.0], [0.0, ly, 0.0], [lx, ly, 0.0]],
                    [[0.0, 0.0, lz], [lx, 0.0, lz], [lx, ly, lz]],
                    [[0.0, 0.0, lz], [lx, ly, lz], [0.0, ly, lz]],
                    [[0.0, 0.0, 0.0], [lx, 0.0, 0.0], [lx, 0.0, lz]],
                    [[0.0, 0.0, 0.0], [lx, 0.0, lz], [0.0, 0.0, lz]],
                    [[lx, ly, 0.0], [0.0, ly, 0.0], [0.0, ly, lz]],
                    [[lx, ly, 0.0], [0.0, ly, lz], [lx, ly, lz]],
                    [[lx, 0.0, 0.0], [lx, ly, 0.0], [lx, ly, lz]],
                    [[lx, 0.0, 0.0], [lx, ly, lz], [lx, 0.0, lz]],
                    [[0.0, ly, 0.0], [0.0, 0.0, 0.0], [0.0, 0.0, lz]],
                    [[0.0, ly, 0.0], [0.0, 0.0, lz], [0.0, ly, lz]],
                ],
                &solid_geometry::cad_ops::CadOp::Translate {
                    delta_mm: [0.0, 0.0, 0.0],
                },
            )
            .unwrap()
            .triangles
        };

        let box_a = make_box(24.0, 18.0, 10.0);
        let box_b = make_box(20.0, 16.0, 12.0);
        let path_a = dir.join("part_a.meshbin");
        let path_b = dir.join("part_b.meshbin");
        crate::cad_loader::triangles_to_trimesh(&box_a)
            .write_meshbin(&path_a)
            .unwrap();
        crate::cad_loader::triangles_to_trimesh(&box_b)
            .write_meshbin(&path_b)
            .unwrap();

        let mut st = sample_state();
        if let Some(g) = &mut st.graph {
            g.parts[0].meshbin_path = path_a.display().to_string();
            g.parts[0].metrics =
                crate::cad_loader::compute_part_metrics(&box_a, &g.parts[0].part_id, None);
            g.parts[0].assigned_process = ProcessKind::Fdm;
            g.parts[1].meshbin_path = path_b.display().to_string();
            g.parts[1].metrics =
                crate::cad_loader::compute_part_metrics(&box_b, &g.parts[1].part_id, None);
            g.parts[1].assigned_process = ProcessKind::Fdm;
            g.parts.truncate(2);
            g.recompute_rollup();
        }

        // 1. FDM organic tree supports + auto-orient
        let (ok, r_sup, _) = dispatch_state_tool(
            &mut st,
            "studio_prep_process",
            &json!({ "process": "fdm", "action": "set_supports", "support_enabled": true, "tree_support": true }),
        );
        assert!(ok, "{r_sup}");
        assert!(st.slice_params.tree_support);

        let (ok, r_ori, _) = dispatch_state_tool(
            &mut st,
            "studio_prep_process",
            &json!({ "process": "fdm", "action": "auto_orient", "part": "chassis_base_link", "goal": "fastest", "apply": true }),
        );
        assert!(ok, "{r_ori}");
        assert_eq!(r_ori["prep"]["applied"], true);

        // 2. FDM 256×256 multi-part plate nesting + real `.gcode.3mf` export!
        let (ok, r_nest, _) = dispatch_state_tool(
            &mut st,
            "studio_prep_process",
            &json!({ "process": "fdm", "action": "nest_plates", "export_plate_index": 1, "tree_support": true }),
        );
        assert!(ok, "{r_nest}");
        assert_eq!(r_nest["prep"]["nesting"]["plate_count"], 1);
        assert_eq!(r_nest["prep"]["nesting"]["packed_part_count"], 2);
        let g3mf = r_nest["prep"]["exported_plate"]["gcode_3mf_path"]
            .as_str()
            .unwrap();
        assert!(std::path::Path::new(g3mf).is_file(), "missing 3mf: {g3mf}");

        // 3. SLA hollow + drain holes + suction-cup / island audit
        let (ok, r_sla, _) = dispatch_state_tool(
            &mut st,
            "studio_prep_process",
            &json!({ "process": "sla", "action": "auto_prep", "part": "chassis_base_link", "tilt_deg": 35, "wall_mm": 2.0, "hollow": true, "drain_holes": true }),
        );
        assert!(ok, "{r_sla}");
        assert!(r_sla["prep"]["physical_layers"].as_u64().unwrap() > 100);

        // 4. SLS 3D bin-packing + Ø3mm powder-escape audit
        let (ok, r_sls, _) = dispatch_state_tool(
            &mut st,
            "studio_prep_process",
            &json!({ "process": "sls", "action": "nest_3d", "grade": "PA12-GF" }),
        );
        assert!(ok, "{r_sls}");
        assert_eq!(r_sls["prep"]["tray_count"], 1);
        assert_eq!(r_sls["prep"]["packed_part_count"], 2);

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn studio_prep_process_phase4_cnc_mold_sheet_vacuum_works_end_to_end() {
        let dir = std::env::temp_dir().join(format!(
            "solid_studio_phase4_prep_test_{}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();

        // Real drilled mounting plate (120 × 80 × 10 mm) with 2× M4 clearance holes
        let tris = solid_geometry::sheet_metal::build_bent_sheet_bracket(
            120.0,
            80.0,
            2.0,
            16.0,
            &[([-38.0, 0.0], 4.2), ([38.0, 0.0], 4.2)],
        )
        .unwrap();
        let mesh_path = dir.join("deck_plate.meshbin");
        crate::cad_loader::triangles_to_trimesh(&tris)
            .write_meshbin(&mesh_path)
            .unwrap();

        let mut st = sample_state();
        if let Some(g) = &mut st.graph {
            g.parts[0].meshbin_path = mesh_path.display().to_string();
            g.parts[0].metrics =
                crate::cad_loader::compute_part_metrics(&tris, &g.parts[0].part_id, None);
            g.recompute_rollup();
        }

        // 1. CNC AFR + Real ISO Fanuc G-Code export & live toolpath attachment
        let (ok, r_afr, _) = dispatch_state_tool(
            &mut st,
            "studio_prep_process",
            &json!({ "process": "cnc", "action": "afr", "part": "chassis_base_link", "material": "AL6061" }),
        );
        assert!(ok, "{r_afr}");
        assert!(r_afr["prep"]["holes"].as_array().unwrap().len() >= 2);

        let (ok, r_gc, _) = dispatch_state_tool(
            &mut st,
            "studio_prep_process",
            &json!({ "process": "cnc", "action": "gcode", "part": "chassis_base_link", "post_processor": "fanuc" }),
        );
        assert!(ok, "{r_gc}");
        let nc_path = r_gc["prep"]["gcode_path"].as_str().unwrap();
        assert!(std::path::Path::new(nc_path).is_file(), "missing nc: {nc_path}");
        let nc_text = std::fs::read_to_string(nc_path).unwrap();
        assert!(nc_text.contains("G21 G90 G17") && nc_text.contains("G83") && nc_text.contains("M30"));
        assert!(st.cnc.cam_toolpath.is_some());

        // 2. Injection Molding deep wall-thickness / sink / weld-line / parting-line audit
        let (ok, r_mold, _) = dispatch_state_tool(
            &mut st,
            "studio_prep_process",
            &json!({ "process": "mold", "action": "dfm_audit", "part": "chassis_base_link" }),
        );
        assert!(ok, "{r_mold}");
        assert!(r_mold["prep"]["wall_and_parting"]["wall_median_mm"].as_f64().unwrap() > 1.5);
        assert!(r_mold["prep"]["wall_and_parting"]["parting_segment_count"].as_u64().unwrap() > 0);

        // 3. Sheet Metal bend recognition, K-factor unfold, PEM callouts, laser DXF export & assign
        let (ok, r_sm, _) = dispatch_state_tool(
            &mut st,
            "studio_prep_process",
            &json!({ "process": "sheet_metal", "action": "unfold", "part": "chassis_base_link", "material": "AL5052", "export_dxf": true, "assign": true }),
        );
        assert!(ok, "{r_sm}");
        assert_eq!(r_sm["prep"]["bend_count"], 2);
        assert_eq!(r_sm["prep"]["pem_callouts"].as_array().unwrap().len(), 2);
        let dxf_path = r_sm["prep"]["dxf_path"].as_str().unwrap();
        assert!(std::path::Path::new(dxf_path).is_file(), "missing dxf: {dxf_path}");
        let dxf_text = std::fs::read_to_string(dxf_path).unwrap();
        assert!(dxf_text.contains("CUT_OUTER") && dxf_text.contains("CUT_HOLES") && dxf_text.contains("EOF"));
        assert!(st.phase4.specialty_assignments.contains_key("chassis_base_link"));

        // 4. Vacuum Casting economics & multi-batch crossover table
        let (ok, r_vc, _) = dispatch_state_tool(
            &mut st,
            "studio_prep_process",
            &json!({ "process": "vacuum_cast", "action": "analyze", "part": "chassis_base_link", "resin": "PU-ABS", "batch_qty": 50 }),
        );
        assert!(ok, "{r_vc}");
        assert!(r_vc["prep"]["molds_required"].as_u64().unwrap() >= 2);
        assert_eq!(r_vc["prep"]["crossover_table"].as_array().unwrap().len(), 8);

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn studio_export_deliverable_phase5_gdt_interop_factory_pack_and_printer_link_work() {
        use std::io::{Read, Write};
        use std::net::TcpListener;

        let dir = std::env::temp_dir().join(format!(
            "solid_studio_phase5_deliv_test_{}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();

        let tris = solid_geometry::sheet_metal::build_bent_sheet_bracket(
            90.0,
            60.0,
            2.5,
            15.0,
            &[([-28.0, 0.0], 4.2), ([28.0, 0.0], 4.2)],
        )
        .unwrap();
        let mesh_path = dir.join("base_bracket.meshbin");
        crate::cad_loader::triangles_to_trimesh(&tris)
            .write_meshbin(&mesh_path)
            .unwrap();
        let urdf_path = dir.join("test_bot.urdf");
        std::fs::write(
            &urdf_path,
            "<robot name=\"test_bot\">\n  <link name=\"chassis_base_link\">\n    <visual><geometry><mesh filename=\"old.stl\" scale=\"0.001 0.001 0.001\"/></geometry></visual>\n  </link>\n</robot>\n",
        )
        .unwrap();

        let mut st = sample_state();
        if let Some(g) = &mut st.graph {
            g.source_path = urdf_path.display().to_string();
            g.parts[0].meshbin_path = mesh_path.display().to_string();
            g.parts[0].metrics =
                crate::cad_loader::compute_part_metrics(&tris, &g.parts[0].part_id, None);
            g.parts[0].assigned_process = ProcessKind::Cnc;
            g.parts.truncate(1);
            g.recompute_rollup();
        }

        // 1. 2D GD&T + 45° Hatched Section A-A PDF + DXF
        let (ok, r_gdt, _) = dispatch_state_tool(
            &mut st,
            "studio_export_deliverable",
            &json!({
                "kind": "drawing_gdt",
                "part": "chassis_base_link",
                "section_axis": "y",
                "surface_ra_um": 1.6,
                "gdt_callouts": [
                    { "symbol": "flatness", "tolerance_mm": 0.05, "datum_ref": "A", "feature_note": "TOP DECK" },
                    { "symbol": "position", "tolerance_mm": 0.10, "diameter_zone": true, "datum_ref": "A|B", "feature_note": "2x M3 PEM" }
                ]
            }),
        );
        assert!(ok, "{r_gdt}");
        assert!(std::path::Path::new(r_gdt["deliverable"]["pdf_path"].as_str().unwrap()).is_file());
        assert!(std::path::Path::new(r_gdt["deliverable"]["dxf_path"].as_str().unwrap()).is_file());
        assert!(r_gdt["deliverable"]["section_hatch_count"].as_u64().unwrap() > 4);

        // 2. Full-format CAD interop: GLB, OBJ, IGES, STEP
        for fmt in ["glb", "obj", "igs", "step"] {
            let (ok, r_fmt, _) = dispatch_state_tool(
                &mut st,
                "studio_export_deliverable",
                &json!({ "kind": "cad_export", "format": fmt, "part": "chassis_base_link" }),
            );
            assert!(ok, "{fmt}: {r_fmt}");
            let fp = r_fmt["deliverable"]["path"].as_str().unwrap();
            assert!(std::path::Path::new(fp).is_file(), "missing {fmt}: {fp}");
        }

        // 3. Complete Factory Production Pack ZIP (clean URDF + STEP + GD&T + CNC G-Code + GLB + OBJ + IGES)
        let (ok, r_pack, _) = dispatch_state_tool(
            &mut st,
            "studio_export_deliverable",
            &json!({ "kind": "factory_pack", "pack_name": "unit_test_factory" }),
        );
        assert!(ok, "{r_pack}");
        let zp = r_pack["deliverable"]["zip_path"].as_str().unwrap();
        assert!(std::path::Path::new(zp).is_file(), "missing zip: {zp}");
        assert!(r_pack["deliverable"]["zip_entry_count"].as_u64().unwrap() >= 8);

        // 4. Real TCP Klipper/Moonraker Probe + Multipart Upload
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        let srv = std::thread::spawn(move || {
            for _ in 0..3 {
                let (mut s, _) = listener.accept().unwrap();
                let mut buf = [0u8; 4096];
                let n = s.read(&mut buf).unwrap_or(0);
                let req = String::from_utf8_lossy(&buf[..n]);
                let body = if req.starts_with("GET /printer/info") {
                    r#"{"result":{"state":"ready","software_version":"v0.12.0"}}"#
                } else if req.starts_with("GET /printer/objects/query") {
                    r#"{"result":{"status":{"extruder":{"temperature":210.0},"heater_bed":{"temperature":60.0}}}}"#
                } else {
                    r#"{"item":{"path":"test.gcode"},"print_started":false}"#
                };
                let resp = format!(
                    "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                    body.len()
                );
                let _ = s.write_all(resp.as_bytes());
            }
        });
        let gcode_file = dir.join("test.gcode");
        std::fs::write(&gcode_file, "G28\nG1 X5 Y5 F1000\n").unwrap();

        let (ok, r_pr, _) = dispatch_state_tool(
            &mut st,
            "studio_export_deliverable",
            &json!({ "kind": "printer_probe", "protocol": "klipper", "host": "127.0.0.1", "port": port }),
        );
        assert!(ok, "{r_pr}");
        assert_eq!(r_pr["deliverable"]["reachable"], true);

        let (ok, r_sd, _) = dispatch_state_tool(
            &mut st,
            "studio_export_deliverable",
            &json!({ "kind": "printer_send", "protocol": "klipper", "host": "127.0.0.1", "port": port, "file_path": gcode_file.display().to_string(), "start_print": false }),
        );
        assert!(ok, "{r_sd}");
        assert_eq!(r_sd["deliverable"]["sent"], true);
        srv.join().unwrap();

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn studio_kinematics_brep_step_and_feature_tree_phase7_work_end_to_end() {
        let dir = std::env::temp_dir().join(format!(
            "solid_studio_phase7_test_{}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();

        let make_box = |x0: f32, y0: f32, z0: f32, x1: f32, y1: f32, z1: f32| {
            vec![
                [[x0, y0, z0], [x1, y1, z0], [x1, y0, z0]],
                [[x0, y0, z0], [x0, y1, z0], [x1, y1, z0]],
                [[x0, y0, z1], [x1, y0, z1], [x1, y1, z1]],
                [[x0, y0, z1], [x1, y1, z1], [x0, y1, z1]],
                [[x0, y0, z0], [x1, y0, z0], [x1, y0, z1]],
                [[x0, y0, z0], [x1, y0, z1], [x0, y0, z1]],
                [[x1, y1, z0], [x0, y1, z0], [x0, y1, z1]],
                [[x1, y1, z0], [x0, y1, z1], [x1, y1, z1]],
                [[x1, y0, z0], [x1, y1, z0], [x1, y1, z1]],
                [[x1, y0, z0], [x1, y1, z1], [x1, y0, z1]],
                [[x0, y1, z0], [x0, y0, z0], [x0, y0, z1]],
                [[x0, y1, z0], [x0, y0, z1], [x0, y1, z1]],
            ]
        };

        let base_tris = make_box(0.0, 0.0, 0.0, 80.0, 60.0, 16.0);
        let wall_tris = make_box(120.0, -30.0, 0.0, 150.0, 90.0, 120.0);
        let arm_tris = make_box(20.0, 20.0, 20.0, 110.0, 40.0, 40.0);

        let p_base = dir.join("base.meshbin");
        let p_wall = dir.join("wall.meshbin");
        let p_arm = dir.join("arm.meshbin");
        crate::cad_loader::triangles_to_trimesh(&base_tris).write_meshbin(&p_base).unwrap();
        crate::cad_loader::triangles_to_trimesh(&wall_tris).write_meshbin(&p_wall).unwrap();
        crate::cad_loader::triangles_to_trimesh(&arm_tris).write_meshbin(&p_arm).unwrap();

        let urdf_path = dir.join("kin_bot.urdf");
        std::fs::write(
            &urdf_path,
            r#"<robot name="kin_bot">
  <link name="chassis_base_link"/>
  <link name="guard_wall_link"/>
  <link name="swing_arm_link"/>
  <joint name="wall_fixed" type="fixed">
    <parent link="chassis_base_link"/><child link="guard_wall_link"/>
    <origin xyz="0 0 0" rpy="0 0 0"/>
  </joint>
  <joint name="arm_yaw" type="revolute">
    <parent link="chassis_base_link"/><child link="swing_arm_link"/>
    <origin xyz="0.03 0.03 0.03" rpy="0 0 0"/>
    <axis xyz="0 0 1"/>
    <limit lower="-1.2" upper="1.2" effort="10" velocity="2"/>
  </joint>
</robot>"#,
        )
        .unwrap();

        let mut st = sample_state();
        if let Some(g) = &mut st.graph {
            g.source_path = urdf_path.display().to_string();
            g.parts[0].part_id = "chassis_base_link".into();
            g.parts[0].meshbin_path = p_base.display().to_string();
            g.parts[0].metrics =
                crate::cad_loader::compute_part_metrics(&base_tris, "chassis_base_link", None);
            g.parts[1].part_id = "guard_wall_link".into();
            g.parts[1].meshbin_path = p_wall.display().to_string();
            g.parts[1].metrics =
                crate::cad_loader::compute_part_metrics(&wall_tris, "guard_wall_link", None);
            if g.parts.len() >= 3 {
                g.parts[2].part_id = "swing_arm_link".into();
                g.parts[2].meshbin_path = p_arm.display().to_string();
                g.parts[2].metrics =
                    crate::cad_loader::compute_part_metrics(&arm_tris, "swing_arm_link", None);
                g.parts.truncate(3);
            }
            g.recompute_rollup();
        }
        st.select_part("chassis_base_link");

        // 1. Direct CAD edits -> automatically populate replayable Parametric Feature Tree
        let (ok, r_ed, _) = dispatch_state_tool(
            &mut st,
            "studio_edit_geometry",
            &json!({
                "part": "chassis_base_link",
                "ops": [
                    { "op": "add_plate", "face": "top", "thickness_mm": 4.0 },
                    { "op": "drill_hole", "axis": "z", "center_mm": [40.0, 30.0, 10.0], "diameter_mm": 8.0 }
                ]
            }),
        );
        assert!(ok, "{r_ed}");

        let (ok, r_ft, _) = dispatch_state_tool(
            &mut st,
            "studio_kinematics",
            &json!({ "action": "inspect_features", "part": "chassis_base_link" }),
        );
        assert!(ok, "{r_ft}");
        assert_eq!(r_ft["kinematics"]["nodes"].as_array().unwrap().len(), 2);

        // 2. Analytic B-Rep AP242 STEP export recognizes PLANEs + CYLINDRICAL_SURFACE + CIRCLE!
        let (ok, r_step, _) = dispatch_state_tool(
            &mut st,
            "studio_export_deliverable",
            &json!({ "kind": "brep_step", "part": "chassis_base_link" }),
        );
        assert!(ok, "{r_step}");
        assert!(r_step["deliverable"]["planar_face_count"].as_u64().unwrap() >= 6);
        assert!(r_step["deliverable"]["cylindrical_face_count"].as_u64().unwrap() >= 1);
        let step_fp = r_step["deliverable"]["path"].as_str().unwrap();
        let step_txt = std::fs::read_to_string(step_fp).unwrap();
        assert!(step_txt.contains("MANIFOLD_SOLID_BREP"));
        assert!(step_txt.contains("CYLINDRICAL_SURFACE"));
        assert!(step_txt.contains("CIRCLE"));

        // 3. Suppress feature #2 (drill_hole) and replay tree -> restores solid plate without hole!
        let (ok, r_sup, _) = dispatch_state_tool(
            &mut st,
            "studio_kinematics",
            &json!({ "action": "suppress_feature", "part": "chassis_base_link", "feature_id": 2, "suppressed": true }),
        );
        assert!(ok, "{r_sup}");
        assert_eq!(r_sup["kinematics"]["suppressed"], true);
        let z_after = st.graph.as_ref().unwrap().parts[0].metrics.bbox_size_mm[2];
        assert!((z_after - 20.0).abs() < 0.25, "expected 16+4=20mm after suppressing hole only, got {z_after}");

        // 4. URDF Kinematics: inspect joints -> live multi-joint pose -> dynamic collision sweep -> reset!
        let (ok, r_j, _) = dispatch_state_tool(
            &mut st,
            "studio_kinematics",
            &json!({ "action": "inspect_joints" }),
        );
        assert!(ok, "{r_j}");
        assert_eq!(r_j["kinematics"]["movable_count"], 1);
        assert_eq!(r_j["kinematics"]["joints"][0]["name"], "arm_yaw");

        let (ok, r_p, _) = dispatch_state_tool(
            &mut st,
            "studio_kinematics",
            &json!({ "action": "set_pose", "poses": { "arm_yaw": 35.0 } }),
        );
        assert!(ok, "{r_p}");
        let (mats, badge) = st.compute_live_part_transforms();
        assert!(mats.contains_key("swing_arm_link"));
        assert!(badge.is_some());

        let (ok, r_sw, _) = dispatch_state_tool(
            &mut st,
            "studio_kinematics",
            &json!({ "action": "sweep_collisions", "steps": 12, "jump_to_worst": true }),
        );
        assert!(ok, "{r_sw}");
        assert_eq!(r_sw["kinematics"]["joints_swept"], 1);
        assert!(r_sw["kinematics"]["total_poses_evaluated"].as_u64().unwrap() >= 12);

        let (ok, r_rst, _) = dispatch_state_tool(
            &mut st,
            "studio_kinematics",
            &json!({ "action": "reset_pose" }),
        );
        assert!(ok, "{r_rst}");
        assert_eq!(st.phase7.joint_angles.len(), 0);

        // 5. Phase 8: Parametric feature tweak (+2mm) & delete replay, 3D point-to-point ruler, and pose-coupled gravity FEA!
        let (ok, r_twk, _) = dispatch_state_tool(
            &mut st,
            "studio_kinematics",
            &json!({ "action": "tweak_feature", "part": "chassis_base_link", "feature_id": 1, "delta_mm": 2.0 }),
        );
        assert!(ok, "{r_twk}");
        let z_tweaked = st.graph.as_ref().unwrap().parts[0].metrics.bbox_size_mm[2];
        assert!((z_tweaked - 22.0).abs() < 0.25, "expected 16+6=22mm after +2mm tweak, got {z_tweaked}");

        let (ok, r_del, _) = dispatch_state_tool(
            &mut st,
            "studio_kinematics",
            &json!({ "action": "delete_feature", "part": "chassis_base_link", "feature_id": 2 }),
        );
        assert!(ok, "{r_del}");
        assert_eq!(r_del["kinematics"]["remaining_count"], 1);

        let (ok, r_rul, _) = dispatch_state_tool(
            &mut st,
            "studio_measure",
            &json!({ "kind": "point_to_point", "part": "chassis_base_link", "point_a_mm": [0.0, 0.0, 0.0], "point_b_mm": [30.0, 40.0, 0.0] }),
        );
        assert!(ok, "{r_rul}");
        assert!((r_rul["ruler"]["distance_mm"].as_f64().unwrap() - 50.0).abs() < 0.05);
        assert!(st.compute_ruler_3d_overlay().pin_b_scene.is_some());

        let (ok, r_pfea, _) = dispatch_state_tool(
            &mut st,
            "studio_kinematics",
            &json!({ "action": "pose_fea", "poses": { "arm_yaw": 45.0 }, "payload_kg": 1.0 }),
        );
        assert!(ok, "{r_pfea}");
        assert!(r_pfea["kinematics"]["peak_bending_moment_nm"].as_f64().unwrap() > 0.0);
        assert!(st.phase8.pose_fea_badge.is_some());

        // 6. Phase 9: Agent Twin persistence (.solidproj/01_brief/twin_state.json), Action Journal & Hardware Telemetry stream!
        let fake_proj = dir.join("saved_twin.solidproj");
        std::fs::create_dir_all(fake_proj.join("01_brief")).unwrap();
        st.active_project_dir = Some(fake_proj.clone());
        let hw = st
            .ingest_hardware_joint_telemetry(
                "ros2_bridge",
                &std::collections::HashMap::from([("arm_yaw".to_string(), 25.0)]),
            )
            .unwrap();
        assert_eq!(hw["frame"], 1);
        assert!(st.phase9.hardware_stream_badge.is_some());
        st.save_twin_persistence();
        assert!(fake_proj.join("01_brief/twin_state.json").is_file());

        // Wipe in-memory feature trees & journal, then restore from .solidproj/01_brief/twin_state.json!
        st.phase7.feature_trees.clear();
        st.phase9.action_journal.clear();
        st.restore_twin_persistence();
        assert_eq!(
            st.phase7
                .feature_trees
                .get("chassis_base_link")
                .map(|t| t.nodes.len()),
            Some(1)
        );
        assert!(!st.phase9.action_journal.is_empty());

        let (ok, r_ts, _) = dispatch_state_tool(
            &mut st,
            "studio_kinematics",
            &json!({ "action": "twin_status" }),
        );
        assert!(ok, "{r_ts}");
        assert_eq!(r_ts["kinematics"]["hardware_stream_source"], "ros2_bridge");

        let _ = std::fs::remove_dir_all(&dir);
    }
}
