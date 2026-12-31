//! Local Multi-Agent Detection & Setup Modal (`Codex` / `AGY` / `Octos`).
//!
//! Mirrors the Aisle Studio / Hagency onboarding flow:
//! - Parallel non-blocking local binary + auth/account + live model probing
//! - Zero credentials stored by Solid Studio (strictly reuses each CLI's local login)
//! - Instant live runtime, model, reasoning-effort, and permission switching

use super::*;
use crate::agent_setup::{self, AgentRuntime};

impl App {
    pub(super) fn open_agent_setup(&mut self, cx: &mut Cx) {
        self.close_screen_picker(cx);
        self.agent_setup_draft = self.state.agent_profile.clone();
        self.agent_setup_notice.clear();
        self.agent_setup_open = true;
        self.state
            .agent_probes
            .ensure_started(paths::resolve_codex_cwd());
        cx.set_key_focus(Area::Empty);
        self.sync_agent_setup(cx);
    }

    pub(super) fn close_agent_setup(&mut self, cx: &mut Cx) {
        self.agent_setup_open = false;
        self.agent_setup_notice.clear();
        self.ui
            .view(cx, ids!(agent_setup_modal))
            .set_visible(cx, false);
        self.ui.redraw(cx);
    }

    pub(super) fn sync_agent_setup(&mut self, cx: &mut Cx) {
        self.ui
            .view(cx, ids!(agent_setup_modal))
            .set_visible(cx, self.agent_setup_open);
        if !self.agent_setup_open {
            return;
        }

        // Top summary badge across all 3 runtimes
        let any_probing = self.state.agent_probes.probes.iter().any(|p| p.probing);
        let ready_count = self
            .state
            .agent_probes
            .probes
            .iter()
            .filter(|p| p.auth_verified)
            .count();
        let (s_txt, s_bg, s_bd, s_fg) = if any_probing {
            (
                "探测本地 Agent 中…".to_string(),
                vec4(0.12, 0.18, 0.27, 1.0),
                vec4(0.28, 0.54, 0.86, 1.0),
                vec4(0.60, 0.84, 1.0, 1.0),
            )
        } else if ready_count > 0 {
            (
                format!("已就绪 {ready_count}/3"),
                vec4(0.11, 0.17, 0.14, 1.0),
                vec4(0.23, 0.46, 0.34, 1.0),
                vec4(0.45, 0.89, 0.64, 1.0),
            )
        } else {
            (
                "待登录或安装".to_string(),
                vec4(0.22, 0.17, 0.11, 1.0),
                vec4(0.62, 0.43, 0.19, 1.0),
                vec4(1.0, 0.78, 0.46, 1.0),
            )
        };
        Self::style_box(cx, &self.ui.widget(cx, ids!(as_status_badge)), s_bg, s_bd);
        Self::style_text_color(cx, &self.ui.widget(cx, ids!(lbl_as_status)), s_fg);
        self.ui.label(cx, ids!(lbl_as_status)).set_text(cx, &s_txt);

        // 3 Live-Probed Runtime Cards
        let cards = [
            (
                AgentRuntime::Codex,
                ids!(as_card_codex),
                ids!(btn_as_rt_codex),
                ids!(lbl_as_rt_codex_sub),
            ),
            (
                AgentRuntime::Antigravity,
                ids!(as_card_agy),
                ids!(btn_as_rt_agy),
                ids!(lbl_as_rt_agy_sub),
            ),
            (
                AgentRuntime::Octos,
                ids!(as_card_octos),
                ids!(btn_as_rt_octos),
                ids!(lbl_as_rt_octos_sub),
            ),
        ];
        for (rt, card_id, btn_id, sub_id) in cards {
            let probe = self.state.agent_probes.probe_for(rt);
            let selected = self.agent_setup_draft.runtime == rt;
            let dot = if probe.probing {
                "◌"
            } else if probe.auth_verified {
                "●"
            } else if probe.installed {
                "◐"
            } else {
                "○"
            };
            self.ui
                .button(cx, btn_id)
                .set_text(cx, &format!("{dot} {} · {}", rt.short_name(), probe.status_tag()));
            let sub = if probe.probing {
                "正在探测账号与模型…".to_string()
            } else if probe.auth_verified {
                let ver = probe.version.as_deref().unwrap_or("已验证");
                let m_cnt = probe.live_models.len();
                if m_cnt > 0 {
                    format!("v{ver} · {m_cnt} 个实时模型")
                } else if let Some(acct) = &probe.account_label {
                    truncate_label(acct, 22)
                } else {
                    format!("v{ver} · 已就绪")
                }
            } else if probe.installed {
                let ver = probe.version.as_deref().unwrap_or("已安装");
                format!("v{ver} · 需登录/配置")
            } else {
                format!("未检测到 `{}`", rt.default_binary())
            };
            self.ui.label(cx, sub_id).set_text(cx, &sub);

            let accent = if probe.auth_verified {
                vec4(0.31, 0.80, 0.54, 1.0)
            } else if probe.probing {
                vec4(0.36, 0.65, 0.98, 1.0)
            } else {
                vec4(0.88, 0.64, 0.30, 1.0)
            };
            Self::style_variant_card(cx, &self.ui.widget(cx, btn_id), selected, accent);
            let (cbg, cbd) = if selected {
                (
                    vec4(0.15, 0.20, 0.24, 1.0),
                    vec4(accent.x, accent.y, accent.z, 0.85),
                )
            } else {
                (vec4(0.17, 0.18, 0.21, 1.0), vec4(0.24, 0.25, 0.30, 1.0))
            };
            Self::style_box(cx, &self.ui.widget(cx, card_id), cbg, cbd);
        }

        // Selected Runtime Account / Transport Detail Card
        let rt = self.agent_setup_draft.runtime;
        let probe = self.state.agent_probes.probe_for(rt).clone();
        let (acct_title, title_fg) = if probe.probing {
            (
                format!("◌ {} · 正在实时验证本地登录与模型…", rt.display_name()),
                vec4(0.60, 0.84, 1.0, 1.0),
            )
        } else if probe.auth_verified {
            let who = probe.account_label.as_deref().unwrap_or("本地凭证已验证");
            (
                format!("✓ {} · {who}", rt.display_name()),
                vec4(0.49, 0.91, 0.67, 1.0),
            )
        } else if probe.installed {
            (
                format!("⚠ {} · 已安装，待登录/配置", rt.display_name()),
                vec4(1.0, 0.80, 0.48, 1.0),
            )
        } else {
            (
                format!("✕ {} · 本机未安装 `{}`", rt.display_name(), rt.default_binary()),
                vec4(1.0, 0.58, 0.55, 1.0),
            )
        };
        self.ui
            .label(cx, ids!(lbl_as_acct_title))
            .set_text(cx, &acct_title);
        Self::style_text_color(cx, &self.ui.widget(cx, ids!(lbl_as_acct_title)), title_fg);

        let detail = if let Some(bin) = &probe.binary_path {
            format!("{}  ·  {}", probe.auth_detail, bin.display())
        } else {
            probe.auth_detail.clone()
        };
        self.ui
            .label(cx, ids!(lbl_as_acct_detail))
            .set_text(cx, &detail);
        self.ui
            .label(cx, ids!(lbl_as_transport))
            .set_text(cx, &format!("传输协议：{}", rt.transport_summary()));

        let login_btn = self.ui.button(cx, ids!(btn_as_login));
        login_btn.set_visible(cx, probe.installed);
        login_btn.set_text(
            cx,
            if rt == AgentRuntime::Octos {
                "配置引导"
            } else if probe.auth_verified {
                "切换账号"
            } else {
                "登录账号"
            },
        );
        self.ui
            .button(cx, ids!(btn_as_check))
            .set_visible(cx, probe.installed);

        // Live Discovered Model Selector (up to 4 choices in a 2x2 grid)
        let models = probe.available_models();
        let model_ids = [
            ids!(btn_as_model_0),
            ids!(btn_as_model_1),
            ids!(btn_as_model_2),
            ids!(btn_as_model_3),
        ];
        let matched_any = models
            .iter()
            .take(4)
            .any(|(id, _)| !self.agent_setup_draft.model.is_empty() && *id == self.agent_setup_draft.model);
        for (i, btn_id) in model_ids.iter().enumerate() {
            if let Some((id, label)) = models.get(i) {
                self.ui.button(cx, *btn_id).set_visible(cx, true);
                self.ui
                    .button(cx, *btn_id)
                    .set_text(cx, &truncate_label(label, 32));
                let active = if matched_any {
                    self.agent_setup_draft.model == *id
                } else {
                    i == 0
                };
                Self::style_variant_card(
                    cx,
                    &self.ui.widget(cx, *btn_id),
                    active,
                    vec4(0.36, 0.65, 0.98, 1.0),
                );
            } else {
                self.ui.button(cx, *btn_id).set_visible(cx, false);
            }
        }

        // Reasoning Effort Selector
        let efforts = rt.efforts();
        let effort_ids = [
            ids!(btn_as_effort_0),
            ids!(btn_as_effort_1),
            ids!(btn_as_effort_2),
            ids!(btn_as_effort_3),
        ];
        let effort_matched = efforts
            .iter()
            .any(|(code, _)| *code == self.agent_setup_draft.effort);
        for (i, btn_id) in effort_ids.iter().enumerate() {
            if let Some((code, label)) = efforts.get(i) {
                self.ui.button(cx, *btn_id).set_visible(cx, true);
                self.ui.button(cx, *btn_id).set_text(cx, label);
                let active = if effort_matched {
                    self.agent_setup_draft.effort == *code
                } else {
                    i == 1
                };
                Self::style_layer_toggle(cx, &self.ui.widget(cx, *btn_id), active);
            } else {
                self.ui.button(cx, *btn_id).set_visible(cx, false);
            }
        }

        // Permission Policy Toggle
        Self::style_variant_card(
            cx,
            &self.ui.widget(cx, ids!(btn_as_policy_ui)),
            !self.agent_setup_draft.workspace_write,
            vec4(0.31, 0.80, 0.54, 1.0),
        );
        Self::style_variant_card(
            cx,
            &self.ui.widget(cx, ids!(btn_as_policy_dev)),
            self.agent_setup_draft.workspace_write,
            vec4(0.92, 0.62, 0.28, 1.0),
        );

        // Inline Notice
        let has_notice = !self.agent_setup_notice.is_empty();
        self.ui
            .label(cx, ids!(lbl_as_notice))
            .set_visible(cx, has_notice);
        if has_notice {
            self.ui
                .label(cx, ids!(lbl_as_notice))
                .set_text(cx, &self.agent_setup_notice);
        }

        // Save button
        let save_btn = self.ui.button(cx, ids!(btn_as_save));
        save_btn.set_enabled(cx, probe.installed);
        save_btn.set_text(cx, &format!("保存并切换为 {}", rt.short_name()));
    }

