//! Universal `solid-studio` v2.1 Application Controller (`ADR-16` + `ADR-17` + `ADR-18`).
//!
//! Wires:
//! - Physical 3-Pane Decoupled Workspace (`Left Workbench 308px` | `Center Pure 3D Stage` | `Right 100% Pure Octos Chat 332px`)
//! - Realigned 4-stage flow (`1 Import` -> `2 Allocate` -> `3 Adapt` -> `4 Ship`)
//! - Native Makepad Vector Log-Scale `TcoCrossoverChart` (`50 -> 5,000 台`)
//! - 5 Hardware-Z-Buffered Native Metal 3D Renderers (`Assembly3D`, `FabBeads3D`, `Mold3D`, `Cnc3D`, `Sla3D`)
//! - Non-blocking `FabWorker` + `OctosBridge` + 60fps `NextFrame` animations

use crate::cad_loader::normalize_user_path;
use crate::dial_gauge::{DialGaugeData, TactileDialGauge};
use crate::drawing_view::IsoDrawingView;
use crate::model::{
    format_cny, format_wan, resin_index_by_id, AdaptProcess,
    AdaptScopeMode, AdaptSubTab, BeadColorMode, CncSubMode, CncVariant, ColorCodeMode,
    CoolingChannelKind, FdmFilament, FdmVariant, GlobalStrategy, MoldSteel, MoldSubMode,
    MoldVariant, PeelViewMode, PrinterProfile, ShipViewMode, SlaPrinterArch, SlaSubMode,
    SlaVariant, TopStage, WarpageDisplayMode,
};
use crate::monte_carlo_chart::MonteCarloChart;
use crate::paths;
use crate::state::{FdmPreview, PendingCloseAction, ScreenMode, StudioState};
use crate::tco_chart::{TcoChartAction, TcoCrossoverChart};
use crate::section_track::{SectionAction, SectionTrack};
use crate::model::SectionAxis;
use crate::viewport3d::{SolidViewport3D, Viewport3DAction};
use crate::state::{FillField,TradeAxis};
use makepad_widgets::*;
use std::path::PathBuf;
use std::sync::mpsc::{self, Receiver};

mod intake;
mod recovery;
mod agent_setup_ui;
mod conversation;
mod codex_screen;
mod codex_tools;
mod engineering;
mod quote;
mod processes;
mod shipping;
mod stage;
mod scene;
mod navigation_actions;
mod process_actions;
mod stage_actions;

#[path="file_menu.rs"]
mod file_menu;
#[path="surface_prompt.rs"]
mod surface_prompt;
#[path="brief_view.rs"]
mod brief_view;
#[path="responsive.rs"]
mod responsive;
use file_menu::{FileMenu,Mode as DocumentMode};
#[path="study.rs"]
mod study;
#[path="control_snapshot.rs"]
mod control_snapshot;

enum PickerResult {
    CadFile(PathBuf),
    ProjectDir(PathBuf),
    Cancelled,
    Error(String),
}

#[derive(Script, ScriptHook)]
pub struct App {
    #[live]
    pub ui: WidgetRef,
    #[rust]
    pub state: StudioState,
    #[rust]
    next_frame: NextFrame,
    #[rust]
    live_timer: Timer,
    #[rust]
    picker_rx: Option<Receiver<PickerResult>>,
    #[rust]
    documents:FileMenu,
    #[rust]
    quote:quote::Panel,
    #[rust]
    recovery: recovery::Panel,
    #[rust]
    surface:Option<surface_prompt::Proposal>,
    #[rust]
    study:study::Playback,
    #[rust]
    layout:responsive::Layout,
    #[rust]
    last_unit_click_id: String,
    #[rust]
    last_unit_click_time: f64,
    #[rust]
    last_alloc_click_id: String,
    #[rust]
    last_alloc_click_time: f64,
    // IDs at the time the row labels were painted. A worker may have
    // changed a price (and the ordering) before the click reaches us.
    #[rust]
    import_ids:Vec<String>,
    #[rust]
    allocation_ids:Vec<String>,
    #[rust]
    last_window_height: f64,
    #[rust]
    recent_actions: std::collections::VecDeque<String>,
    #[rust]
    screen_selections: Vec<crate::screen_capture::ScreenSelection>,
    #[rust]
    pending_codex_capture: Option<codex_screen::PendingCodexCapture>,
    #[rust]
    pending_tool_capture: Option<codex_tools::PendingToolCapture>,
    #[rust]
    last_chat_sig: (usize, usize),
    #[rust]
    chat_pin_frames: u8,
    #[rust]
    agent_setup_open: bool,
    #[rust]
    agent_setup_draft: crate::agent_setup::AgentProfile,
    #[rust]
    agent_setup_notice: String,
    #[rust]
    octos_profile_page: usize,
    #[rust]
    octos_route_form_open: bool,
    #[rust]
    octos_route_provider_idx: usize,
    #[rust]
    visible_chat_indices: Vec<usize>,
    #[rust]
    copied_chat_feedback: Option<(usize, f64)>,
}

impl App {
    fn style_pill(cx: &mut Cx, w: &WidgetRef, bg: Vec4f, bd: Vec4f, fg: Vec4f) {
        let mut w = w.clone();
        script_apply_eval!(cx, w, {
            draw_bg +: {
                color: #(bg)
                border_color: #(bd)
            }
            draw_text +: {
                color: #(fg)
            }
        });
    }

    fn style_box(cx: &mut Cx, w: &WidgetRef, bg: Vec4f, bd: Vec4f) {
        let mut w = w.clone();
        script_apply_eval!(cx, w, {
            draw_bg +: {
                color: #(bg)
                border_color: #(bd)
            }
        });
    }

