//! Local Multi-Agent Detection & Setup Modal (`Codex` / `AGY` / `Octos`).
//!
//! Mirrors the Aisle Studio / Hagency onboarding flow:
//! - Parallel non-blocking local binary + auth/account + live model probing
//! - Octos 3.0 Profile selector, legacy v2 profile import (`octos migrate -y`),
//!   and inline LLM route configuration via OUP 3.0 `profile/llm/upsert`
//! - Zero credentials stored by Solid Studio (strictly reuses each CLI's local store)

use super::*;
use crate::agent_setup::{self, AgentRuntime, OctosRouteDraft, OCTOS_PROVIDERS};

impl App {
    pub(super) fn open_agent_setup(&mut self, cx: &mut Cx) {
        self.close_screen_picker(cx);
        self.agent_setup_draft = self.state.agent_profile.clone();
        if self.agent_setup_draft.octos_profile.trim().is_empty() {
            self.agent_setup_draft.octos_profile = "local".into();
        }
        self.agent_setup_notice.clear();
        self.octos_profile_page = 0;
        self.octos_route_form_open = false;
        self.octos_route_provider_idx = 1; // Default: OpenAI 兼容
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
        self.octos_route_form_open = false;
        self.ui.text_input(cx, ids!(inp_as_or_key)).set_text(cx, "");
        self.ui
            .view(cx, ids!(agent_setup_modal))
            .set_visible(cx, false);
        self.ui.redraw(cx);
    }

    fn models_for_draft(&self, probe: &agent_setup::AgentProbe) -> Vec<(String, String)> {
        if self.agent_setup_draft.runtime == AgentRuntime::Octos {
            probe.models_for_octos_profile(&self.agent_setup_draft.octos_profile)
        } else {
            probe.available_models()
        }
    }

