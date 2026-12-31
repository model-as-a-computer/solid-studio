//! Codex persistent assistant state, streaming replies, tool approvals,
//! screen-selection chips, engineering receipts, and proposals.
use super::*;
use crate::codex_bridge::CodexMode;
use crate::dock_splitter::DockSplitterAction;

impl App {
    pub(super) fn handle_dock_splitter_actions(&mut self, cx: &mut Cx, actions: &Actions) -> bool {
        let uid = self.ui.widget(cx, ids!(ai_dock_splitter)).widget_uid();
        let mut handled = false;
        for action in actions {
            let Some(wa) = action.as_widget_action() else {
                continue;
            };
            if wa.widget_uid != uid {
                continue;
            }
            match wa.cast::<DockSplitterAction>() {
                DockSplitterAction::DragToX(x) => {
                    self.set_chat_dock_width_from_x(cx, x);
                    handled = true;
                }
                DockSplitterAction::Reset => {
                    self.reset_chat_dock_width(cx);
                    handled = true;
                }
                DockSplitterAction::None => {}
            }
        }
        handled
    }
    fn sync_receipts(&self, cx: &mut Cx) {
        let slots = [
            (ids!(receipt_0), ids!(lbl_receipt_0)),
            (ids!(receipt_1), ids!(lbl_receipt_1)),
        ];
        for (i, (container, label)) in slots.iter().enumerate() {
            let text = self.state.receipts.get(i);
            self.ui.view(cx, *container).set_visible(cx, text.is_some());
            let Some(text) = text else { continue };
            self.ui.label(cx, *label).set_text(cx, text);
            let warning = [
                "未应用", "未验证", "未达标", "失败", "未通过", "超差", "有风险", "错误",
                "无法", "已拒绝", "过期", "不支持", "未确认", "受阻", "待核", "待复核",
            ]
            .iter()
            .any(|s| text.contains(s))
                || (text.contains("风险") && !text.contains("风险 0 处"));
            let (bg, border, fg) = if warning {
                (
                    vec4(0.21, 0.16, 0.11, 1.),
                    vec4(0.53, 0.37, 0.19, 1.),
                    vec4(1., 0.75, 0.46, 1.),
                )
            } else if text.contains('✓') || text.contains("通过") {
                (
                    vec4(0.11, 0.17, 0.13, 1.),
                    vec4(0.23, 0.49, 0.34, 1.),
                    vec4(0.46, 0.92, 0.65, 1.),
                )
            } else {
                (
                    vec4(0.17, 0.19, 0.22, 1.),
                    vec4(0.28, 0.31, 0.36, 1.),
                    vec4(0.83, 0.86, 0.92, 1.),
                )
            };
            Self::style_box(cx, &self.ui.widget(cx, *container), bg, border);
            Self::style_text_color(cx, &self.ui.widget(cx, *label), fg);
        }
    }

