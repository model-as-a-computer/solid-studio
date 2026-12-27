//! Isolated review surface for an archived flow study. No change to the
//! design graph, manufacturing inputs, engine state or release record.
use super::*;
use solid_domain::FactoryPptxReport;
use solid_moldflow::openfoam::recording::comparison::Preview;
use solid_moldflow::openfoam::recording::{Study, FILE_NAME};
use std::{path::Path, sync::Arc, time::Instant};
#[path = "study_prompt.rs"]
mod prompt;
#[path = "study_review.rs"]
mod review;
use prompt::{Question, Seek};

#[derive(Default, Clone)]
struct Sources {
    report: Option<Arc<FactoryPptxReport>>,
    preview: Option<Arc<Preview>>,
}

fn ready(name: &str) {
    if std::env::var_os("SOLID_CAPTURE_ROOT").is_some() {
        eprintln!("[studio-ready] {name}");
    }
}
fn accepted_input(path: &Path) -> bool {
    path.extension()
        .and_then(|s| s.to_str())
        .is_some_and(|s| matches!(s.to_ascii_lowercase().as_str(), "pptx" | "step" | "stp"))
}
fn caption(e: &str) -> String {
    e.chars().take(96).collect()
}

pub(super) fn accepts(path: &Path) -> bool {
    path.file_name().is_some_and(|n| n == FILE_NAME)
}

#[derive(Default)]
pub(super) struct Playback {
    loading: Option<Receiver<Result<Study, String>>>,
    error: String,
    pending: Option<Receiver<Result<(Sources, bool), String>>>,
    sources: Sources,
    local: bool,
    question: Question,
    note: String,
    study: Option<Arc<Study>>,
    candidate: usize,
    channel: usize,
    frame: usize,
    started: Option<(Instant, f64)>,
    reset: bool,
}

impl Playback {
    pub(super) fn open(&self) -> bool {
        self.loading.is_some() || self.study.is_some() || !self.error.is_empty()
    }
    fn local_preview(&self) -> Option<&Arc<Preview>> {
        if self.local {
            self.sources.preview.as_ref()
        } else {
            None
        }
    }
    fn frames(&self) -> usize {
        if self.local {
            100
        } else {
            self.study.as_ref().map_or(0, |s| s.steps(self.candidate))
        }
    }
    fn at(&self, frame: usize) -> f64 {
        if let Some(p) = self.local_preview() {
            p.solutions[self.candidate].metrics.arrival_max_s * frame.min(100) as f64 / 100.
        } else {
            self.study
                .as_ref()
                .map_or(0., |s| s.time(self.candidate, frame).0)
        }
    }
    fn toggle(&mut self) {
        if self.started.take().is_some() {
            return;
        }
        if self.study.is_none() {
            return;
        }
        if self.frame >= self.frames() {
            self.frame = 0;
        }
        let offset = self.at(self.frame);
        self.started = Some((Instant::now(), offset));
    }
    fn step(&mut self, delta: isize) {
        if self.study.is_none() {
            return;
        }
        self.started = None;
        self.frame = self.frame.saturating_add_signed(delta).min(self.frames());
    }
}

fn frame_progress(seconds: f64, total: f64, last: bool) -> f32 {
    if !seconds.is_finite() || !total.is_finite() || total <= 0. { return 0.; }
    if last { 1. } else { (seconds/total).clamp(0.,1.) as f32 }
}

#[test]
fn playback_progress_remains_finite_for_empty_or_invalid_timelines() {
    assert_eq!(frame_progress(0.,0.,false),0.);
    assert_eq!(frame_progress(f64::NAN,1.,true),0.);
    assert_eq!(frame_progress(1.,2.,false),0.5);
    assert_eq!(frame_progress(1.,2.,true),1.);
}

fn metric(value: Option<f64>, unit: &str) -> String {
    value.map_or_else(|| "无记录".to_owned(), |v| format!("{v:.2} {unit}"))
}