    pub(super) fn handle_agent_setup_actions(&mut self, cx: &mut Cx, actions: &Actions) {
        if self.ui.button(cx, ids!(btn_as_close)).clicked(actions)
            || self.ui.button(cx, ids!(btn_as_cancel)).clicked(actions)
        {
            self.close_agent_setup(cx);
            return;
        }
        let mut dirty = false;
        if self.ui.button(cx, ids!(btn_as_reprobe)).clicked(actions) {
            self.state
                .agent_probes
                .trigger_all(paths::resolve_codex_cwd());
            self.agent_setup_notice = "已重新并行探测 Codex、AGY 与 Octos…".into();
            dirty = true;
        }
        if self.ui.button(cx, ids!(btn_as_check)).clicked(actions) {
            let rt = self.agent_setup_draft.runtime;
            self.state
                .agent_probes
                .trigger_one(rt, paths::resolve_codex_cwd());
            self.agent_setup_notice = format!("正在重新验证 {} 本地会话…", rt.short_name());
            dirty = true;
        }
        if self.ui.button(cx, ids!(btn_as_login)).clicked(actions) {
            let rt = self.agent_setup_draft.runtime;
            self.agent_setup_notice = match agent_setup::start_runtime_login(
                rt,
                &paths::resolve_codex_cwd(),
            ) {
                Ok(msg) => msg,
                Err(err) => err,
            };
            dirty = true;
        }

        for (rt, btn_id) in [
            (AgentRuntime::Codex, ids!(btn_as_rt_codex)),
            (AgentRuntime::Antigravity, ids!(btn_as_rt_agy)),
            (AgentRuntime::Octos, ids!(btn_as_rt_octos)),
        ] {
            if self.ui.button(cx, btn_id).clicked(actions) {
                if self.agent_setup_draft.runtime != rt {
                    self.agent_setup_draft.runtime = rt;
                    let models = self.state.agent_probes.probe_for(rt).available_models();
                    self.agent_setup_draft.model = models
                        .first()
                        .map(|(id, _)| id.clone())
                        .unwrap_or_default();
                    let efforts = rt.efforts();
                    if !efforts
                        .iter()
                        .any(|(code, _)| *code == self.agent_setup_draft.effort)
                    {
                        self.agent_setup_draft.effort = efforts
                            .get(1)
                            .or_else(|| efforts.first())
                            .map(|(c, _)| (*c).to_string())
                            .unwrap_or_else(|| "medium".into());
                    }
                    self.agent_setup_notice.clear();
                    dirty = true;
                }
            }
        }

        let probe_models = self
            .state
            .agent_probes
            .probe_for(self.agent_setup_draft.runtime)
            .available_models();
        for (i, btn_id) in [
            ids!(btn_as_model_0),
            ids!(btn_as_model_1),
            ids!(btn_as_model_2),
            ids!(btn_as_model_3),
        ]
        .iter()
        .enumerate()
        {
            if self.ui.button(cx, *btn_id).clicked(actions) {
                if let Some((id, _)) = probe_models.get(i) {
                    self.agent_setup_draft.model = id.clone();
                    self.agent_setup_notice.clear();
                    dirty = true;
                }
            }
        }

        let efforts = self.agent_setup_draft.runtime.efforts();
        for (i, btn_id) in [
            ids!(btn_as_effort_0),
            ids!(btn_as_effort_1),
            ids!(btn_as_effort_2),
            ids!(btn_as_effort_3),
        ]
        .iter()
        .enumerate()
        {
            if self.ui.button(cx, *btn_id).clicked(actions) {
                if let Some((code, _)) = efforts.get(i) {
                    self.agent_setup_draft.effort = (*code).to_string();
                    dirty = true;
                }
            }
        }

        if self.ui.button(cx, ids!(btn_as_policy_ui)).clicked(actions) {
            self.agent_setup_draft.workspace_write = false;
            dirty = true;
        }
        if self.ui.button(cx, ids!(btn_as_policy_dev)).clicked(actions) {
            self.agent_setup_draft.workspace_write = true;
            dirty = true;
        }

        if self.ui.button(cx, ids!(btn_as_save)).clicked(actions) {
            if let Some(prev) = self.pending_codex_capture.take() {
                cx.cancel_frame_capture(prev.capture_id);
            }
            self.cancel_pending_tool_capture(cx, "agent switched by user");
            let draft = self.agent_setup_draft.clone();
            match self.state.apply_agent_profile(draft) {
                Ok(()) => {
                    self.close_agent_setup(cx);
                    self.sync_ui(cx);
                }
                Err(err) => {
                    self.agent_setup_notice = err;
                    self.sync_agent_setup(cx);
                }
            }
            return;
        }

        if dirty {
            self.sync_agent_setup(cx);
        }
    }

    pub(super) fn agent_setup_event(&mut self, cx: &mut Cx, event: &Event) -> bool {
        if let Event::KeyDown(k) = event {
            if k.key_code == KeyCode::Escape {
                self.close_agent_setup(cx);
                return true;
            }
        }
        if event.requires_visibility()
            || matches!(
                event,
                Event::KeyDown(_)
                    | Event::KeyUp(_)
                    | Event::TextInput(_)
                    | Event::MouseUp(_)
                    | Event::Drop(_)
                    | Event::Drag(_)
            )
        {
            self.ui
                .widget(cx, ids!(agent_setup_modal))
                .handle_event(cx, event, &mut Scope::empty());
            return true;
        }
        false
    }
}