    fn style_text_color(cx: &mut Cx, w: &WidgetRef, fg: Vec4f) {
        let mut w = w.clone();
        script_apply_eval!(cx, w, {
            draw_text +: { color: #(fg) }
        });
    }

    fn style_active_tab(cx: &mut Cx, w: &WidgetRef, active: bool) {
        if active {
            Self::style_pill(
                cx,
                w,
                vec4(0.18, 0.25, 0.36, 1.0),
                vec4(0.35, 0.60, 0.98, 0.9),
                vec4(0.95, 0.97, 1.0, 1.0),
            );
        } else {
            Self::style_pill(
                cx,
                w,
                vec4(0.0, 0.0, 0.0, 0.0),
                vec4(0.0, 0.0, 0.0, 0.0),
                vec4(0.64, 0.67, 0.74, 1.0),
            );
        }
    }

    fn style_variant_card(cx: &mut Cx, w: &WidgetRef, active: bool, accent: Vec4f) {
        if active {
            Self::style_pill(
                cx,
                w,
                vec4(accent.x * 0.22, accent.y * 0.22, accent.z * 0.22, 1.0),
                vec4(accent.x, accent.y, accent.z, 0.92),
                vec4(0.96, 0.98, 1.0, 1.0),
            );
        } else {
            Self::style_pill(
                cx,
                w,
                vec4(0.15, 0.16, 0.19, 1.0),
                vec4(0.23, 0.24, 0.29, 1.0),
                vec4(0.80, 0.83, 0.89, 1.0),
            );
        }
    }

    fn style_layer_toggle(cx: &mut Cx, w: &WidgetRef, on: bool) {
        if on {
            Self::style_pill(
                cx,
                w,
                vec4(0.14, 0.24, 0.20, 1.0),
                vec4(0.30, 0.72, 0.49, 0.85),
                vec4(0.75, 0.96, 0.84, 1.0),
            );
        } else {
            Self::style_pill(
                cx,
                w,
                vec4(0.16, 0.17, 0.20, 1.0),
                vec4(0.25, 0.27, 0.32, 1.0),
                vec4(0.60, 0.63, 0.70, 1.0),
            );
        }
    }

    pub fn sync_ui(&mut self, cx: &mut Cx) {
        if self.state.quit_confirmed{
            self.state.octos_bridge.shutdown();
            cx.quit();
            return;
        }
        self.sync_study(cx);
        let in_hub = self.state.screen == ScreenMode::Hub;
        if in_hub && self.surface.is_some(){self.dismiss_surface(cx);}
        if self.state.inspecting().is_none(){self.state.brief.inspection=None;}
        if !in_hub && self.state.take_trade_reveal() && !self.panes().1{
            self.toggle_pane(true);
        }
        self.ui.view(cx, ids!(hub_screen)).set_visible(cx, in_hub);
        self.ui
            .view(cx, ids!(workspace_screen))
            .set_visible(cx, !in_hub);

        // ---- 1. TopBar & Unsaved Close-Guard Modal ----
        self.sync_top_bar(cx, in_hub);
        self.fit_top_bar(cx,in_hub);
        self.sync_documents(cx);
        self.sync_quote(cx);
        self.sync_agent_setup(cx);
        self.ui.view(cx,ids!(stl_units_modal)).set_visible(cx,self.state.stl_confirmation.is_some());
        if let Some(p)=&self.state.stl_confirmation{
            let [x,y,z]=p.dimensions;
            self.ui.label(cx,ids!(lbl_stl_size)).set_text(cx,&format!(
                "STL 不含单位标记。原始尺寸 {x:.4} × {y:.4} × {z:.4}。请选择源文件的单位，预览、分析和交付均会按此换算为毫米。"));
            cx.set_key_focus(self.ui.widget(cx,ids!(btn_units_cancel)).area());
        }
        self.ui.button(cx,ids!(btn_hub_units)).set_text(cx,if self.state.ask_stl_units{"STL · 每次询问"}else{"STL · mm"});
        self.ui
            .view(cx, ids!(close_guard_modal))
            .set_visible(cx, self.state.close_guard_open);
        if self.state.close_guard_open {
            cx.set_key_focus(self.ui.widget(cx, ids!(btn_guard_cancel)).area());
            let has_err = !self.state.last_save_error.is_empty();
            self.ui
                .label(cx, ids!(lbl_close_guard_err))
                .set_visible(cx, has_err);
            if has_err {
                self.ui.label(cx, ids!(lbl_close_guard_err)).set_text(
                    cx,
                    &format!("保存失败（已保留打开的工程）：{}", self.state.last_save_error),
                );
            }
        }
        if in_hub {
            self.sync_hub(cx);
            return;
        }

        // ---- 2. Physical 3-Pane Visibility & v3.0 Dual 3D + 2D Blueprint / Floating Dial Gauge ----
        let (show_left,show_right)=self.panes();
        let show_tco_dock =
            self.state.top_stage == TopStage::Allocate && !self.state.fullscreen;
        let in_ship = self.state.top_stage == TopStage::Ship;
        let printing = in_ship && self.state.virtual_layer().is_some();
        let show_iso_panel = in_ship && !self.state.fullscreen && !printing;
        let show_3d_vp = !in_ship || printing || self.state.ship_view_mode == ShipViewMode::Dual3D2D || self.state.fullscreen;
        let show_dial = self.state.top_stage == TopStage::Adapt
            && self.state.adapt_sub_tab == AdaptSubTab::WallSizing
            && self.state.wall_checked() && self.state.wall_picking().is_none()
            && self.state.wall_sizing.active_option().is_some_and(|o|o.modeled.is_some())
            && !self.state.fullscreen;

        self.ui
            .view(cx, ids!(left_workbench))
            .set_visible(cx, show_left);
        self.ui
            .widget(cx, ids!(ai_dock_splitter))
            .set_visible(cx, show_right);
        self.ui.view(cx, ids!(ai_dock)).set_visible(cx, show_right);
        self.ui
            .view(cx, ids!(allocate_tco_dock))
            .set_visible(cx, show_tco_dock);
        self.ui
            .view(cx, ids!(viewport_wrap))
            .set_visible(cx, show_3d_vp);
        if !in_ship{
            let mut vp_wrap=self.ui.widget(cx,ids!(viewport_wrap));
            let width=Size::fill();
            script_apply_eval!(cx,vp_wrap,{width:#(width)});
        }
        self.ui
            .view(cx, ids!(iso_drawing_panel))
            .set_visible(cx, show_iso_panel);
        if show_iso_panel {
            let (i,n)=self.state.drawing_position();
            let guide=self.state.ship_view_mode==ShipViewMode::AssemblyGuide;
            let pages=self.state.guide_pages();
            let page=self.state.guide_page.min(pages-1);
            let show=self.state.ship_view_mode!=ShipViewMode::BomRfq && i>0;
            self.ui.view(cx,ids!(sheet_actions)).set_visible(cx,show);
            if show{
                let op=self.state.active_drawing.operation.as_ref();
                self.ui.widget(cx,ids!(sheet_operations)).set_visible(cx,self.state.has_operations());
                self.ui.button(cx,ids!(sheet_operations)).set_text(cx, if op.is_some(){"返回零件"}else{"装配顺序"});
                for (id,part,step) in [(ids!(sheet_prev),"‹ 上一件","‹ 上一步"),(ids!(sheet_next),"下一件 ›","下一步 ›")]{
                    self.ui.widget(cx,id).set_visible(cx,op.map_or(n>1,|p|p.total>1));
                    self.ui.button(cx,id).set_text(cx,if op.is_some(){step}else{part});
                }
                self.ui.widget(cx,ids!(sheet_pdf)).set_visible(cx,op.is_none());
                self.ui.widget(cx,ids!(sheet_turn)).set_visible(cx,guide && pages>1 && op.is_none());
                self.ui.label(cx,ids!(sheet_index)).set_text(cx,&if let Some(op)=op{
                    format!("装配顺序 {}/{} · {} 项 · {}",op.index+1,op.total,op.rows.len(),solid_domain::prefix(&op.sequence, 8))
                }else if guide{
                    format!("零件 {i}/{n} · 检查页 {}/{pages}",page+1)
                }else{format!("零件 {i}/{n}")});
                self.ui.button(cx,ids!(sheet_pdf)).set_text(cx,&self.state.drawing_action());
            }
            let mut sheet=self.state.active_drawing.clone();
            sheet.page=page;
            let dwg_w = self.ui.widget(cx, ids!(iso_drawing_view));
            if let Some(mut dwg) = dwg_w.borrow_mut::<IsoDrawingView>() {
                dwg.set_content(
                    cx,
                    self.state.ship_view_mode,
                    sheet,
                    self.state.ship_display_buckets(),
                    self.state.tco_cache.unpriced,
                    self.state.tco_cache.active_unit_tco_cny,
                    self.state.tco_cache.active_tooling_cny,
                );
            };
        }
        self.ui
            .view(cx, ids!(dial_gauge_wrap))
            .set_visible(cx, show_dial);
        if show_dial {
            let dg_w = self.ui.widget(cx, ids!(dial_gauge));
            if let Some(mut dg) = dg_w.borrow_mut::<TactileDialGauge>() {
                let ws = &self.state.wall_sizing;
                let opt = ws.active_option();
                dg.set_data(
                    cx,
                    DialGaugeData {
                        value_mm: opt.map_or(0., |o| o.deflection_mm),
                        ghost_mm: ws.orig_deflection_mm,
                        max_mm: ws.max_deflection_mm,
                        scale_max_mm: (ws.max_deflection_mm * 2.).max(ws.orig_deflection_mm*1.05).max(opt.map_or(0.,|o|o.deflection_mm*1.05)),
                        safety_factor: opt.map_or(0., |o| o.safety_factor),
                        process_tag: opt.map_or(String::new(), |o| o.process.short_tag().to_string()),
                        eliminated: opt.is_some_and(|o| o.eliminated),
                    },
                );
            };
        }
        self.ui
            .view(cx, ids!(review_strip))
            .set_visible(cx, !self.state.fullscreen);
        self.ui
            .button(cx, ids!(btn_fullscreen))
            .set_text(cx, if self.state.fullscreen { "✕ 退出" } else { "⛶ 全屏" });

        // ---- 3. Native Metal 5-Mode SolidViewport3D (first, so live SLA slice telemetry populates Frame 1!) ----
        self.sync_viewport_3d(cx);

        // ---- 4. Left Dedicated Design Workbench ----
        self.sync_left_workbench(cx);

        // ---- 5. Center Stage HUD, Docked TCO Cockpit, ReviewStrip & StatusBar ----
        self.sync_center_stage_hud(cx);
        self.sync_brief(cx);
        let inspection=self.state.inspecting();
        self.ui.view(cx,ids!(stage_tools)).set_visible(cx,inspection.is_none());
        self.ui.view(cx,ids!(inspection_bar)).set_visible(cx,inspection.is_some());
        if let Some(d)=inspection{
            self.ui.view(cx,ids!(zoom_rail)).set_visible(cx,false);
            self.ui.label(cx,ids!(inspection_name)).set_text(cx,&format!("临时检视  @{}",truncate_label(&d.part,18)));
            self.ui.button(cx,ids!(inspection_cut)).set_text(cx,if d.section{"看完整件"}else{"剖切中心"});
        }
        self.sync_surface(cx);
        if show_tco_dock {
            self.sync_allocate_tco_dock(cx);
        }
        self.sync_review_and_status(cx);

        // ---- 6. Right 100% Pure Octos Multi-Turn Chat ----
        self.sync_pure_octos_pane(cx);
        self.fit_stage(cx);
    }

    fn sync_top_bar(&self, cx: &mut Cx, in_hub: bool) {
        if let Some(g) = &self.state.graph {
            let dirty_tag = if self.state.legacy_preview(){
                if self.state.engineering_dirty{" · 旧版 ●"}else{" · 旧版预览"}
            }else if self.state.engineering_dirty { " ● 未保存" } else { "" };
            let model_txt = format!(
                "{} · {} 件{dirty_tag}",
                truncate_label(&g.assembly_name, 18),
                g.rollup.total_parts
            );
            let caption=self.state.active_project_dir.as_ref().and_then(|d|d.file_stem())
                .map(|s|format!("{}{}",truncate_label(&s.to_string_lossy(),18),dirty_tag))
                .unwrap_or(model_txt);
            self.ui.button(cx,ids!(btn_document)).set_text(cx,&format!("{caption} ▾"));

            let rollup_txt = if let Some(prog) = self.state.async_job_progress_label() {
                format!("⏳ {prog}")
            } else if self.state.exporting_in_progress {
                "● 后台按制造单元导出中…".to_string()
            } else if let FdmPreview::Running(seconds) = self.state.fdm_preview() {
                format!("● 正在切片 · {seconds} 秒")
            } else {
                match self.state.top_stage {
                    TopStage::Allocate if g.invalid_solids()>0 =>
                        format!("{} 件需修复 · 整机待估",g.invalid_solids()),
                    TopStage::Allocate => {
                        let fea_raw = self.state.fea_cache.label();
                        let fea_short = fea_raw.split(" · ").next().unwrap_or(&fea_raw);
                        format!(
                            "{}台 · ¥{} · 静载 {}",
                            self.state.batch_qty,
                            format_cny(self.state.tco_cache.active_unit_tco_cny),
                            fea_short
                        )
                    }
                    TopStage::Adapt => format!("● 3 Adapt · {}",self.state.adapt_caption()),
                    TopStage::Import | TopStage::Ship => format!(
                        "● 定型 {}/{} ({}%) · {} 单元",
                        g.rollup.committed_parts,
                        g.rollup.total_parts,
                        g.rollup.progress_pct,
                        g.rollup.unit_count
                    ),
                }
            };
            self.ui
                .button(cx, ids!(btn_rollup_pill))
                .set_text(cx, &rollup_txt);
            let ok=self.state.top_stage!=TopStage::Allocate || self.state.fea_cache.all_safe;
            let w=self.ui.widget(cx,ids!(btn_rollup_pill));
            if ok {Self::style_pill(cx,&w,vec4(0.10,0.18,0.14,1.),vec4(0.2,0.42,0.30,1.),vec4(0.48,0.91,0.65,1.));}
            else{Self::style_pill(cx,&w,vec4(0.20,0.16,0.10,1.),vec4(0.47,0.34,0.16,1.),vec4(1.,0.77,0.40,1.));}
        } else {
            self.ui.button(cx,ids!(btn_document)).set_text(cx,"工程文件 ▾");
            self.ui
                .button(cx, ids!(btn_rollup_pill))
                .set_text(cx, "● 等待载入模型");
        }

        self.ui
            .view(cx, ids!(proj_actions_wrap))
            .set_visible(cx, !in_hub && self.state.graph.is_some());

        let stage_tabs = [
            (TopStage::Import, ids!(stage_btn_import)),
            (TopStage::Allocate, ids!(stage_btn_allocate)),
            (TopStage::Adapt, ids!(stage_btn_adapt)),
            (TopStage::Ship, ids!(stage_btn_ship)),
        ];
        for (st, id) in stage_tabs {
            let w = self.ui.widget(cx, id);
            if !in_hub && self.state.top_stage == st {
                Self::style_pill(
                    cx,
                    &w,
                    vec4(0.21, 0.22, 0.27, 1.0),
                    vec4(0.36, 0.39, 0.47, 1.0),
                    vec4(0.95, 0.96, 0.98, 1.0),
                );
            } else {
                Self::style_pill(
                    cx,
                    &w,
                    vec4(0.0, 0.0, 0.0, 0.0),
                    vec4(0.0, 0.0, 0.0, 0.0),
                    vec4(0.60, 0.62, 0.68, 1.0),
                );
            }
        }

        let left_btn = self.ui.widget(cx, ids!(btn_left_toggle));
        if self.panes().0 && !in_hub {
            Self::style_pill(
                cx,
                &left_btn,
                vec4(0.15, 0.20, 0.30, 1.0),
                vec4(0.32, 0.56, 0.96, 0.9),
                vec4(0.58, 0.78, 1.0, 1.0),
            );
        } else {
            Self::style_pill(
                cx,
                &left_btn,
                vec4(0.19, 0.20, 0.24, 1.0),
                vec4(0.30, 0.32, 0.38, 1.0),
                vec4(0.76, 0.78, 0.84, 1.0),
            );
        }

        let ai_btn = self.ui.widget(cx, ids!(btn_ai_toggle));
        self.ui.button(cx, ids!(btn_ai_toggle)).set_text(
            cx,
            &format!("✦ {}", self.state.codex_bridge.active_runtime_name()),
        );
        if self.panes().1 && !in_hub {
            Self::style_pill(
                cx,
                &ai_btn,
                vec4(0.15, 0.20, 0.30, 1.0),
                vec4(0.32, 0.56, 0.96, 0.9),
                vec4(0.58, 0.78, 1.0, 1.0),
            );
        } else {
            Self::style_pill(
                cx,
                &ai_btn,
                vec4(0.19, 0.20, 0.24, 1.0),
                vec4(0.30, 0.32, 0.38, 1.0),
                vec4(0.76, 0.78, 0.84, 1.0),
            );
        }

        let deliv_top = self.ui.widget(cx, ids!(btn_deliver_top));
        if self.state.last_delivery.is_some() || self.state.top_stage == TopStage::Ship {
            Self::style_pill(
                cx,
                &deliv_top,
                vec4(0.13, 0.24, 0.18, 1.0),
                vec4(0.28, 0.60, 0.42, 1.0),
                vec4(0.45, 0.90, 0.63, 1.0),
            );
        } else {
            Self::style_pill(
                cx,
                &deliv_top,
                vec4(0.19, 0.20, 0.24, 1.0),
                vec4(0.30, 0.32, 0.38, 1.0),
                vec4(0.86, 0.88, 0.93, 1.0),
            );
        }
    }

    fn sync_hub(&self, cx: &mut Cx) {
        let has_msg = !self.state.hub_status.is_empty();
        self.ui
            .label(cx, ids!(lbl_hub_status))
            .set_visible(cx, has_msg);
        if has_msg {
            self.ui
                .label(cx, ids!(lbl_hub_status))
                .set_text(cx, &paths::diagnostic(&self.state.hub_status));
            let sw = self.ui.widget(cx, ids!(lbl_hub_status));
            let col = if self.state.hub_status_is_err {
                vec4(0.97, 0.48, 0.44, 1.0)
            } else {
                vec4(0.45, 0.90, 0.63, 1.0)
            };
            Self::style_text_color(cx, &sw, col);
        }

        self.ui.label(cx, ids!(lbl_hub_cad_count)).set_text(
            cx,
            &format!("{} 个可载入模型", self.state.discovered_cad_files.len()),
        );
        self.ui.label(cx, ids!(lbl_hub_proj_title))
            .set_text(cx, if self.layout.width < 960. { "工程" } else { "工作区已有设计工程" });
        let list = &self.state.hub_projects;
        let count = if list.query().trim().is_empty() {
            format!("{} 个设计工程", list.count())
        } else {
            format!("匹配 {} / {}", list.count(), list.all().len())
        };
        self.ui.label(cx, ids!(lbl_hub_proj_count)).set_text(cx, &count);
        self.ui.label(cx, ids!(lbl_hub_directory))
            .set_text(cx, &format!("工程目录 · {}", paths::project_location()));
        self.ui.button(cx, ids!(btn_hub_clear_search)).set_visible(cx, !list.query().is_empty());
        let empty = self.ui.label(cx, ids!(lbl_hub_empty));
        empty.set_visible(cx, list.count() == 0);
        if list.count() == 0 {
            empty.set_text(cx, if list.all().is_empty() {
                "当前目录没有工程。用「选择工程」打开其他位置的 .solidproj 文件夹。"
            } else {
                "没有匹配的工程。清除搜索可查看全部工程。"
            });
        }
        self.ui.widget(cx, ids!(hub_project_pages)).set_visible(cx, list.pages() > 1);
        if list.pages() > 1 {
            self.ui.label(cx, ids!(lbl_hub_page))
                .set_text(cx, &format!("第 {} / {} 页", list.page(), list.pages()));
            self.ui.button(cx, ids!(btn_hub_prev)).set_enabled(cx, list.page() > 1);
            self.ui.button(cx, ids!(btn_hub_next)).set_enabled(cx, list.page() < list.pages());
        }

        let cad_ids = crate::ui_dsl::hub::CAD;
        for (i, id) in cad_ids.iter().enumerate() {
            if let Some(p) = self.state.discovered_cad_files.get(i) {
                let fname = p
                    .file_name()
                    .map(|s| s.to_string_lossy().to_string())
                    .unwrap_or_default();
                let parent = p
                    .parent()
                    .and_then(|d| d.file_name())
                    .map(|s| s.to_string_lossy().to_string())
                    .unwrap_or_default();
                self.ui.button(cx, *id).set_visible(cx, true);
                self.ui
                    .button(cx, *id)
                    .set_text(cx, &format!("▸  {fname}   ({parent}/)"));
            } else {
                self.ui.button(cx, *id).set_visible(cx, false);
            }
        }

        let proj_ids = crate::ui_dsl::hub::PROJECTS;
        for (i, id) in proj_ids.iter().enumerate() {
            if let Some(pr) = list.row(i) {
                self.ui.button(cx, *id).set_visible(cx, true);
                let hint = if pr.part_count_hint > 0 {
                    format!("{} 部件 · {}", pr.part_count_hint, pr.updated_label)
                } else {
                    pr.updated_label.clone()
                };
                let duplicate = list.all().iter().any(|p|
                    p.dir_name != pr.dir_name && p.display_name == pr.display_name);
                let name = if duplicate {
                    format!("{} · {}", pr.display_name, pr.dir_name)
                } else {
                    pr.display_name.clone()
                };
                self.ui.button(cx, *id).set_text(cx, &format!("📁  {name}   ({hint})"));
            } else {
                self.ui.button(cx, *id).set_visible(cx, false);
            }
        }
    }

    fn sync_left_workbench(&mut self, cx: &mut Cx) {
        let stage = self.state.top_stage;
        self.ui
            .view(cx, ids!(wb_import))
            .set_visible(cx, stage == TopStage::Import);
        self.ui
            .view(cx, ids!(wb_allocate))
            .set_visible(cx, stage == TopStage::Allocate);
        self.ui
            .view(cx, ids!(wb_adapt))
            .set_visible(cx, stage == TopStage::Adapt);
        self.ui
            .view(cx, ids!(wb_ship))
            .set_visible(cx, stage == TopStage::Ship);
        self.ui
            .button(cx, ids!(btn_wb_lock))
            .set_visible(cx, stage == TopStage::Import);

        let wb_title = match stage {
            TopStage::Import => "设计探索台 · 装配与单元",
            TopStage::Allocate => "全局成本与工艺分配台",
            TopStage::Adapt => match self.state.adapt_sub_tab {
                AdaptSubTab::WallSizing => "3 Adapt · 壁厚刚度反算",
                AdaptSubTab::DatumLock => "3 Adapt · 基准与公差",
                AdaptSubTab::PhysicalFit => "3 Adapt · 变形后物理试装",
                AdaptSubTab::ProcessSim => match self.state.adapt_process {
                    AdaptProcess::Fdm => "3 Adapt · FDM 3D 切片",
                    AdaptProcess::Mold => match self.state.mold.sub_mode {
                        MoldSubMode::DfmMorph => "3 Adapt · 注塑改模仿真",
                        MoldSubMode::Moldflow => "3 Adapt · 充模模流分析",
                        MoldSubMode::CoolingWarpage => "3 Adapt · 冷却与翘曲分析",
                        MoldSubMode::Demold => "3 Adapt · 注塑倒模工位",
                    },
                    AdaptProcess::Cnc => if self.state.cnc.variant==CncVariant::FiveAxisOneSetup{"3 Adapt · 五轴 CNC 复核"}else{"3 Adapt · 三轴 CNC 复核"},
                    AdaptProcess::Sla => "3 Adapt · 光敏树脂 SLA",
                    AdaptProcess::Sls => "3 Adapt · SLS 尼龙烧结",
                    AdaptProcess::SheetMetal => "3 Adapt · 钣金折弯与 DXF",
                    AdaptProcess::VacuumCast => "3 Adapt · 硅胶复模试产",
                },
            },
            TopStage::Ship => "4 Ship · 制造单元交付",
        };
        self.ui.label(cx, ids!(lbl_wb_title)).set_text(cx, wb_title);

        match stage {
            TopStage::Import => self.sync_wb_import(cx),
            TopStage::Allocate => self.sync_wb_allocate(cx),
            TopStage::Adapt => self.sync_wb_adapt(cx),
            TopStage::Ship => self.sync_wb_ship(cx),
        }
    }

    fn accept_drop(&mut self,cx:&mut Cx,event:&Event)->bool{
        let items=match event{
            Event::Drag(ev)=>&ev.items,
            Event::Drop(ev)=>&ev.items,
            _=>return false,
        };
        let Some(DragItem::FilePath{path,..})=items.first() else {return false};
        let path=normalize_user_path(path);
        let graph=self.state.graph.is_some();
        if graph && (items.len()>1 || solid_ingest::references::spreadsheet(&path)){
            return self.reference_drop(cx,event);
        }
        let supported=items.len()==1 && (path.is_dir() || study::accepts(&path) ||
            path.file_name().is_some_and(|s|s=="project.json") ||
            path.extension().and_then(|s|s.to_str()).is_some_and(|s|
                matches!(s.to_ascii_lowercase().as_str(),"stl"|"urdf"|"step"|"stp"|"3mf")));
        if let Event::Drag(ev)=event{
            *ev.response.lock().unwrap_or_else(|e|e.into_inner())=if supported {DragResponse::Copy}else{DragResponse::None};
            *ev.handled.lock().unwrap_or_else(|e|e.into_inner())=true;
            return true;
        }
        if let Event::Drop(ev)=event{
            *ev.handled.lock().unwrap_or_else(|e|e.into_inner())=supported;
            if supported && study::accepts(&path){
                self.open_study(cx,path);
            }else if supported{
                self.state.request_close_or_switch(PendingCloseAction::OpenPath(path));
            }else{
                let msg=if items.len()>1 || solid_ingest::references::spreadsheet(&path){
                    "请先载入设计模型，再拖入参考装配或零件表"
                }else{"请拖入一个 URDF、STEP、STL、3MF 模型、.solidproj 工程或充模档案"};
                self.state.hub_status=msg.into();
                self.state.hub_status_is_err=true;
                self.state.status_toast=msg.into();
            }
            self.sync_ui(cx);
        }
        true
    }

    fn enter_adapt(&mut self){
        if self.state.top_stage==TopStage::Allocate
            || self.state.study_member().is_some_and(|p|p.is_purchased()) {
            self.state.adapt_assigned_part();
        }else{
            let part=self.state.selected_part_id.clone();
            self.state.enter_adapt_process(self.state.adapt_process,(!part.is_empty()).then_some(part.as_str()));
        }
    }

    fn handle_keyboard(&mut self, cx: &mut Cx, event: &Event) {
        let Event::KeyDown(ke) = event else {
            return;
        };
        if self.state.close_guard_open {
            match ke.key_code {
                KeyCode::Escape => self.state.cancel_close_guard(),
                KeyCode::KeyD if ke.modifiers.logo || ke.modifiers.control=>self.state.discard_and_proceed(),
                KeyCode::ReturnKey => { let _ = self.state.confirm_save_and_proceed(); }
                _ => return,
            }
            self.sync_ui(cx);
            return;
        }
        if ke.key_code==KeyCode::Escape && (self.surface.is_some() || self.state.inspecting().is_some()){
            if self.surface.is_some(){self.dismiss_surface(cx);}else{self.state.return_from_inspection();}
            self.sync_ui(cx);
            return;
        }
        let mut dirty = false;
        if ke.modifiers.logo || ke.modifiers.control {
            if ke.key_code == KeyCode::KeyI && ke.modifiers.shift {
                self.toggle_screen_picker(cx);
                return;
            }
            match ke.key_code {
                KeyCode::KeyN=>{self.open_documents(cx,DocumentMode::New); return;}
                KeyCode::KeyO=>{self.open_documents(cx,DocumentMode::Open); return;}
                _ if self.state.graph.is_none()=>return,
                KeyCode::KeyW=>{
                    self.state.request_close_or_switch(PendingCloseAction::CloseToHub);
                    self.sync_ui(cx);return;
                }
                KeyCode::KeyS if ke.modifiers.shift=>{self.open_documents(cx,DocumentMode::Branch);return;}
                KeyCode::KeyK if ke.modifiers.shift=>{self.open_documents(cx,DocumentMode::Snapshot);return;}
                _=>{}
            }
            if ke.key_code == KeyCode::KeyS {
                let _ = self.state.save_active_project_verified();
                dirty = true;
            } else if ke.key_code == KeyCode::KeyZ && !cx.key_focus_takes_text() {
                if ke.modifiers.shift { self.state.redo_engineering_change(); }
                else { self.state.undo_engineering_change(); }
                dirty = true;
            } else if !cx.key_focus_takes_text() {
                match ke.key_code {
                    KeyCode::Key1=>self.state.enter_import_stage(),
                    KeyCode::Key2=>self.state.enter_allocate_stage(),
                    KeyCode::Key3=>self.enter_adapt(),
                    KeyCode::Key4|KeyCode::KeyE=>self.state.enter_ship_stage(),
                    KeyCode::Slash=>self.toggle_pane(true),
                    _=>return,
                }
                dirty=true;
            }
        } else {
            if self.state.graph.is_none() || cx.key_focus_takes_text() { return; }
            match ke.key_code {
                KeyCode::KeyF => {
                    self.state.fullscreen = !self.state.fullscreen;
                    dirty = true;
                }
                KeyCode::Escape => {
                    if self.state.fullscreen {
                        self.state.fullscreen = false;
                        dirty = true;
                    } else if matches!(self.state.top_stage,TopStage::Import|TopStage::Allocate)
                            && (self.state.brief.view.level>0 || self.state.brief.busy()){
                        self.state.zoom_to(self.state.brief.view.level.saturating_sub(1),&self.state.brief.view.anchor.clone());
                        dirty=true;
                    } else if self.state.top_stage == TopStage::Adapt {
                        self.state.enter_import_stage();
                        dirty = true;
                    }
                }
                KeyCode::Space => {
                    if self.state.top_stage == TopStage::Adapt {
                        self.state.toggle_sim_play();
                        dirty = true;
                    }
                }
                KeyCode::ArrowUp
                    if self.state.top_stage == TopStage::Adapt
                        && self.state.adapt_process == AdaptProcess::Fdm =>
                {
                    let next_l = self.state.active_layer.saturating_add(1);
                    self.state.set_active_layer(next_l);
                    dirty = true;
                }
                KeyCode::ArrowDown
                    if self.state.top_stage == TopStage::Adapt
                        && self.state.adapt_process == AdaptProcess::Fdm =>
                {
                    let prev_l = self.state.active_layer.saturating_sub(1).max(1);
                    self.state.set_active_layer(prev_l);
                    dirty = true;
                }
                KeyCode::ArrowUp
                    if self.state.top_stage == TopStage::Adapt
                        && self.state.adapt_process == AdaptProcess::Sla =>
                {
                    let next_t = self.state.sla_adjacent_phase(1);
                    self.state.set_sla_layer_phase(next_t);
                    dirty = true;
                }
                KeyCode::ArrowDown
                    if self.state.top_stage == TopStage::Adapt
                        && self.state.adapt_process == AdaptProcess::Sla =>
                {
                    let prev_t = self.state.sla_adjacent_phase(-1);
                    self.state.set_sla_layer_phase(prev_t);
                    dirty = true;
                }
                _ => {}
            }
        }
        if dirty {
            self.sync_ui(cx);
        }
    }
}

impl MatchEvent for App {
    fn handle_startup(&mut self, cx: &mut Cx) {
        if let Some(file)=std::env::args().collect::<Vec<_>>().windows(2)
            .find(|args|args[0]=="--load" && study::accepts(std::path::Path::new(&args[1]))) {
            self.open_study(cx,PathBuf::from(&file[1]));
        }
        self.sync_ui(cx);
    }

    fn handle_actions(&mut self, cx: &mut Cx, actions: &Actions) {
        self.observe_actions(actions);
        if self.handle_dock_splitter_actions(cx, actions) {
            return;
        }
        if self.handle_screen_picker_actions(cx, actions) {
            return;
        }
        if self.study.open(){
            self.study_actions(cx,actions);
            return;
        }
        let mut dirty = false;

        if self.state.stl_confirmation.is_some(){
            for (id,scale) in [(ids!(btn_units_cancel),None),(ids!(btn_units_mm),Some(1.)),
                    (ids!(btn_units_m),Some(1000.)),(ids!(btn_units_in),Some(25.4)),(ids!(btn_units_cm),Some(10.))] {
                if self.ui.button(cx,id).clicked(actions) {
                    self.state.confirm_stl_units(scale);
                    self.sync_ui(cx); break;
                }
            }
            return;
        }
        if self.state.close_guard_open {
            if self.ui.button(cx, ids!(btn_guard_save_proceed)).clicked(actions) {
                let _ = self.state.confirm_save_and_proceed();
            } else if self.ui.button(cx, ids!(btn_guard_discard)).clicked(actions) {
                self.state.discard_and_proceed();
            } else if self.ui.button(cx, ids!(btn_guard_cancel)).clicked(actions) {
                self.state.cancel_close_guard();
            } else { return; }
            self.sync_ui(cx);
            return;
        }

        if self.documents.open(){
            self.document_actions(cx,actions);return;
        }
        if self.agent_setup_open {
            self.handle_agent_setup_actions(cx, actions);
            return;
        }
        if self.quote.open(){
            self.quote_actions(cx,actions);
            return;
        }
        if self.ui.button(cx,ids!(btn_quote)).clicked(actions){
            self.open_quote(cx);
            return;
        }
        if self.ui.button(cx,ids!(btn_document)).clicked(actions){
            self.open_documents(cx,if self.state.graph.is_none(){DocumentMode::Open}else{DocumentMode::Files});
            return;
        }
        if self.ui.button(cx,ids!(inspection_back)).clicked(actions){
            self.state.return_from_inspection();
            cx.set_key_focus(Area::Empty);
            self.sync_ui(cx);
            return;
        }
        if self.ui.button(cx,ids!(inspection_cut)).clicked(actions){
            if let Some(d)=&mut self.state.brief.inspection{d.section=!d.section;}
            self.sync_ui(cx);
            return;
        }
        if self.surface_action(cx,actions) || self.brief_actions(cx,actions){
            cx.set_key_focus(Area::Empty);
            self.sync_ui(cx);
            return;
        }
        dirty |= self.viewport_actions(cx, actions);
        // ---- 2. TopBar Navigation, Project Lifecycle & Unsaved Close-Guard Modal ----
        if self.ui.button(cx, ids!(btn_brand_hub)).clicked(actions) {
            self.state.request_close_or_switch(PendingCloseAction::CloseToHub);
            dirty = true;
        }
        if self.ui.button(cx, ids!(btn_proj_save)).clicked(actions) {
            if let Err(e) = self.state.save_active_project_verified() {
                self.state.push_chat(false, format!("保存失败（已保留工程）：{e}"));
            }
            dirty = true;
        }
        if self.ui.button(cx, ids!(btn_proj_undo)).clicked(actions) {
            self.state.undo_engineering_change();
            dirty = true;
        }
        if self.ui.button(cx, ids!(btn_proj_save_as)).clicked(actions) {
            self.open_documents(cx,DocumentMode::Branch);return;
        }
        if self.ui.button(cx, ids!(btn_proj_close)).clicked(actions) {
            self.state.request_close_or_switch(PendingCloseAction::CloseToHub);
            dirty = true;
        }
        if self.ui.button(cx, ids!(stage_btn_import)).clicked(actions)
            && self.state.graph.is_some()
        {
            self.state.enter_import_stage();
            dirty = true;
        }
        if self.ui.button(cx, ids!(stage_btn_allocate)).clicked(actions)
            && self.state.graph.is_some()
        {
            self.state.enter_allocate_stage();
            dirty = true;
        }
        if self.ui.button(cx, ids!(stage_btn_adapt)).clicked(actions)
            && self.state.graph.is_some()
        {
            self.enter_adapt();
            dirty = true;
        }
        if self.ui.button(cx, ids!(stage_btn_ship)).clicked(actions)
            && self.state.graph.is_some()
        {
            self.state.enter_ship_stage();
            dirty = true;
        }
        if self.ui.button(cx, ids!(btn_deliver_top)).clicked(actions)
            && self.state.graph.is_some()
        {
            self.state.enter_ship_stage();
            dirty = true;
        }
        if self.ui.button(cx, ids!(btn_rollup_pill)).clicked(actions)
            && self.state.graph.is_some()
        {
            self.state.enter_allocate_stage();
            dirty = true;
        }
        if self.ui.button(cx, ids!(btn_left_toggle)).clicked(actions) {
            self.toggle_pane(false);
            dirty = true;
        }
        if self.ui.button(cx, ids!(btn_wb_collapse)).clicked(actions) {
            self.state.left_open = false;
            self.state.save_ui_prefs_only();
            dirty = true;
        }
        if self.ui.button(cx, ids!(btn_ai_toggle)).clicked(actions) {
            self.toggle_pane(true);
            dirty = true;
        }
        if self.ui.button(cx, ids!(btn_fullscreen)).clicked(actions) {
            self.state.fullscreen = !self.state.fullscreen;
            dirty = true;
        }

        dirty |= self.hub_actions(cx, actions);
        dirty |= self.import_actions(cx, actions);
        dirty |= self.allocation_actions(cx, actions);
        // ---- 6. Left Workbench: 3 Adapt (v3.0 4 Engineering Sub-Tabs + 5 Process Stages!) ----
        if self.ui.button(cx, ids!(btn_subtab_sim)).clicked(actions) {
            self.state.enter_adapt_sub_tab(AdaptSubTab::ProcessSim);
            dirty = true;
        }
        if self.ui.button(cx, ids!(btn_subtab_wall)).clicked(actions) {
            self.state.enter_adapt_sub_tab(AdaptSubTab::WallSizing);
            dirty = true;
        }
        if self.ui.button(cx, ids!(btn_subtab_datum)).clicked(actions) {
            self.state.enter_adapt_sub_tab(AdaptSubTab::DatumLock);
            dirty = true;
        }
        if self.ui.button(cx, ids!(btn_subtab_fit)).clicked(actions) {
            self.state.enter_adapt_sub_tab(AdaptSubTab::PhysicalFit);
            dirty = true;
        }
        if self.ui.button(cx, ids!(btn_adapt_prev_part)).clicked(actions) {
            self.state.step_adapt_unit_part(-1);
            dirty = true;
        }
        if self.ui.button(cx, ids!(btn_adapt_next_part)).clicked(actions) {
            self.state.step_adapt_unit_part(1);
            dirty = true;
        }
        if self.ui.button(cx,ids!(btn_adapt_group)).clicked(actions){
            self.open_documents(cx,DocumentMode::Group);
            return;
        }
        if self.ui.button(cx,ids!(btn_adapt_unit_lock)).clicked(actions){
            self.state.toggle_active_unit_lock();
            dirty=true;
        }
        if self.ui.button(cx, ids!(btn_adapt_drill_single)).clicked(actions) {
            let pid = self.state.selected_part_id.clone();
            self.state.drill_into_single_part_from_group(&pid);
            dirty = true;
        }
        if self.ui.button(cx, ids!(btn_process_compare)).clicked(actions) {
            self.state.toggle_process_comparison();
            dirty = true;
        }
        for ((route, id, _), row) in Self::process_tabs().into_iter().zip(Self::comparison_rows()) {
            let compare = self.ui.button(cx, row).clicked(actions);
            if self.ui.button(cx, id).clicked(actions) || compare {
                if self.state.select_process_tab(route) {
                    // A comparison row keeps the table open. The regular tab
                    // opens the corresponding controls, retaining the member.
                    self.state.compare_processes = compare;
                    dirty = true;
                }
            }
        }
        for (route, id) in [
            (AdaptProcess::SheetMetal, ids!(btn_proc_sheet)),
            (AdaptProcess::VacuumCast, ids!(btn_proc_vcast)),
        ] {
            if self.ui.button(cx, id).clicked(actions) && self.state.select_process_tab(route) {
                self.state.compare_processes = false;
                dirty = true;
            }
        }
        dirty |= self.powder_actions(cx, actions);
        dirty |= self.wall_actions(cx, actions);
        dirty |= self.datum_actions(cx, actions);
        dirty |= self.fit_actions(cx, actions);
        dirty |= self.fdm_actions(cx, actions);
        dirty |= self.mold_actions(cx, actions);
        dirty |= self.cnc_actions(cx, actions);
        dirty |= self.sla_actions(cx, actions);
        dirty |= self.sheet_metal_actions(cx, actions);
        dirty |= self.vacuum_cast_actions(cx, actions);
        // 4. Ship Workbench Controls (LD-24: 6 Factory Buckets -> Live 2D Blueprint + Release Gate!)
        for (i, id) in crate::ui_dsl::ship::ROWS
        .iter()
        .enumerate()
        {
            if self.ui.button(cx, *id).clicked(actions) {
                self.state.select_ship_bucket(i);
                dirty = true;
            }
        }
        if self.ui.button(cx,ids!(sheet_prev)).clicked(actions){self.state.step_drawing(-1);dirty=true;}
        if self.ui.button(cx,ids!(sheet_next)).clicked(actions){self.state.step_drawing(1);dirty=true;}
        if self.ui.button(cx,ids!(sheet_operations)).clicked(actions){self.state.toggle_operations();dirty=true;}
        if self.ui.button(cx,ids!(sheet_turn)).clicked(actions){self.state.turn_guide();dirty=true;}
        if self.ui.button(cx,ids!(sheet_pdf)).clicked(actions){self.state.export_drawing();dirty=true;}
        if self.ui.button(cx,ids!(btn_virtual_view)).clicked(actions) {
            self.state.view_virtual_layer(true);
            dirty=true;
        }
        if self.ui.button(cx, ids!(btn_ship_view_dual)).clicked(actions) {
            self.state.set_ship_view_mode(ShipViewMode::Dual3D2D);
            dirty = true;
        }
        if self.ui.button(cx, ids!(btn_ship_view_guide)).clicked(actions) {
            self.state.set_ship_view_mode(ShipViewMode::AssemblyGuide);
            dirty = true;
        }
        if self.ui.button(cx, ids!(btn_ship_view_bom)).clicked(actions) {
            self.state.set_ship_view_mode(ShipViewMode::BomRfq);
            dirty = true;
        }
        if self.ui.button(cx, ids!(btn_ship_commit_all)).clicked(actions) {
            self.state.commit_all_parts_for_release();
            dirty = true;
        }
        if self.ui.button(cx,ids!(btn_ship_criteria)).clicked(actions) {
            self.open_documents(cx,DocumentMode::Criteria);
            return;
        }
        if self.ui.button(cx,ids!(btn_ship_robot)).clicked(actions) {
            self.open_documents(cx,DocumentMode::Handoff);
            return;
        }
        if self.ui.button(cx, ids!(btn_ship_export)).clicked(actions) {
            self.state.export_atomic_units();
            dirty = true;
        }
        if self.ui.button(cx, ids!(btn_prn_bambu)).clicked(actions) {
            self.state.set_printer_profile(PrinterProfile::BambuX1C);
            dirty = true;
        }
        if self.ui.button(cx, ids!(btn_prn_form4)).clicked(actions) {
            self.state.set_printer_profile(PrinterProfile::FormlabsForm4);
            dirty = true;
        }
        if self.ui.button(cx, ids!(btn_prn_union)).clicked(actions) {
            self.state.set_printer_profile(PrinterProfile::UnionTechSla);
            dirty = true;
        }
        for (id,op) in [(ids!(btn_virtual_run),"start"),(ids!(btn_virtual_pause),"toggle"),
                       (ids!(btn_virtual_end),"finish"),(ids!(btn_virtual_stop),"stop")] {
            if !self.ui.button(cx,id).clicked(actions){continue;}
            let result=match op {
                "start"=>self.state.start_virtual(),
                "toggle"=>{
                    let command=if self.state.printer_job.status=="paused"{"resume"}else{"pause"};
                    self.state.control_virtual(command)
                },
                _=>self.state.control_virtual(op),
            };
            if let Err(e)=result {self.state.push_receipt(e);}
            dirty=true;
        }
        if self.ui.button(cx, ids!(btn_ship_dispatch_print)).clicked(actions) {
            if let Err(e) = self.state.dispatch_to_printer_queue() {
                let message = format!("下发打印队列失败：{e}");
                self.state.push_receipt(&message);
                self.state.push_chat(false, message);
            }
            dirty = true;
        }
        // Phase 5 Ship Actions: GD&T 2D Drawing (PDF+DXF), Full-Format Interop, Factory Pack, LAN Printer Link
        for (ra, id) in [
            (1.6_f32, ids!(btn_gdt_ra16)),
            (3.2_f32, ids!(btn_gdt_ra32)),
            (6.3_f32, ids!(btn_gdt_ra63)),
        ] {
            if self.ui.button(cx, id).clicked(actions) {
                self.state.phase5.gdt_ra_um = ra;
                dirty = true;
            }
        }
        for (ax, id) in [
            ("x", ids!(btn_gdt_sec_x)),
            ("y", ids!(btn_gdt_sec_y)),
            ("z", ids!(btn_gdt_sec_z)),
        ] {
            if self.ui.button(cx, id).clicked(actions) {
                self.state.phase5.section_axis = ax.to_string();
                dirty = true;
            }
        }
        if self.ui.button(cx, ids!(btn_ship_export_gdt)).clicked(actions) {
            let pid = self.state.selected_part_id.clone();
            if let Err(e) = self.state.export_part_drawing_gdt(&pid, None, None, None, None, None) {
                self.state.push_receipt(e);
            }
            dirty = true;
        }
        for (fmt, all, id) in [
            ("glb", true, ids!(btn_exp_glb)),
            ("obj", true, ids!(btn_exp_obj)),
            ("igs", false, ids!(btn_exp_igs)),
        ] {
            if self.ui.button(cx, id).clicked(actions) {
                if let Err(e) = self.state.export_cad_format(fmt, None, all) {
                    self.state.push_receipt(e);
                }
                dirty = true;
            }
        }
        if self.ui.button(cx, ids!(btn_exp_step)).clicked(actions) {
            let pid = self.state.selected_part_id.clone();
            if let Err(e) = self.state.export_analytic_brep_step_part(&pid) {
                self.state.push_receipt(e);
            }
            dirty = true;
        }
        if self.ui.button(cx, ids!(btn_exp_factory_pack)).clicked(actions) {
            if let Err(e) = self.state.export_complete_factory_pack(None) {
                self.state.push_receipt(e);
            }
            dirty = true;
        }
        for (proto, id) in [
            (solid_geometry::printer_link::PrinterProtocol::KlipperMoonraker, ids!(btn_lan_klipper)),
            (solid_geometry::printer_link::PrinterProtocol::OctoPrint, ids!(btn_lan_octo)),
            (solid_geometry::printer_link::PrinterProtocol::BambuLan, ids!(btn_lan_bambu)),
        ] {
            if self.ui.button(cx, id).clicked(actions) {
                self.state.phase5.printer_endpoint.protocol = proto;
                self.state.phase5.printer_endpoint.port = proto.default_port();
                dirty = true;
            }
        }
        if self.ui.button(cx, ids!(btn_lan_probe)).clicked(actions) {
            let host = self.ui.text_input(cx, ids!(lan_printer_host)).text();
            let key = self.ui.text_input(cx, ids!(lan_printer_key)).text();
            let is_bambu = self.state.phase5.printer_endpoint.protocol
                == solid_geometry::printer_link::PrinterProtocol::BambuLan;
            let _ = self.state.probe_lan_printer(
                None,
                (!host.trim().is_empty()).then_some(host.as_str()),
                None,
                (!is_bambu && !key.trim().is_empty()).then_some(key.as_str()),
                (is_bambu && !key.trim().is_empty()).then_some(key.as_str()),
                None,
            );
            dirty = true;
        }
        if self.ui.button(cx, ids!(btn_lan_send)).clicked(actions) {
            let host = self.ui.text_input(cx, ids!(lan_printer_host)).text();
            let key = self.ui.text_input(cx, ids!(lan_printer_key)).text();
            let is_bambu = self.state.phase5.printer_endpoint.protocol
                == solid_geometry::printer_link::PrinterProtocol::BambuLan;
            if let Err(e) = self.state.send_to_lan_printer(
                None,
                (!host.trim().is_empty()).then_some(host.as_str()),
                None,
                (!is_bambu && !key.trim().is_empty()).then_some(key.as_str()),
                (is_bambu && !key.trim().is_empty()).then_some(key.as_str()),
                None,
                false,
            ) {
                self.state.phase5.printer_lan_status = e.clone();
                self.state.push_receipt(e);
            }
            dirty = true;
        }
        if self.ui.button(cx, ids!(btn_lan_telemetry)).clicked(actions) {
            let host = self.ui.text_input(cx, ids!(lan_printer_host)).text();
            let key = self.ui.text_input(cx, ids!(lan_printer_key)).text();
            if !host.trim().is_empty() {
                let raw = host.trim();
                if let Some((h, p_s)) = raw.rsplit_once(':') {
                    if let Ok(pt) = p_s.parse::<u16>() {
                        self.state.phase5.printer_endpoint.host = h.trim().to_string();
                        self.state.phase5.printer_endpoint.port = pt;
                    } else {
                        self.state.phase5.printer_endpoint.host = raw.to_string();
                    }
                } else {
                    self.state.phase5.printer_endpoint.host = raw.to_string();
                }
            }
            if !key.trim().is_empty() {
                self.state.phase5.printer_endpoint.api_key = key.trim().to_string();
            }
            if let Err(e) = self.state.toggle_printer_telemetry_twin() {
                self.state.phase5.printer_lan_status = e.clone();
                self.state.push_receipt(e);
            }
            dirty = true;
        }
        for (btn, act) in [
            (ids!(btn_lan_pause), "pause"),
            (ids!(btn_lan_resume), "resume"),
            (ids!(btn_lan_cancel), "cancel"),
        ] {
            if self.ui.button(cx, btn).clicked(actions) {
                if let Err(e) = self.state.control_lan_printer(act) {
                    self.state.phase5.printer_lan_status = e.clone();
                    self.state.push_receipt(e);
                }
                dirty = true;
            }
        }

        dirty |= self.canvas_actions(cx, actions);
        dirty |= self.view_actions(cx, actions);
        dirty |= self.move_actions(cx, actions);
        dirty |= self.timeline_actions(cx, actions);
        dirty |= self.review_actions(cx, actions);
        dirty |= self.chat_actions(cx, actions);
        if dirty {
            self.sync_ui(cx);
        }
    }
}

impl App {
    fn choose_model(&mut self, cx:&mut Cx, choose_project_folder:bool) {
        if self.picker_rx.is_some() {return;}
        // A hidden session cannot dismiss a system modal. Use the same
        // in-app file list and path entry as Command-O in this environment.
        if !cfg!(target_os="macos") || std::env::var_os("SOLID_NO_NATIVE_DIALOGS").is_some() {
            self.open_documents(cx,DocumentMode::Open);
            return
        }
        let (tx, rx) = mpsc::channel();
        let result = std::thread::Builder::new()
            .name("solid-studio-native-picker".into())
            .spawn(move || {
                let res = run_native_picker_blocking(choose_project_folder);
                let _ = tx.send(res);
                SignalToUI::set_ui_signal();
            });
        if let Err(error)=result {
            self.state.hub_status = format!("系统选择器不可用 · {error} · 请粘贴路径");
            self.state.hub_status_is_err = true;
            return
        }
        self.picker_rx=Some(rx);
        self.state.hub_status=if choose_project_folder {
            "请选择 .solidproj 工程目录…"
        }else{"请选择 .urdf / .stp / .step / .stl / .3mf 模型…"}.into();
        self.state.hub_status_is_err=false;
    }

    fn poll_native_picker(&mut self, cx: &mut Cx) -> bool {
        let Some(rx) = &self.picker_rx else {
            return false;
        };
        let result=match rx.try_recv(){
            Ok(r)=>r,
            Err(mpsc::TryRecvError::Empty)=>return false,
            Err(mpsc::TryRecvError::Disconnected)=>PickerResult::Error("选择器已关闭 · 请粘贴路径".into())
        };
        self.picker_rx = None;
        if self.state.screen!=ScreenMode::Hub || self.documents.open()
            || self.state.stl_confirmation.is_some() || self.state.close_guard_open {
            return false
        }
        match result {
            PickerResult::CadFile(path) => {
                let norm = normalize_user_path(&path.to_string_lossy());
                match self.state.load_cad_path(&norm) {
                    Ok(()) => {
                        self.ui.text_input(cx, ids!(hub_cad_input)).set_text(cx, "");
                    }
                    Err(e) => {
                        self.state.hub_status = format!("载入失败：{e}");
                        self.state.hub_status_is_err = true;
                    }
                }
            }
            PickerResult::ProjectDir(dir) => {
                let norm = normalize_user_path(&dir.to_string_lossy());
                if let Err(e) = self.state.open_project_dir(&norm) {
                    self.state.hub_status = format!("打开工程失败：{e}");
                    self.state.hub_status_is_err = true;
                }
            }
            PickerResult::Cancelled => {
                self.state.hub_status.clear();
                self.state.hub_status_is_err = false;
            }
            PickerResult::Error(msg) => {
                self.state.hub_status = format!("系统选择器不可用：{msg}");
                self.state.hub_status_is_err = true;
            }
        }
        true
    }
}

#[cfg(target_os = "macos")]
fn run_native_picker_blocking(choose_project_folder: bool) -> PickerResult {
    let script = if choose_project_folder {
        r#"POSIX path of (choose folder with prompt "选择 .solidproj 设计工程文件夹")"#
    } else {
        r#"POSIX path of (choose file with prompt "选择 URDF / STEP / STL / 3MF 模型文件" of type {"urdf", "stl", "stp", "step", "3mf", "URDF", "STL", "STP", "STEP", "3MF"})"#
    };
    let output = match std::process::Command::new("osascript")
        .arg("-e")
        .arg(script)
        .output()
    {
        Ok(o) => o,
        Err(e) => return PickerResult::Error(e.to_string()),
    };
    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr);
        if stderr.contains("-128") || stderr.to_ascii_lowercase().contains("cancel") {
            return PickerResult::Cancelled;
        }
        let msg = stderr.trim();
        return PickerResult::Error(if msg.is_empty() {
            "未选择路径".to_string()
        } else {
            msg.to_string()
        });
    }
    let chosen = String::from_utf8_lossy(&output.stdout).trim().to_string();
    if chosen.is_empty() {
        return PickerResult::Cancelled;
    }
    let p = PathBuf::from(chosen.trim_end_matches('/'));
    if choose_project_folder {
        PickerResult::ProjectDir(p)
    } else {
        PickerResult::CadFile(p)
    }
}

#[cfg(not(target_os = "macos"))]
fn run_native_picker_blocking(_choose_project_folder: bool) -> PickerResult {
    PickerResult::Error("当前系统不支持 Finder 选择器，请直接粘贴路径并按回车".to_string())
}

impl AppMain for App {
    fn script_mod(vm: &mut ScriptVm) -> ScriptValue {
        // Embed makepad_widgets System fonts & icons directly into the portable arm64 binary.
        paths::register_embedded_resources(vm.host.cx_mut());
        fab::theme::wear_host_sheet(vm);
        makepad_widgets::script_mod(vm);
        fab::theme::script_mod(vm);
        crate::section_track::script_mod(vm);
        crate::tco_chart::script_mod(vm);
        crate::dial_gauge::script_mod(vm);
        crate::monte_carlo_chart::script_mod(vm);
        crate::drawing_view::script_mod(vm);
        crate::viewport3d::script_mod(vm);
        crate::dock_splitter::script_mod(vm);
        crate::screen_picker::script_mod(vm);
        crate::ui_dsl::script_mod(vm);
        crate::script_mod(vm)
    }