impl App {
    pub(super) fn open_study(&mut self, cx: &mut Cx, path: PathBuf) {
        self.state.stop_all_playback();
        self.ui.text_input(cx, ids!(study_query)).set_text(cx, "");
        cx.set_key_focus(Area::Empty);
        let (tx, rx) = mpsc::channel();
        self.study = Playback {
            loading: Some(rx),
            ..Default::default()
        };
        std::thread::spawn(move || {
            let _ = tx.send(Study::load(&path));
            SignalToUI::set_ui_signal();
        });
    }

    pub(super) fn close_study(&mut self, cx: &mut Cx) {
        self.study = Playback::default();
        if let Some(mut view) = self
            .ui
            .widget(cx, ids!(study_view))
            .borrow_mut::<SolidViewport3D>()
        {
            view.clear_recording();
        }
        cx.set_key_focus(Area::Empty);
        self.sync_ui(cx);
    }

    pub(super) fn poll_study(&mut self, cx: &mut Cx) {
        let p = &mut self.study;
        if let Some(rx) = &p.loading {
            let result = match rx.try_recv() {
                Ok(reply) => reply,
                Err(mpsc::TryRecvError::Empty) => return,
                Err(_) => Err("读取已中断".into()),
            };
            p.loading = None;
            let state = match result {
                Ok(data) => {
                    p.frame = data.steps(0);
                    p.study = Some(Arc::new(data));
                    "study"
                }
                Err(e) => {
                    p.error = format!("未打开档案 · {}", crate::paths::diagnostic(&e));
                    "study-rejected"
                }
            };
            self.sync_study(cx);
            ready(state);
            return;
        }
        if let Some(rx) = &p.pending {
            let result = match rx.try_recv() {
                Ok(data) => Some(data),
                Err(mpsc::TryRecvError::Empty) => None,
                Err(_) => Some(Err("关联已中断".to_owned())),
            };
            if let Some(result) = result {
                let state = match result {
                    Ok((sources, step)) => {
                        p.sources = sources;
                        p.note.clear();
                        p.started = None;
                        p.local = step || p.local;
                        p.frame = p.frames();
                        p.question = if step { Question::Gates } else { Question::Factory };
                        if step {
                            "study-step"
                        } else {
                            "study-report"
                        }
                    }
                    Err(e) => {
                        p.note = format!("未替换数据 · {}", caption(&e));
                        "study-input-rejected"
                    }
                };
                p.pending = None;
                self.sync_study(cx);
                ready(state);
                return;
            }
        }
        if let Some((start, offset)) = p.started {
            let t = offset + start.elapsed().as_secs_f64();
            let n = p.frames();
            let mut changed = false;
            while p.frame < n && p.at(p.frame + 1) <= t {
                p.frame += 1;
                changed = true;
            }
            if p.frame >= n {
                p.started = None;
            }
            if changed {
                self.sync_study(cx);
            }
        }
    }