    pub(super) fn sync_pure_octos_pane(&mut self, cx: &mut Cx) {
        let ready = self.state.engine_ready();
        let codex = &self.state.codex_bridge;
        let rt_name = codex.active_runtime_name();
        let codex_ready = codex.available();
        let badge = if codex.has_pending_approval() {
            "待审批".into()
        } else if codex.thinking {
            "思考中".into()
        } else if codex_ready && ready {
            format!("MCP {}", self.state.octos_bridge.mcp_tool_count)
        } else if codex_ready {
            "就绪".into()
        } else {
            format!("未装 {rt_name}")
        };
        let (bg, border, fg) = if codex.has_pending_approval() {
            (
                vec4(0.24, 0.17, 0.10, 1.),
                vec4(0.68, 0.45, 0.20, 1.),
                vec4(1.0, 0.80, 0.48, 1.),
            )
        } else if codex.thinking {
            (
                vec4(0.12, 0.18, 0.27, 1.),
                vec4(0.27, 0.52, 0.82, 1.),
                vec4(0.58, 0.82, 1.0, 1.),
            )
        } else if codex_ready || ready {
            (
                vec4(0.11, 0.17, 0.14, 1.),
                vec4(0.23, 0.46, 0.34, 1.),
                vec4(0.45, 0.89, 0.64, 1.),
            )
        } else {
            (
                vec4(0.20, 0.16, 0.12, 1.),
                vec4(0.57, 0.40, 0.19, 1.),
                vec4(1., 0.74, 0.44, 1.),
            )
        };
        Self::style_box(cx, &self.ui.widget(cx, ids!(mcp_badge_wrap)), bg, border);
        Self::style_text_color(cx, &self.ui.widget(cx, ids!(lbl_mcp_badge)), fg);
        self.ui.label(cx, ids!(lbl_mcp_badge)).set_text(cx, &badge);
        self.ui
            .widget(cx, ids!(connection_dot))
            .set_visible(cx, codex_ready || ready);
        self.ui
            .button(cx, ids!(btn_agent_setup))
            .set_text(cx, &format!("⚙ {rt_name} ▾"));

        // Mode button: ReadOnly vs WorkspaceWrite
        let mode_btn = self.ui.button(cx, ids!(btn_codex_mode));
        mode_btn.set_text(cx, codex.mode.badge_label());
        let (mbg, mbd, mfg) = match codex.mode {
            CodexMode::ReadOnly => (
                vec4(0.14, 0.17, 0.22, 1.),
                vec4(0.26, 0.35, 0.48, 1.),
                vec4(0.64, 0.78, 0.97, 1.),
            ),
            CodexMode::WorkspaceWrite => (
                vec4(0.25, 0.17, 0.11, 1.),
                vec4(0.72, 0.48, 0.22, 1.),
                vec4(1.0, 0.80, 0.50, 1.),
            ),
        };
        Self::style_pill(cx, &self.ui.widget(cx, ids!(btn_codex_mode)), mbg, mbd, mfg);

        self.ui.button(cx, ids!(btn_ai_follow)).set_text(
            cx,
            if self.state.ai_follow {
                "Follow ✓"
            } else {
                "Follow"
            },
        );

        // Live activity bar
        let show_activity = codex.thinking || self.pending_codex_capture.is_some();
        self.ui
            .view(cx, ids!(codex_activity_bar))
            .set_visible(cx, show_activity);
        if show_activity {
            let act = if self.pending_codex_capture.is_some() {
                "正在截取当前屏幕与控件树…".to_string()
            } else if codex.activity.is_empty() {
                format!("{rt_name} 思考中…")
            } else {
                format!("{rt_name} · {}", codex.activity)
            };
            self.ui
                .label(cx, ids!(lbl_codex_activity))
                .set_text(cx, &act);
        }

        // Tool approval card (FIFO queue + bounded scroll so buttons are ALWAYS visible)
        let approval = codex.current_approval();
        let approval_count = codex.pending_approvals.len();
        self.ui
            .view(cx, ids!(codex_approval_panel))
            .set_visible(cx, approval.is_some());
        if let Some(ap) = approval {
            let title = if approval_count > 1 {
                format!("{}（待确认 {approval_count} 项）", ap.summary)
            } else {
                ap.summary.clone()
            };
            self.ui
                .label(cx, ids!(lbl_codex_approval_title))
                .set_text(cx, &title);
            self.ui
                .label(cx, ids!(lbl_codex_approval_detail))
                .set_text(cx, &ap.detail);
            let all_btn = self.ui.button(cx, ids!(btn_codex_approve_all));
            all_btn.set_visible(cx, approval_count > 1);
            if approval_count > 1 {
                all_btn.set_text(cx, &format!("全部允许 ({approval_count})"));
            }
        }

        // Screen selections attachment chips
        let has_picks = !self.screen_selections.is_empty();
        self.ui
            .view(cx, ids!(screen_picks_bar))
            .set_visible(cx, has_picks);
        if has_picks {
            let chips = self
                .screen_selections
                .iter()
                .map(|s| s.chip_label())
                .collect::<Vec<_>>()
                .join("   ");
            self.ui
                .label(cx, ids!(lbl_screen_picks))
                .set_text(cx, &format!("已附带选区：{chips}"));
        }

        // Screen-awareness toolbar
        let picker_on = self
            .ui
            .widget(cx, ids!(screen_picker_overlay))
            .borrow::<crate::screen_picker::ScreenPickerOverlay>()
            .is_some_and(|p| p.is_active());
        self.ui.button(cx, ids!(btn_ai_pick)).set_text(
            cx,
            if picker_on {
                "⌖ 选区中 (Esc)"
            } else {
                "⌖ 选区提问"
            },
        );
        self.ui.button(cx, ids!(btn_ai_screen)).set_text(
            cx,
            if codex.screen_sync {
                "👁 读屏 ✓"
            } else {
                "👁 读屏关"
            },
        );
        let (sbg, sbd, sfg) = if codex.screen_sync {
            (
                vec4(0.11, 0.18, 0.14, 1.),
                vec4(0.24, 0.49, 0.34, 1.),
                vec4(0.49, 0.91, 0.66, 1.),
            )
        } else {
            (
                vec4(0.16, 0.17, 0.20, 1.),
                vec4(0.28, 0.30, 0.35, 1.),
                vec4(0.62, 0.65, 0.72, 1.),
            )
        };
        Self::style_pill(cx, &self.ui.widget(cx, ids!(btn_ai_screen)), sbg, sbd, sfg);
        let model_tag = codex.active_model_label();
        let thread_lbl = match &codex.thread_id {
            Some(tid) => {
                let tail: String = tid.chars().rev().take(6).collect::<String>().chars().rev().collect();
                format!("{model_tag} · #{tail}")
            }
            None => format!("{model_tag} · ⌘⇧I"),
        };
        self.ui
            .label(cx, ids!(lbl_codex_thread))
            .set_text(cx, &thread_lbl);

        self.sync_receipts(cx);

        // Keep chat turns visible beside optional plan cards.
        let has_opt = self.state.optimizer_result.is_some();
        let preview = self.state.plan_preview();
        self.ui
            .view(cx, ids!(opt_review))
            .set_visible(cx, preview.is_some());
        self.ui
            .view(cx, ids!(opt_review_buttons))
            .set_visible(cx, preview.is_some());
        self.ui
            .view(cx, ids!(chat_history))
            .set_visible(cx, preview.is_none());
        if let Some((plan, _, text)) = preview {
            self.ui.label(cx, ids!(lbl_opt_review)).set_text(cx, &text);
            self.ui
                .button(cx, ids!(btn_accept_plan))
                .set_visible(cx, plan.meets_cost_target && plan.meets_fos_target);
        }
        let bubbles = crate::ui_dsl::conversation::MESSAGES;
        let max_shown = if has_opt { 4 } else { bubbles.len() };
        let total = self.state.chat.len();
        let start = total.saturating_sub(max_shown);
        let recent = &self.state.chat[start..];
        let now = Cx::monotonic_now();
        let copied_idx = self
            .copied_chat_feedback
            .filter(|(_, ts)| (now - *ts) < 2.0)
            .map(|(idx, _)| idx);
        self.visible_chat_indices.clear();
        for (i, (bid, wid, cid, tid)) in bubbles.iter().enumerate() {
            if let Some(msg) = recent.get(i) {
                let msg_idx = start + i;
                self.visible_chat_indices.push(msg_idx);
                self.ui.view(cx, *bid).set_visible(cx, true);
                let who = if msg.from_user {
                    "你"
                } else {
                    msg.speaker.as_deref().unwrap_or(rt_name)
                };
                self.ui.label(cx, *wid).set_text(cx, who);
                let just_copied = copied_idx == Some(msg_idx);
                let copy_btn = self.ui.button(cx, *cid);
                copy_btn.set_visible(cx, !msg.text.trim().is_empty());
                copy_btn.set_text(cx, if just_copied { "✓" } else { "❐" });
                let (cbg, cbd, cfg) = if just_copied {
                    (
                        vec4(0.11, 0.21, 0.16, 1.0),
                        vec4(0.24, 0.56, 0.39, 1.0),
                        vec4(0.49, 0.92, 0.67, 1.0),
                    )
                } else {
                    (
                        vec4(0.14, 0.15, 0.19, 1.0),
                        vec4(0.21, 0.23, 0.28, 1.0),
                        vec4(0.58, 0.63, 0.72, 1.0),
                    )
                };
                Self::style_pill(cx, &self.ui.widget(cx, *cid), cbg, cbd, cfg);
                self.ui.widget(cx, *tid).set_text(cx, &msg.text);
                let bw = self.ui.widget(cx, *bid);
                if msg.from_user {
                    Self::style_box(
                        cx,
                        &bw,
                        vec4(0.15, 0.21, 0.30, 1.0),
                        vec4(0.30, 0.48, 0.78, 0.85),
                    );
                } else {
                    Self::style_box(
                        cx,
                        &bw,
                        vec4(0.17, 0.18, 0.21, 1.0),
                        vec4(0.24, 0.25, 0.30, 1.0),
                    );
                }
            } else {
                self.ui.view(cx, *bid).set_visible(cx, false);
            }
        }

        // Conditional 3-Plan Autonomous Optimizer Apply Cards
        self.ui
            .view(cx, ids!(opt_plans_card))
            .set_visible(cx, has_opt);
        if let Some(opt) = &self.state.optimizer_result {
            self.ui.label(cx, ids!(lbl_opt_plans_hdr)).set_text(
                cx,
                &format!(
                    "方案 · {} 台 · {}kg · 目标 {:.2}×",
                    opt.batch_qty, opt.load_kg, opt.min_fos_req
                ),
            );
            for (i, id) in [
                ids!(btn_opt_plan_0),
                ids!(btn_opt_plan_1),
                ids!(btn_opt_plan_2),
            ]
            .iter()
            .enumerate()
            {
                if let Some(p) = opt.plans.get(i) {
                    let applied = opt.applied_idx == Some(i);
                    let tag = if applied {
                        " · 已应用"
                    } else if !p.meets_cost_target || !p.meets_fos_target {
                        " · 未达标"
                    } else if opt.review_idx == Some(i) {
                        " · 预览"
                    } else if p.recommended {
                        " ★"
                    } else {
                        ""
                    };
                    self.ui.button(cx, *id).set_visible(cx, true);
                    self.ui.button(cx, *id).set_text(
                        cx,
                        &format!(
                            "{} · ¥{:.2} · {}{tag}",
                            p.short_title,
                            p.unit_tco_cny,
                            if p.min_fos > 0. && !p.stress.is_empty() {
                                format!("{:.2}×", p.min_fos)
                            } else {
                                "未验证".into()
                            }
                        ),
                    );
                    let w = self.ui.widget(cx, *id);
                    Self::style_variant_card(
                        cx,
                        &w,
                        applied || (opt.applied_idx.is_none() && p.recommended),
                        if applied {
                            vec4(0.31, 0.80, 0.54, 1.0)
                        } else {
                            vec4(0.36, 0.65, 0.98, 1.0)
                        },
                    );
                } else {
                    self.ui.button(cx, *id).set_visible(cx, false);
                }
            }
        }

        // 3 Stage-Contextual Quick-Action Chips
        self.ui
            .view(cx, ids!(proposal_panel))
            .set_visible(cx, self.state.proposal_text().is_some());
        if let Some(text) = self.state.proposal_text() {
            self.ui.label(cx, ids!(proposal_detail)).set_text(cx, text);
        }
        let quick = self.state.stage_shortcuts();
        for (id, (label, _)) in [ids!(btn_chip_0), ids!(btn_chip_1), ids!(btn_chip_2)]
            .iter()
            .zip(quick)
        {
            self.ui.button(cx, *id).set_text(cx, label);
        }

        // Auto-scroll conversation to the newest message whenever chat grows or streams.
        let chat_sig = (
            self.state.chat.len(),
            self.state.chat.last().map_or(0, |m| m.text.len()),
        );
        if chat_sig != self.last_chat_sig {
            self.last_chat_sig = chat_sig;
            self.chat_pin_frames = 2;
            self.ui
                .view(cx, ids!(conversation_scroll))
                .set_scroll_pos(cx, dvec2(0.0, 1e9));
            self.next_frame = cx.new_next_frame();
        }
    }
}