    fn handle_event(&mut self, cx: &mut Cx, event: &Event) {
        if matches!(event,Event::Shutdown){
            self.state.octos_bridge.shutdown();
            self.state.codex_bridge.shutdown();
        }
        if matches!(event,Event::QuitRequested(_)|Event::WindowCloseRequested(_)) && !self.state.quit_confirmed{
            self.state.recompute_dirty_and_stale();
            if self.state.engineering_dirty || self.state.saving() || self.state.reviewing_prints() || self.state.close_guard_open{
                match event{
                    Event::QuitRequested(e)=>{e.handle();cx.cancel_quit();}
                    Event::WindowCloseRequested(e)=>e.accept_close.set(false),
                    _=>{}
                }
                if !self.state.close_guard_open{
                    if self.agent_setup_open{self.close_agent_setup(cx);}
                    if self.quote.open(){self.close_quote(cx);}
                    if self.study.open(){self.close_study(cx);}
                    if self.documents.open(){self.close_documents(cx);}
                    self.state.confirm_stl_units(None);
                    self.state.request_close_or_switch(PendingCloseAction::Quit);
                }
                self.sync_ui(cx);
                return;
            }
            self.state.octos_bridge.shutdown();
            self.state.codex_bridge.shutdown();
        }
        if let Event::WindowGeomChange(change)=event{
            let width=change.new_geom.inner_size.x;
            let height=change.new_geom.inner_size.y;
            if height>0. {
                self.last_window_height=height;
            }
            if width>0. && self.layout.width!=width{
                self.layout.width=width;
                self.sync_ui(cx);
            }
        }
        if let Event::Startup = event {
            self.live_timer = cx.start_interval(0.12);
            self.state
                .agent_probes
                .ensure_started(paths::resolve_codex_cwd());
        }
        if matches!(event, Event::Signal) || self.live_timer.is_event(event).is_some() {
            self.observe_controls(cx);
            let capture_dirty = self.poll_pending_codex_capture(cx);
            let bridge_dirty = self.state.poll_live_bridges();
            let tool_dirty = self.poll_codex_tool_calls(cx);
            let twin_dirty = self.poll_live_twin(cx);
            let picker_dirty = self.poll_native_picker(cx);
            let files_changed=self.poll_documents(cx) | self.poll_recovery();
            self.poll_study(cx);
            let copy_expired = self
                .copied_chat_feedback
                .is_some_and(|(_, ts)| (Cx::monotonic_now() - ts) >= 2.0);
            if copy_expired {
                self.copied_chat_feedback = None;
            }
            if capture_dirty || bridge_dirty || tool_dirty || twin_dirty || picker_dirty || files_changed || copy_expired {
                self.sync_ui(cx);
            }
        }
        if self.next_frame.is_event(event).is_some() {
            let mut keep_anim = false;
            if self.poll_native_picker(cx) {
                self.sync_ui(cx);
            }
            if matches!(
                self.state.top_stage,
                TopStage::Import | TopStage::Allocate | TopStage::Ship
            ) {
                let vp_ref = self.ui.widget(cx, ids!(viewport_3d));
                if let Some(mut vp) = vp_ref.borrow_mut::<SolidViewport3D>() {
                    keep_anim = vp.step_peel_animation(cx);
                };
            } else if self.state.top_stage == TopStage::Adapt
                && self.state.step_active_animation()
            {
                self.sync_ui(cx);
                keep_anim = self.state.is_any_sim_playing();
            }
            if self.surface.is_some(){self.position_surface(cx);}
            if self.chat_pin_frames > 0 {
                self.chat_pin_frames -= 1;
                self.ui
                    .view(cx, ids!(conversation_scroll))
                    .set_scroll_pos(cx, dvec2(0.0, 1e9));
                if self.chat_pin_frames > 0 {
                    keep_anim = true;
                }
            }
            if keep_anim {
                self.next_frame = cx.new_next_frame();
            }
        }
        if self.screen_picker_open(cx) {
            if let Event::KeyDown(k) = event {
                if k.key_code == KeyCode::Escape
                    || (k.key_code == KeyCode::KeyI
                        && k.modifiers.shift
                        && (k.modifiers.logo || k.modifiers.control))
                {
                    self.close_screen_picker(cx);
                    self.sync_ui(cx);
                }
                return;
            }
            if matches!(event, Event::KeyUp(_) | Event::TextInput(_)) {
                return;
            }
            if event.requires_visibility()
                || matches!(event, Event::MouseUp(_) | Event::Drop(_) | Event::Drag(_))
            {
                self.ui
                    .widget(cx, ids!(screen_picker_overlay))
                    .handle_event(cx, event, &mut Scope::empty());
                return;
            }
        }
        if self.state.stl_confirmation.is_some(){
            if let Event::KeyDown(k)=event{
                if k.key_code==KeyCode::Escape{
                    self.state.confirm_stl_units(None);
                    self.sync_ui(cx);
                }
                return;
            }
            if matches!(event,Event::KeyUp(_)|Event::TextInput(_)){return;}
            if event.requires_visibility() || matches!(event,Event::MouseUp(_)|Event::Drop(_)|Event::Drag(_)){
                self.ui.widget(cx,ids!(stl_units_modal)).handle_event(cx,event,&mut Scope::empty());return;
            }
        }
        if self.state.close_guard_open {
            if matches!(event, Event::KeyDown(_) | Event::KeyUp(_) | Event::TextInput(_)) {
                self.handle_keyboard(cx, event);
                return;
            }
            if event.requires_visibility() || matches!(event, Event::MouseUp(_) | Event::Drop(_) | Event::Drag(_)) {
                self.ui.widget(cx, ids!(close_guard_modal)).handle_event(cx, event, &mut Scope::empty());
                return;
            }
        }
        if self.agent_setup_open && self.agent_setup_event(cx, event) { return; }
        if self.quote.open() && self.quote_event(cx,event){return;}
        if self.study.open() && self.study_event(cx,event){return;}
        if self.documents.open() {
            if self.handle_document_event(cx,event){return;}
        }else if self.accept_drop(cx,event){return;}

        if !self.documents.open() && !self.study.open() && !self.quote.open() && !self.agent_setup_open {
            self.remember_dock(cx,event);
        }

        // Only swallow a shortcut that just opened a modal. Existing
        // modals still need Draw, Actions and timers to reach the root.
        if !self.study.open() && !self.documents.open() && !self.agent_setup_open && matches!(event,Event::KeyDown(_)){
            self.handle_keyboard(cx,event);
            if self.documents.open() || self.state.close_guard_open{return;}
        }
        self.match_event(cx, event);
        self.ui.handle_event(cx, event, &mut Scope::empty());
    }
}

fn unit_label(index:usize,name:&str)->String{
    let text=abbreviate_name(name.strip_prefix("单件 · ").unwrap_or(name));
    format!("{:02}  {text}",index+1)
}

fn abbreviate_name(name:&str)->String{
    let mut text=name.to_string();
    if text.chars().count()>12 {
        let start=text.chars().take(5).collect::<String>();
        let end=text.chars().skip(text.chars().count()-5).collect::<String>();
        text=format!("{start}…{end}");
    }
    text
}

fn truncate_label(s: &str, max_chars: usize) -> String {
    if s.chars().count() <= max_chars {
        s.to_string()
    } else {
        let head: String = s.chars().take(max_chars).collect();
        format!("{head}…")
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn zero_hardcoded_legacy_identifiers_in_all_v2_sources() {
        let files = [
            include_str!("lib.rs"),
            include_str!("main.rs"),
            include_str!("paths.rs"),
            include_str!("model.rs"),
            include_str!("cad_loader.rs"),
            include_str!("fab_beads.rs"),
            include_str!("sla_slicer.rs"),
            include_str!("octos_bridge.rs"),
            include_str!("agent_setup.rs"),
            include_str!("codex_bridge.rs"),
            include_str!("dock_splitter.rs"),
            include_str!("screen_capture.rs"),
            include_str!("screen_picker.rs"),
            include_str!("app/agent_setup_ui.rs"),
            include_str!("app/codex_screen.rs"),
            include_str!("app/codex_tools.rs"),
            include_str!("v3_engine.rs"),
            include_str!("tco_chart.rs"),
            include_str!("dial_gauge.rs"),
            include_str!("monte_carlo_chart.rs"),
            include_str!("drawing_view.rs"),
            include_str!("viewport3d.rs"),
            include_str!("state.rs"),
            include_str!("ui_dsl.rs"),
            include_str!("ui_dsl/styles.rs"),
            include_str!("ui_dsl/hub.rs"),
            include_str!("ui_dsl/intake.rs"),
            include_str!("ui_dsl/allocate.rs"),
            include_str!("ui_dsl/adapt.rs"),
            include_str!("ui_dsl/ship.rs"),
            include_str!("ui_dsl/stage.rs"),
            include_str!("ui_dsl/conversation.rs"),
            include_str!("ui_dsl/dialogs.rs"),
            include_str!("ui_dsl/quote.rs"),
            include_str!("ui_dsl/shell.rs"),
            include_str!("viewport3d/shaders.rs"),
            include_str!("viewport3d/projection.rs"),
            include_str!("viewport3d/powder.rs"),
            include_str!("viewport3d/overlay.rs"),
            include_str!("viewport3d/input.rs"),
            include_str!("model/beads.rs"),
            include_str!("model/graph.rs"),
            include_str!("model/jobs.rs"),
            include_str!("model/machining.rs"),
            include_str!("model/molding.rs"),
            include_str!("model/printing.rs"),
            include_str!("model/projects.rs"),
            include_str!("model/views.rs"),
            include_str!("app.rs"),
            include_str!("app/engineering.rs"),
            include_str!("app/quote.rs"),
            include_str!("state/quotation.rs"),
            include_str!("app/intake.rs"),
            include_str!("app/navigation_actions.rs"),
            include_str!("app/process_actions.rs"),
            include_str!("app/processes.rs"),
            include_str!("app/scene.rs"),
            include_str!("app/shipping.rs"),
            include_str!("app/stage.rs"),
            include_str!("app/stage_actions.rs"),
            include_str!("bead_view.rs"),
            include_str!("state/loading.rs"),
            include_str!("state/additive_prep.rs"),
            include_str!("state/cad_edit.rs"),
            include_str!("state/deliverables.rs"),
            include_str!("state/process_prep.rs"),
            include_str!("state/phase7.rs"),
            include_str!("state/phase8.rs"),
            include_str!("state/phase9.rs"),
            include_str!("twin_bridge.rs"),
            include_str!("state/repair.rs"),
            include_str!("state/playback.rs"),
            include_str!("state/selection.rs"),
            include_str!("state/session.rs"),
            include_str!("state/slicing.rs"),
            include_str!("state/tests.rs"),
            include_str!("viewport3d/assembly.rs"),
            include_str!("viewport3d/engineering.rs"),
            include_str!("viewport3d/machining.rs"),
            include_str!("viewport3d/molding.rs"),
            include_str!("viewport3d/primitives.rs"),
            include_str!("viewport3d/printing.rs"),
            include_str!("viewport3d/resin.rs"),
            include_str!("viewport3d/resin_geometry.rs"),
            include_str!("viewport3d/tests.rs"),
        ];
        // Build forbidden patterns dynamically so this test itself never embeds raw literals.
        let banned = [
            concat!("Ado", "ra"),
            concat!("ado", "ra"),
            concat!("SO-", "102"),
            concat!("SO", "102"),
            concat!("SO-ARM", "102"),
            concat!("1,", "666"),
            concat!("16", "66"),
            concat!("1,", "680"),
            concat!("69", "00"),
            concat!("16", "46"),
            concat!("28", "5T"),
            concat!("40", "2T"),
            concat!("28", "1T"),
            concat!("M", "02"),
            concat!("M", "01"),
            concat!("M", "04"),
            concat!("base_", "body"),
            concat!("left_upper_", "arm"),
            concat!("head_", "mount"),
            concat!("ado", "ra_real_"),
        ];
        for src in files {
            for pat in banned {
                assert!(
                    !src.contains(pat),
                    "Hard Gate 1 violated: found legacy hardcoded token `{pat}`"
                );
            }
        }
    }
}