    pub(super) fn sync_study(&mut self, cx: &mut Cx) {
        let p = &mut self.study;
        self.ui.view(cx, ids!(study_modal)).set_visible(cx, p.open());
        if !p.open() {
            return;
        }
        self.ui
            .view(cx, ids!(study_content))
            .set_visible(cx, p.study.is_some());
        let Some(data) = p.study.as_ref() else {
            self.ui.label(cx, ids!(study_title)).set_text(cx, FILE_NAME);
            self.ui.label(cx, ids!(study_status)).set_text(
                cx,
                if p.error.is_empty() {
                    "正在核对模型、场数据和采样记录…"
                } else {
                    &p.error
                },
            );
            return;
        };
        let reset = std::mem::take(&mut p.reset);
        let r = &data.report;
        let c = &r.candidates[p.candidate];
        let i = p.candidate;
        let preview = p.local_preview();
        let n = p.frames();
        let (seconds, coverage) = preview.map_or_else(|| data.time(i, p.frame), |s| s.time(i, p.frame));
        let paint = frame_progress(seconds, p.at(n), p.frame == n);
        if let Some(mut view) = self
            .ui
            .widget(cx, ids!(study_view))
            .borrow_mut::<SolidViewport3D>()
        {
            view.show_recording(cx, data, preview, i, p.channel, paint, reset);
        }
        let (status, title, choices, origin) = if let Some(model) = preview {
            let from = if model.settings_sha256.is_some() {
                "报告温度"
            } else {
                "牌号默认温度"
            };
            let disclaimer = if model.review_position(i) {
                "浇口投影超过半径，需重新定位。"
            } else {
                "浇口按最近面投影。"
            };
            (
                format!("本机表面估算 · {from} · {disclaimer} 未执行体积求解，不能用于签核。"),
                format!(
                    "M02  /  STEP 工装  /  PC-345K  /  {} 面",
                    model.tool.surface.original.len()
                ),
                "表面预演   /   估算件费",
                format!(
                    "STEP {}   ·   {} cm³   ·   单腔，全部浇口同时开启",
                    solid_domain::prefix(&model.tool.hash, 12),
                    model.tool.volume_cm3
                ),
            )
        } else {
            let status = match r.source_kind.as_str() {
                "archived_calibrated_projection" => {
                    "历史校准投影 · 颜色按到达时间回放，体积取自历史记录。未重新求解，不能用于签核。"
                }
                "native_sampled_fields" => {
                    "历史采样投影 · 显示到达时间和末态场。Cross-WLF 与 Tait 为派生量，未耦合。"
                }
                _ => "历史表面预估 · 没有体积求解或实测充满率。",
            };
            (
                status.into(),
                format!("{}  /  {}  /  {} 面", r.part_id, r.resin, r.meshbin_triangles),
                if c.timeline.is_empty() {
                    "历史表面预演"
                } else {
                    "档案   /   末帧体积填充"
                },
                format!(
                    "模型 {}    ·    场 {}    ·    左右键逐帧   空格播放",
                    solid_domain::prefix(&r.meshbin_sha256, 12),
                    solid_domain::prefix(&c.mfield_sha256, 12)
                ),
            )
        };
        self.ui.label(cx, ids!(study_status)).set_text(cx, &status);
        self.ui.label(cx, ids!(study_title)).set_text(cx, &title);
        self.ui.label(cx, ids!(study_solutions)).set_text(cx, choices);
        self.ui.label(cx, ids!(study_origin)).set_text(cx, &origin);
        self.ui.button(cx, ids!(study_source)).set_text(
            cx,
            if p.local {
                "查看档案"
            } else if p.sources.preview.is_some() {
                "查看本机预演"
            } else {
                "关联 STEP"
            },
        );
        for (j, id) in [ids!(study_g0), ids!(study_g1), ids!(study_g2), ids!(study_g3)]
            .into_iter()
            .enumerate()
        {
            let item = &r.candidates[j];
            let mark = if i == j { "▸ " } else { "" };
            let tail = if let Some(s) = preview {
                let m = &s.solutions[j].metrics;
                format!(
                    "{:.3} s    ¥{:.2}{}",
                    m.arrival_max_s,
                    m.piece_cny,
                    if s.review_position(j) { "    复核" } else { "" }
                )
            } else {
                format!(
                    "{:.2} s    {}",
                    item.fill_time_s,
                    metric(item.final_3d_fill_pct, "%")
                )
            };
            self.ui.button(cx, id).set_text(
                cx,
                &format!(
                    "{mark}{}    {} 点浇口    {tail}",
                    item.candidate_id, item.num_gates
                ),
            );
            Self::style_layer_toggle(cx, &self.ui.widget(cx, id), i == j);
        }
        for (j, id) in [ids!(study_front), ids!(study_heat), ids!(study_pressure)]
            .into_iter()
            .enumerate()
        {
            Self::style_layer_toggle(cx, &self.ui.widget(cx, id), p.channel == j);
        }
        let frame = if p.local || c.timeline.is_empty() {
            format!("预演 {}%", p.frame)
        } else if p.frame == 0 {
            "起始时刻".to_owned()
        } else {
            format!("第 {} / {n} 帧", p.frame)
        };
        let basis = if p.local { "表面覆盖" } else { "体积填充" };
        self.ui.label(cx, ids!(study_clock)).set_text(
            cx,
            &format!(
                "{}   ·   {frame}   ·   {seconds:.4} s   ·   {basis} {}",
                c.candidate_id,
                metric(coverage, "%")
            ),
        );
        self.ui
            .button(cx, ids!(study_play))
            .set_text(cx, if p.started.is_some() { "暂停" } else { "播放" });
        let field = preview.map_or(&data.fields[i], |s| &s.fields[i]);
        let [lo, hi] = field.extent[p.channel];
        let (title, unit) = [("到达时间", "s"), ("温度", "°C"), ("压力", "MPa")][p.channel];
        let extra = if p.local {
            "".into()
        } else {
            format!("    ·    未到达 {} 点", field.unfilled)
        };
        self.ui.label(cx, ids!(study_range)).set_text(
            cx,
            &format!("{title}  {lo:.3} — {hi:.3} {unit}    ·    蓝 → 红{extra}"),
        );
        let raw = if let Some(model) = preview {
            let m = &model.solutions[i].metrics;
            let f = &model.tool.registration;
            let [melt, mold, eject] = model.temperatures;
            format!("G{i}   /   估算进胶压力 {:.2} MPa\n熔体 {melt} °C   ·   模具 {mold} °C   ·   顶出 {eject} °C\n最长流路 {:.1} mm   ·   前沿最低 {:.1} °C\n双向表面偏差 P95 {:.2}   ·   最大 {:.2} mm",m.pressure_mpa,m.travel_mm,m.lowest_front_c,f.p95_mm,f.worst_mm)
        } else {
            let terminal = match c.final_3d_fill_pct {
                None => "未测量体积",
                Some(x) if x < 100. => "末帧未充满",
                _ => "末帧已充满",
            };
            let peak = c
                .raw_openfoam_peak_p_mpa
                .map_or_else(|| "无记录".to_owned(), |x| format!("{x:.4} MPa"));
            format!("G{i}   /   {terminal}\n体积网格 {} 个单元   ·   {} 步\n记录压力峰值   {peak}\n表面投影峰值   {:.3} MPa   ·   {:.1} °C",c.mesh_cells,c.timesteps,field.extent[2][1],field.extent[1][1])
        };
        self.ui.label(cx, ids!(study_raw)).set_text(cx, &raw);
        self.ui
            .label(cx, ids!(study_comparison))
            .set_text(cx, &p.comparison(data));
        self.ui
            .label(cx, ids!(study_mapping))
            .set_text(cx, &p.mapping(data));
        self.ui.label(cx, ids!(study_reply)).set_text(cx, &p.reply(data));
    }

