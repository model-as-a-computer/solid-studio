//! Octos connection state, recent engineering replies, proposals and chat.
use super::*;

impl App {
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
            ].iter().any(|s| text.contains(s)) || (text.contains("风险") && !text.contains("风险 0 处"));
            let (bg, border, fg) = if warning {
                (vec4(0.21,0.16,0.11,1.),vec4(0.53,0.37,0.19,1.),vec4(1.,0.75,0.46,1.))
            } else if text.contains('✓') || text.contains("通过") {
                (vec4(0.11,0.17,0.13,1.),vec4(0.23,0.49,0.34,1.),vec4(0.46,0.92,0.65,1.))
            } else {
                (vec4(0.17,0.19,0.22,1.),vec4(0.28,0.31,0.36,1.),vec4(0.83,0.86,0.92,1.))
            };
            Self::style_box(cx, &self.ui.widget(cx, *container), bg, border);
            Self::style_text_color(cx, &self.ui.widget(cx, *label), fg);
        }
    }

    pub(super) fn sync_pure_octos_pane(&self, cx: &mut Cx) {
        let ready=self.state.engine_ready();
        let transport=self.state.octos_bridge.mcp_connected;
        let label=if transport && !ready{
            if self.state.can_retry_engine(){"未匹配".to_string()}else{"核对模型…".into()}
        }else{self.state.octos_bridge.connection_badge()};
        let (bg,border,fg)=if ready{
            (vec4(0.11,0.17,0.14,1.),vec4(0.23,0.46,0.34,1.),vec4(0.45,0.89,0.64,1.))
        }else{
            (vec4(0.20,0.16,0.12,1.),vec4(0.57,0.40,0.19,1.),vec4(1.,0.74,0.44,1.))
        };
        Self::style_box(cx,&self.ui.widget(cx,ids!(mcp_badge_wrap)),bg,border);
        Self::style_text_color(cx,&self.ui.widget(cx,ids!(lbl_mcp_badge)),fg);
        self.ui.label(cx,ids!(lbl_mcp_badge)).set_text(cx,&label);
        self.ui.widget(cx,ids!(connection_dot)).set_visible(cx,ready);
        self.ui.label(cx,ids!(octos_title)).set_text(cx,if ready{"Octos · 联动中"}else{"Octos"});
        self.ui.button(cx, ids!(btn_ai_follow)).set_text(
            cx,
            if self.state.ai_follow { "Follow ✓" } else { "Follow" },
        );

        self.sync_receipts(cx);

        // Latest 5 chat turns (or latest 3 when 3-plan optimizer card is open so zero overflow!)
        let has_opt = self.state.optimizer_result.is_some();
        let preview=self.state.plan_preview();
        self.ui.view(cx,ids!(opt_review)).set_visible(cx,preview.is_some());
        self.ui.view(cx,ids!(opt_review_buttons)).set_visible(cx,preview.is_some());
        self.ui.view(cx,ids!(chat_history)).set_visible(cx,preview.is_none());
        if let Some((plan,_,text))=preview{
            self.ui.label(cx,ids!(lbl_opt_review)).set_text(cx,&text);
            self.ui.button(cx,ids!(btn_accept_plan)).set_visible(cx,plan.meets_cost_target && plan.meets_fos_target);
        }
        let bubbles = [
            (ids!(chat_bubble_0), ids!(chat_who_0), ids!(chat_txt_0)),
            (ids!(chat_bubble_1), ids!(chat_who_1), ids!(chat_txt_1)),
            (ids!(chat_bubble_2), ids!(chat_who_2), ids!(chat_txt_2)),
            (ids!(chat_bubble_3), ids!(chat_who_3), ids!(chat_txt_3)),
            (ids!(chat_bubble_4), ids!(chat_who_4), ids!(chat_txt_4)),
        ];
        let max_shown = if has_opt { 2 } else { bubbles.len() };
        let total = self.state.chat.len();
        let start = total.saturating_sub(max_shown);
        let recent = &self.state.chat[start..];
        for (i, (bid, wid, tid)) in bubbles.iter().enumerate() {
            if let Some(msg) = recent.get(i) {
                self.ui.view(cx, *bid).set_visible(cx, true);
                self.ui
                    .label(cx, *wid)
                    .set_text(cx, if msg.from_user { "你" } else { "Octos" });
                self.ui.label(cx, *tid).set_text(cx, &msg.text);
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

        // Conditional Octos 3-Plan Autonomous Optimizer Apply Cards
        self.ui
            .view(cx, ids!(opt_plans_card))
            .set_visible(cx, has_opt);
        if let Some(opt) = &self.state.optimizer_result {
            self.ui.label(cx, ids!(lbl_opt_plans_hdr)).set_text(
                cx,
                &format!(
                    "方案 · {} 台 · {}kg · 目标 {:.2}×",
                    opt.batch_qty, opt.load_kg,opt.min_fos_req
                ),
            );
            for (i, id) in [ids!(btn_opt_plan_0), ids!(btn_opt_plan_1), ids!(btn_opt_plan_2)]
                .iter()
                .enumerate()
            {
                if let Some(p) = opt.plans.get(i) {
                    let applied = opt.applied_idx == Some(i);
                    let tag = if applied {" · 已应用"}else if !p.meets_cost_target || !p.meets_fos_target {" · 未达标"}
                        else if opt.review_idx==Some(i) {" · 预览"} else if p.recommended {" ★"}else{""};
                    self.ui.button(cx, *id).set_visible(cx, true);
                    self.ui.button(cx, *id).set_text(
                        cx,
                        &format!(
                            "{} · ¥{:.2} · {}{tag}",p.short_title,p.unit_tco_cny,
                            if p.min_fos>0. && !p.stress.is_empty(){format!("{:.2}×",p.min_fos)}else{"未验证".into()}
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

        // 3 Stage-Contextual Quick-Action Chips (including 1-click ✦ AI 自主寻优!)
        self.ui.view(cx,ids!(proposal_panel)).set_visible(cx,self.state.proposal_text().is_some());
        if let Some(text)=self.state.proposal_text(){
            self.ui.label(cx,ids!(proposal_detail)).set_text(cx,text);
        }
        let quick=self.state.stage_shortcuts();
        for (id,(label,_)) in [ids!(btn_chip_0),ids!(btn_chip_1),ids!(btn_chip_2)].iter().zip(quick){
            self.ui.button(cx,*id).set_text(cx,label);
        }
    }
}