    pub(super) fn sync_agent_setup(&mut self, cx: &mut Cx) {
        self.ui
            .view(cx, ids!(agent_setup_modal))
            .set_visible(cx, self.agent_setup_open);
        if !self.agent_setup_open {
            return;
        }

        if let Some(notice) = self.state.agent_probes.last_action_notice.take() {
            self.agent_setup_notice = notice;
            if self.agent_setup_draft.runtime == AgentRuntime::Octos {
                let probe = self.state.agent_probes.probe_for(AgentRuntime::Octos);
                let models = probe.models_for_octos_profile(&self.agent_setup_draft.octos_profile);
                if let Some((first_m, _)) = models.first() {
                    if self.agent_setup_draft.model.is_empty()
                        || !models.iter().any(|(m, _)| m == &self.agent_setup_draft.model)
                    {
                        self.agent_setup_draft.model = first_m.clone();
                    }
                }
            }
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
                if rt == AgentRuntime::Octos && !probe.octos_profiles.is_empty() {
                    format!("v{ver} · {} 个 Profile", probe.octos_profiles.len())
                } else {
                    let m_cnt = probe.live_models.len();
                    if m_cnt > 0 {
                        format!("v{ver} · {m_cnt} 个实时模型")
                    } else if let Some(acct) = &probe.account_label {
                        truncate_label(acct, 22)
                    } else {
                        format!("v{ver} · 已就绪")
                    }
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
        login_btn.set_visible(cx, probe.installed && rt != AgentRuntime::Octos);
        login_btn.set_text(
            cx,
            if probe.auth_verified {
                "切换账号"
            } else {
                "登录账号"
            },
        );
        self.ui
            .button(cx, ids!(btn_as_check))
            .set_visible(cx, probe.installed);

        // Octos-only Profile Selector + Legacy v2 Migration + Inline Route Form
        let show_octos = rt == AgentRuntime::Octos && probe.installed;
        self.ui
            .view(cx, ids!(as_octos_panel))
            .set_visible(cx, show_octos);
        if show_octos {
            let profiles = &probe.octos_profiles;
            let total_pages = profiles.len().div_ceil(4).max(1);
            if self.octos_profile_page >= total_pages {
                self.octos_profile_page = total_pages - 1;
            }
            let page_start = self.octos_profile_page * 4;
            let show_pager = total_pages > 1;
            self.ui
                .button(cx, ids!(btn_as_op_prev))
                .set_visible(cx, show_pager);
            self.ui
                .button(cx, ids!(btn_as_op_next))
                .set_visible(cx, show_pager);
            self.ui
                .label(cx, ids!(lbl_as_op_page))
                .set_visible(cx, show_pager);
            if show_pager {
                self.ui.label(cx, ids!(lbl_as_op_page)).set_text(
                    cx,
                    &format!("{}/{total_pages}", self.octos_profile_page + 1),
                );
            }
            self.ui.label(cx, ids!(lbl_as_op_hdr)).set_text(
                cx,
                &format!(
                    "Octos Profile（当前：{} · 共 {} 个）",
                    self.agent_setup_draft.octos_profile,
                    profiles.len().max(1)
                ),
            );

            let has_v2 = probe.octos_legacy_v2_count > 0;
            let mig_btn = self.ui.button(cx, ids!(btn_as_op_migrate));
            mig_btn.set_visible(cx, has_v2);
            mig_btn.set_enabled(cx, !self.state.agent_probes.octos_action_busy);
            if has_v2 {
                mig_btn.set_text(cx, &format!("导入旧版 v2 ({})", probe.octos_legacy_v2_count));
            }
            self.ui.button(cx, ids!(btn_as_op_route_toggle)).set_text(
                cx,
                if self.octos_route_form_open {
                    "收起路由配置"
                } else {
                    "+ 配置路由"
                },
            );

            let op_ids = [
                ids!(btn_as_op_0),
                ids!(btn_as_op_1),
                ids!(btn_as_op_2),
                ids!(btn_as_op_3),
            ];
            for (slot, btn_id) in op_ids.iter().enumerate() {
                if let Some(info) = profiles.get(page_start + slot) {
                    self.ui.button(cx, *btn_id).set_visible(cx, true);
                    let active = self.agent_setup_draft.octos_profile == info.id;
                    let m_cnt = info.models.len();
                    let label = if m_cnt > 0 {
                        format!("{} · {} 模型", truncate_label(&info.id, 18), m_cnt)
                    } else {
                        format!("{} · 无路由", truncate_label(&info.id, 18))
                    };
                    self.ui.button(cx, *btn_id).set_text(cx, &label);
                    Self::style_variant_card(
                        cx,
                        &self.ui.widget(cx, *btn_id),
                        active,
                        vec4(0.31, 0.80, 0.54, 1.0),
                    );
                } else {
                    self.ui.button(cx, *btn_id).set_visible(cx, false);
                }
            }

            let summary = probe
                .octos_profile_info(&self.agent_setup_draft.octos_profile)
                .map(|info| {
                    if info.routes_summary.is_empty() {
                        format!("Profile `{}` 暂未绑定 LLM 路由，可点右上角「+ 配置路由」直接添加。", info.id)
                    } else {
                        format!("当前 Profile 路由：{}", truncate_label(&info.routes_summary, 78))
                    }
                })
                .unwrap_or_else(|| "默认使用 `local` Profile".into());
            self.ui
                .label(cx, ids!(lbl_as_op_summary))
                .set_text(cx, &summary);

            self.ui
                .view(cx, ids!(as_octos_route_form))
                .set_visible(cx, self.octos_route_form_open);
            if self.octos_route_form_open {
                let prov_ids = [
                    ids!(btn_as_or_prov_0),
                    ids!(btn_as_or_prov_1),
                    ids!(btn_as_or_prov_2),
                    ids!(btn_as_or_prov_3),
                ];
                for (i, pid) in prov_ids.iter().enumerate() {
                    if let Some((_, label)) = OCTOS_PROVIDERS.get(i) {
                        self.ui.button(cx, *pid).set_text(cx, label);
                        Self::style_layer_toggle(
                            cx,
                            &self.ui.widget(cx, *pid),
                            self.octos_route_provider_idx == i,
                        );
                    }
                }
                self.ui
                    .button(cx, ids!(btn_as_or_save))
                    .set_enabled(cx, !self.state.agent_probes.octos_action_busy);
            }
        }

        // Live Discovered Model Selector (up to 4 choices in a 2x2 grid)
        let models = self.models_for_draft(&probe);
        let model_ids = [
            ids!(btn_as_model_0),
            ids!(btn_as_model_1),
            ids!(btn_as_model_2),
            ids!(btn_as_model_3),
        ];
        let matched_any = models.iter().take(4).any(|(id, _)| {
            !self.agent_setup_draft.model.is_empty() && *id == self.agent_setup_draft.model
        });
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
            if self.ui.button(cx, btn_id).clicked(actions) && self.agent_setup_draft.runtime != rt {
                self.agent_setup_draft.runtime = rt;
                self.octos_route_form_open = false;
                let probe = self.state.agent_probes.probe_for(rt).clone();
                let models = self.models_for_draft(&probe);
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

        // Octos Profile Pagination, Selection, Legacy v2 Import & Inline Route Upsert
        if self.agent_setup_draft.runtime == AgentRuntime::Octos {
            let oct_probe = self.state.agent_probes.probe_for(AgentRuntime::Octos).clone();
            let total_pages = oct_probe.octos_profiles.len().div_ceil(4).max(1);
            if self.ui.button(cx, ids!(btn_as_op_prev)).clicked(actions) {
                self.octos_profile_page = self.octos_profile_page.saturating_sub(1);
                dirty = true;
            }
            if self.ui.button(cx, ids!(btn_as_op_next)).clicked(actions) {
                self.octos_profile_page = (self.octos_profile_page + 1).min(total_pages - 1);
                dirty = true;
            }
            let page_start = self.octos_profile_page * 4;
            for (slot, btn_id) in [
                ids!(btn_as_op_0),
                ids!(btn_as_op_1),
                ids!(btn_as_op_2),
                ids!(btn_as_op_3),
            ]
            .iter()
            .enumerate()
            {
                if self.ui.button(cx, *btn_id).clicked(actions) {
                    if let Some(info) = oct_probe.octos_profiles.get(page_start + slot) {
                        self.agent_setup_draft.octos_profile = info.id.clone();
                        self.agent_setup_draft.model = info.default_model.clone();
                        self.agent_setup_notice.clear();
                        dirty = true;
                    }
                }
            }
            if self.ui.button(cx, ids!(btn_as_op_migrate)).clicked(actions) {
                self.state
                    .agent_probes
                    .trigger_octos_migrate(paths::resolve_codex_cwd());
                self.agent_setup_notice =
                    "正在运行 `octos migrate -y` 导入旧版 v2 Profile 与路由…".into();
                dirty = true;
            }
            if self
                .ui
                .button(cx, ids!(btn_as_op_route_toggle))
                .clicked(actions)
            {
                self.octos_route_form_open = !self.octos_route_form_open;
                dirty = true;
            }
            if self.ui.button(cx, ids!(btn_as_or_cancel)).clicked(actions) {
                self.octos_route_form_open = false;
                self.ui.text_input(cx, ids!(inp_as_or_key)).set_text(cx, "");
                dirty = true;
            }
            for (i, pid) in [
                ids!(btn_as_or_prov_0),
                ids!(btn_as_or_prov_1),
                ids!(btn_as_or_prov_2),
                ids!(btn_as_or_prov_3),
            ]
            .iter()
            .enumerate()
            {
                if self.ui.button(cx, *pid).clicked(actions) {
                    self.octos_route_provider_idx = i;
                    dirty = true;
                }
            }
            if self.ui.button(cx, ids!(btn_as_or_save)).clicked(actions) {
                let provider = OCTOS_PROVIDERS
                    .get(self.octos_route_provider_idx)
                    .map(|(code, _)| (*code).to_string())
                    .unwrap_or_else(|| "openai_compatible".into());
                let base_url = self.ui.text_input(cx, ids!(inp_as_or_url)).text();
                let model = self.ui.text_input(cx, ids!(inp_as_or_model)).text();
                let api_key = self.ui.text_input(cx, ids!(inp_as_or_key)).text();
                if model.trim().is_empty() {
                    self.agent_setup_notice =
                        "请先填写模型 ID（例如 DeepSeek-V4.1-Flash 或 gpt-4o）。".into();
                } else {
                    // Immediately clear API key field from UI state; Studio never persists it.
                    self.ui.text_input(cx, ids!(inp_as_or_key)).set_text(cx, "");
                    self.agent_setup_draft.model = model.trim().to_string();
                    self.octos_route_form_open = false;
                    self.state.agent_probes.trigger_octos_upsert_route(
                        OctosRouteDraft {
                            profile_id: self.agent_setup_draft.octos_profile.clone(),
                            provider,
                            base_url,
                            model,
                            api_key,
                        },
                        paths::resolve_codex_cwd(),
                    );
                    self.agent_setup_notice =
                        "正在通过 OUP 3.0 写入 ~/.octos/octos.db 并刷新模型列表…".into();
                }
                dirty = true;
            }
        }

        let active_probe = self
            .state
            .agent_probes
            .probe_for(self.agent_setup_draft.runtime)
            .clone();
        let probe_models = self.models_for_draft(&active_probe);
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