    fn query_study(&mut self, cx: &mut Cx) {
        let input = self.ui.text_input(cx, ids!(study_query));
        let line = input.text();
        let path = normalize_user_path(&line);
        if accepted_input(&path) {
            self.study.stage_input(path);
        } else if let Err(e) = self.study.apply_request(&line) {
            self.study.note = e;
        }
        input.set_text(cx, "");
        cx.set_key_focus(Area::Empty);
        self.sync_study(cx);
    }

    pub(super) fn study_actions(&mut self, cx: &mut Cx, actions: &Actions) {
        if self.ui.button(cx, ids!(study_close)).clicked(actions) {
            self.close_study(cx);
            return;
        }
        if self.ui.button(cx, ids!(study_send)).clicked(actions) {
            self.query_study(cx);
            return;
        }
        let p = &mut self.study;
        if p.study.is_none() {
            return;
        }
        if self.ui.button(cx, ids!(study_source)).clicked(actions) {
            if p.sources.preview.is_some() {
                p.local = !p.local;
                p.started = None;
                p.frame = p.frames();
                p.note.clear();
                p.question = Question::Compare;
            } else if p.pending.is_none() {
                p.note = "拖入 M02 工装 STEP 或输入文件路径。将核对单实体、表面偏差与浇口映射。".into();
                self.ui.widget(cx, ids!(study_query)).set_key_focus(cx);
            }
            self.sync_study(cx);
            return;
        }
        for (i, id) in [ids!(study_g0), ids!(study_g1), ids!(study_g2), ids!(study_g3)]
            .into_iter()
            .enumerate()
        {
            if self.ui.button(cx, id).clicked(actions) {
                p.candidate = i;
                p.frame = p.frames();
                p.started = None;
                self.sync_study(cx);
                return;
            }
        }
        for (i, id) in [ids!(study_front), ids!(study_heat), ids!(study_pressure)]
            .into_iter()
            .enumerate()
        {
            if self.ui.button(cx, id).clicked(actions) {
                p.channel = i;
                self.sync_study(cx);
                return;
            }
        }
        if self.ui.button(cx, ids!(study_reset)).clicked(actions) {
            p.reset = true;
        } else if self.ui.button(cx, ids!(study_start)).clicked(actions) {
            p.step(isize::MIN);
        } else if self.ui.button(cx, ids!(study_prev)).clicked(actions) {
            p.step(-1);
        } else if self.ui.button(cx, ids!(study_play)).clicked(actions) {
            p.toggle();
        } else if self.ui.button(cx, ids!(study_next)).clicked(actions) {
            p.step(1);
        } else if self.ui.button(cx, ids!(study_finish)).clicked(actions) {
            p.step(isize::MAX);
        } else {
            return;
        }
        self.sync_study(cx);
    }

    pub(super) fn study_event(&mut self, cx: &mut Cx, event: &Event) -> bool {
        let items = match event {
            Event::Drag(e) => Some(&e.items),
            Event::Drop(e) => Some(&e.items),
            _ => None,
        };
        if let Some(items) = items {
            let candidate = match items.first() {
                Some(DragItem::FilePath { path, .. })
                    if items.len() == 1 && self.study.study.is_some() && self.study.pending.is_none() =>
                {
                    let p = normalize_user_path(path);
                    accepted_input(&p).then_some(p)
                }
                _ => None,
            };
            if let Event::Drag(e) = event {
                *e.response.lock().unwrap_or_else(|e| e.into_inner()) = if candidate.is_some() {
                    DragResponse::Copy
                } else {
                    DragResponse::None
                };
                *e.handled.lock().unwrap_or_else(|e| e.into_inner()) = true;
            }
            if let Event::Drop(e) = event {
                *e.handled.lock().unwrap_or_else(|e| e.into_inner()) = true;
                if let Some(path) = candidate {
                    self.study.stage_input(path)
                } else if self.study.pending.is_none() {
                    self.study.note = "请一次拖入一个 M02 STEP 或工厂 PPTX。".into()
                }
                self.sync_study(cx);
            }
            return true;
        }
        if let Event::KeyDown(k) = event {
            if k.key_code == KeyCode::Escape {
                self.close_study(cx);
                return true;
            }
            let focused = cx.has_key_focus(self.ui.widget(cx, ids!(study_query)).area());
            if focused && k.key_code == KeyCode::ReturnKey {
                self.query_study(cx);
                return true;
            }
            if !focused {
                match k.key_code {
                    KeyCode::Space => self.study.toggle(),
                    KeyCode::ArrowRight => self.study.step(1),
                    KeyCode::ArrowLeft => self.study.step(-1),
                    _ => return true,
                }
                self.sync_study(cx);
                return true;
            }
        }
        if event.requires_visibility()
            || matches!(
                event,
                Event::KeyUp(_) | Event::KeyDown(_) | Event::TextInput(_) | Event::MouseUp(_)
            )
        {
            self.ui
                .widget(cx, ids!(study_modal))
                .handle_event(cx, event, &mut Scope::empty());
            return true;
        }
        false
    }
}
