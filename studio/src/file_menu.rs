//! The title menu and keyboard shortcuts enter the same document workflow.
//! Rows retain the path and action they displayed while a scan is running.
use super::*;
use crate::document_files::Item;
#[path = "attached.rs"]
mod attached;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(super) enum Mode {
    #[default]
    Closed,
    Files,
    New,
    Open,
    Branch,
    Snapshot,
    LinkStep,
    Criteria,
    References,
    Relink,
    Migrate,
    Handoff,
    Group,
}

#[derive(Default)]
pub(super) struct FileMenu {
    mode: Mode,
    references: attached::Comparison,
    missing: Option<crate::state::migration::MissingSource>,
    stage: usize,
    page: usize,
    entries: Vec<Item>,
    scan: Option<Receiver<Vec<Item>>>,
    link: Option<crate::state::source_link::Reply>,
    simulation: Option<crate::state::simulation::Reply>,
    copied: Option<PathBuf>,
    members: Vec<String>,
    checked: std::collections::BTreeSet<String>,
    selection_only: bool,
    editing_group: Option<String>,
    unlocked: bool,
    error: String,
    selected: Option<usize>,
    focus: bool,
}

const STAGES: [TopStage; 4] = [
    TopStage::Import,
    TopStage::Allocate,
    TopStage::Adapt,
    TopStage::Ship,
];
const COUNT: usize = 5;
impl FileMenu {
    pub(super) fn open(&self) -> bool {
        self.mode != Mode::Closed
    }
    fn matching(&self) -> Vec<usize> {
        self.entries
            .iter()
            .enumerate()
            .filter(|(_, r)| self.mode != Mode::Files || r.stage == STAGES[self.stage])
            .map(|(i, _)| i)
            .collect()
    }
    fn chosen(&self) -> Option<&Item> {
        self.selected.and_then(|i| self.entries.get(i))
    }

    fn unchanged_group(&self, name: &str) -> bool {
        self.unlocked && self.editing_group.as_deref() == Some(name.trim())
    }
}

// Remote walkthroughs copy into their own session. A hidden app must
// never replace a user's pasteboard while exercising the file menu.
fn copy_document_path(cx: &mut Cx, path: &std::path::Path) -> Result<(), String> {
    copy_text(cx, &path.to_string_lossy())
}

pub(super) fn copy_text(cx: &mut Cx, value: &str) -> Result<(), String> {
    if let Some(root) = std::env::var_os("SOLID_CAPTURE_ROOT") {
        std::fs::write(
            PathBuf::from(root).join("clipboard.txt"),
            value.as_bytes(),
        )
        .map_err(|error| format!("复制失败 · {error}"))
    } else {
        cx.copy_to_clipboard(value);
        Ok(())
    }
}

impl App {
    pub(super) fn open_documents(&mut self, cx: &mut Cx, mode: Mode) {
        if self.state.saving() || self.state.step_loading_in_progress {
            self.state.push_receipt("正在保存或读取，请稍候");
            return;
        }
        let mode = if matches!(mode, Mode::Branch | Mode::Snapshot) && self.state.legacy_preview() {
            Mode::Migrate
        } else {
            mode
        };
        self.state.stop_all_playback();
        let mut menu = FileMenu {
            mode,
            focus: mode != Mode::Files,
            ..Default::default()
        };
        menu.stage = STAGES
            .iter()
            .position(|s| *s == self.state.top_stage)
            .unwrap_or(0);
        self.ui.text_input(cx, ids!(doc_input)).set_text(cx, "");
        cx.set_key_focus(Area::Empty);
        match mode {
            Mode::Relink => {
                menu.missing = self.state.pending_source.take();
                if let Some(path) = menu.missing.as_ref().and_then(|r| r.archive.as_ref()) {
                    self.ui
                        .text_input(cx, ids!(doc_input))
                        .set_text(cx, &crate::paths::document_input(path));
                }
            }
            Mode::Migrate => {
                if self.state.migration_plan().is_some_and(|p| !p.conflict) {
                    self.ui
                        .text_input(cx, ids!(doc_input))
                        .set_text(cx, &self.state.batch_qty.to_string());
                }
            }
            Mode::Criteria => {
                for (title, status, note) in self.state.criteria_rows() {
                    menu.members.push(note);
                    menu.entries.push(Item {
                        title,
                        status: truncate_label(&status, 25),
                        path: PathBuf::new(),
                        stage: TopStage::Ship,
                        snapshot: None,
                    });
                }
            }
            Mode::Group => {
                if let Some(g) = &self.state.graph {
                    menu.selection_only = !self.documents.open() && self.state.subsystem_selecting()
                        && !self.state.sub_editor.selected.is_empty();
                    menu.checked = self.state.group_seed();
                    menu.unlocked = menu.checked.len() > 1 &&
                        self.state.check_group_selection(&menu.checked, true, false).is_err();
                    if menu.selection_only {
                        if let Some(unit) = self.state.selection_unit().filter(|u| u.part_ids.len() == menu.checked.len()) {
                            menu.editing_group = Some(unit.display_name.clone());
                            menu.unlocked = !unit.locked_indivisible;
                            self.ui.text_input(cx, ids!(doc_input)).set_text(cx, &unit.display_name);
                        }
                    } else {
                        for p in &g.parts {
                            let group = g.units.iter().find(|u| u.unit_id == p.unit_id);
                            let label = group.map_or("—", |u| u.display_name.as_str());
                            let icon = if group.is_some_and(|u| u.locked_indivisible) {
                                "已锁"
                            } else {
                                ""
                            };
                            if menu.checked.first() == Some(&p.part_id) {
                                menu.page = menu.entries.len() / COUNT;
                            }
                            menu.members.push(p.part_id.clone());
                            menu.entries.push(Item {
                                title: format!(
                                    "{:02}  {}",
                                    menu.entries.len() + 1,
                                    truncate_label(&p.part_id, 23)
                                ),
                                status: format!(
                                    "{} · {} {icon}",
                                    p.assigned_process.short_tag(),
                                    truncate_label(label, 11)
                                ),
                                stage: TopStage::Allocate,
                                path: PathBuf::new(),
                                snapshot: None,
                            });
                        }
                    }
                }
            }
            Mode::Open | Mode::New => {
                if mode == Mode::Open {
                    for p in self.state.hub_projects.all() {
                        menu.entries.push(Item {
                            title: p.display_name.clone(),
                            path: p.path.clone(),
                            stage: TopStage::Import,
                            status: "工程".into(),
                            snapshot: None,
                        });
                    }
                }
                let current = self.state.graph.as_ref().map(|g| PathBuf::from(&g.source_path));
                for path in current.iter().chain(self.state.discovered_cad_files.iter()) {
                    if !menu.entries.iter().any(|e| &e.path == path) {
                        menu.entries.push(Item {
                            title: path.file_name().unwrap_or_default().to_string_lossy().into(),
                            path: path.clone(),
                            stage: TopStage::Import,
                            status: if Some(path) == current.as_ref() {
                                "当前源模型"
                            } else {
                                "模型"
                            }
                            .into(),
                            snapshot: None,
                        });
                    }
                }
            }
            Mode::Files => {
                if let Some(index) = self.state.file_index() {
                    let (tx, rx) = mpsc::channel();
                    menu.scan = Some(rx);
                    std::thread::spawn(move || {
                        let _ = tx.send(index.scan());
                        SignalToUI::set_ui_signal();
                    });
                }
            }
            _ => {}
        }
        if mode == Mode::References {
            menu.references.begin(&self.state);
        }
        self.documents = menu;
        if mode == Mode::References && self.documents.references.active() {
            self.read_references(cx, vec![]);
        }
        self.sync_ui(cx);
    }
    pub(super) fn poll_documents(&mut self, cx: &mut Cx) -> bool {
        if !self.documents.open()
            && !self.study.open()
            && !self.state.saving()
            && !self.state.close_guard_open
            && self.state.stl_confirmation.is_none()
            && !self.state.step_loading_in_progress
        {
            let prompt = if self.state.pending_source.is_some() {
                Some((Mode::Relink, "relink"))
            } else if self.state.take_migration_prompt() {
                Some((Mode::Migrate, "migration"))
            } else {
                None
            };
            if let Some((mode, kind)) = prompt {
                self.open_documents(cx, mode);
                if std::env::var_os("SOLID_CAPTURE_ROOT").is_some() {
                    eprintln!("[studio-ready] {kind}");
                }
                return true;
            }
        }
        if self.documents.focus {
            self.ui.text_input(cx, ids!(doc_input)).set_key_focus(cx);
            self.documents.focus = false;
        }
        if self.documents.mode == Mode::References {
            return self.poll_references(cx);
        }
        if let Some(rx) = &self.documents.simulation {
            let reply = match rx.try_recv() {
                Ok(result) => result,
                Err(mpsc::TryRecvError::Empty) => return false,
                Err(_) => Err("仿真副本生成中断，请重试".into()),
            };
            self.documents.simulation = None;
            let event = match reply.and_then(|p| self.state.finish_handoff(p)) {
                Ok(path) => {
                    self.ui
                        .text_input(cx, ids!(doc_input))
                        .set_text(cx, &crate::paths::document_input(&path));
                    self.documents.copied = Some(path);
                    self.documents.error.clear();
                    "simulation"
                }
                Err(e) => {
                    self.documents.error = e;
                    "simulation-rejected"
                }
            };
            if std::env::var_os("SOLID_CAPTURE_ROOT").is_some() {
                eprintln!("[studio-ready] {event}");
            }
            return true;
        }
        if let Some(rx) = &self.documents.link {
            let reply = match rx.try_recv() {
                Ok(result) => result,
                Err(mpsc::TryRecvError::Empty) => return false,
                Err(_) => Err("STEP 复核中断，请重试".into()),
            };
            self.documents.link = None;
            let state = match reply.and_then(|v| self.state.set_step_link(Some(v))) {
                Ok(()) => {
                    self.close_documents(cx);
                    "step-linked"
                }
                Err(e) => {
                    self.documents.error = e;
                    "step-unmatched"
                }
            };
            if std::env::var_os("SOLID_CAPTURE_ROOT").is_some() {
                eprintln!("[studio-ready] {state}");
            }
            return true;
        }
        if let Some(rx) = &self.documents.scan {
            match rx.try_recv() {
                Ok(list) => self.documents.entries = list,
                Err(mpsc::TryRecvError::Empty) => return false,
                Err(_) => self.documents.error = "读取文件索引失败".into(),
            }
            self.documents.scan = None;
            if std::env::var_os("SOLID_CAPTURE_ROOT").is_some() {
                eprintln!("[studio-ready] indexed");
            }
            return true;
        }
        false
    }
    pub(super) fn close_documents(&mut self, cx: &mut Cx) {
        if self.documents.mode == Mode::Migrate {
            self.state.finish_migration_prompt();
        }
        self.documents = Default::default();
        cx.set_key_focus(Area::Empty);
    }
    pub(super) fn sync_documents(&self, cx: &mut Cx) {
        let menu = &self.documents;
        self.ui
            .view(cx, ids!(document_modal))
            .set_visible(cx, menu.open());
        if !menu.open() {
            return;
        }
        let (title, caption, go) = match menu.mode {
            Mode::New => ("新建工程", "输入或选择源模型，原文件会保留。", "新建"),
            Mode::Open => (
                "打开模型或工程",
                "粘贴 .solidproj、URDF、STEP、STL、3MF 或充模档案 reconciliation_3d.json 的路径。",
                "打开",
            ),
            Mode::Group if menu.editing_group.is_some() => ("编辑制造组", "", "确认修改"),
            Mode::Group => ("制造编组", "", "确认编组"),
            Mode::Migrate=>("核对旧工程","", "迁移至新分支"),
            Mode::Relink=>("重新关联模型","", "核对并打开"),
            Mode::References=>(
                "参考装配与旧 BOM",
                "拖入一份或多份 URDF、STEP、3MF、XLS 或 XLSX。只读已存单元格，不运行公式。比对仅供参考，不替换模型或采购清单。",
                if menu.references.busy(){"解析中…"}else{"应用资料"},
            ),
            Mode::Criteria=>(
                "整机验收",
                "逐项查看约束与实测。可粘贴此源模型的 .criteria.json 路径并应用，保存后随工程保留。",
                "应用新要求",
            ),
            Mode::Handoff=>(
                "本地仿真副本",
                if menu.copied.is_some(){"已校验模型和资源。可复制下方 URDF 路径至仿真软件。"}
                else{"仅供仿真。粘贴已有目录的绝对路径，默认导出到 out/simulation。新建独立版本，不覆盖已有文件。"},
                if menu.simulation.is_some(){"正在核对…"}else if menu.copied.is_some(){"复制路径"}else{"导出副本"},
            ),
            Mode::LinkStep=>(
                "关联源 STEP",
                "粘贴路径或拖入 .stp / .step，核对当前零件的完整边界和装配坐标。关联随工程保存，几何变化后需重新核对。",
                if menu.link.is_some(){"核对中…"}else{"核对并关联"},
            ),
            Mode::Snapshot => (
                "保存快照",
                "为当前设计命名。保存后可在「02 方案与快照」中恢复。",
                "保存快照",
            ),
            Mode::Branch => (
                "另存为",
                "输入新工程名或绝对路径。留空时自动生成未使用的名称。",
                "另存为",
            ),
            Mode::Files => (
                "工程文件",
                "新建 ⌘N    打开 ⌘O    保存 ⌘S    另存 ⇧⌘S    快照 ⇧⌘K    关闭 ⌘W",
                "",
            ),
            Mode::Closed => return,
        };
        let doc = self
            .state
            .active_project_dir
            .as_ref()
            .and_then(|p| p.file_stem())
            .map(|v| v.to_string_lossy().to_string())
            .unwrap_or_else(|| "未命名".into());
        let title_suffix = if menu.mode == Mode::Group {
            if let Some(group_name) = &menu.editing_group {
                truncate_label(group_name, 24)
            } else if menu.selection_only {
                format!("已选 {} 件", menu.checked.len())
            } else {
                truncate_label(&doc, 24)
            }
        } else {
            truncate_label(&doc, 24)
        };
        self.ui
            .label(cx, ids!(doc_title))
            .set_text(cx, &format!("{title} · {title_suffix}"));
        self.sync_references(cx);
        self.ui.widget(cx, ids!(doc_group)).set_visible(
            cx,
            menu.mode == Mode::Files && self.state.graph.as_ref().is_some_and(|g| g.parts.len() > 1),
        );
        self.ui
            .widget(cx, ids!(doc_group_actions))
            .set_visible(cx, menu.mode == Mode::Group);
        let mut group_caption = None;
        if menu.mode == Mode::Group {
            let can_group = self.state.check_group_selection(&menu.checked, false, false);
            let lockable = self.state.check_group_selection(&menu.checked, true, false).is_ok();
            let can_split = !menu.selection_only && self.state.check_group_selection(&menu.checked, false, true).is_ok();
            let choosing = !menu.selection_only && (menu.checked.is_empty() || (can_split && menu.checked.len() == 1));
            let note = if menu.editing_group.is_some() {
                format!("整组共 {} 件，可修改组名或锁定方式。", menu.checked.len())
            } else if menu.selection_only {
                format!("已选 {} 件。确认后，这些零件将移入新制造组。点「返回」可调整选区。", menu.checked.len())
            } else {
                "跨页勾选至少两件，可填写组名。".to_owned()
            };
            let hint = match can_group.as_ref() {
                Err(why) => why.as_str(),
                Ok(_) if !lockable => "工艺或粉材不同，只能允许拆分。统一工艺和粉材后可锁定。",
                Ok(_) => "整体锁定后统一选工艺。已定型件需重新复核。",
            };
            group_caption = Some(format!("{note}\n{hint}"));
            self.ui.widget(cx, ids!(doc_group_lock)).set_visible(cx, lockable || choosing);
            self.ui.widget(cx, ids!(doc_group_flex)).set_visible(cx, can_group.is_ok() || choosing);
            self.ui.widget(cx, ids!(doc_group_split)).set_visible(cx, can_split);
            let name = self.ui.text_input(cx, ids!(doc_input)).text();
            self.ui.widget(cx, ids!(doc_submit)).set_visible(cx,
                can_group.is_ok() && (lockable || menu.unlocked) && !menu.unchanged_group(&name));
            Self::style_layer_toggle(cx, &self.ui.widget(cx, ids!(doc_group_lock)), !menu.unlocked);
            Self::style_layer_toggle(cx, &self.ui.widget(cx, ids!(doc_group_flex)), menu.unlocked);
        } else {
            self.ui.widget(cx, ids!(doc_submit)).set_visible(cx, true);
        }
        self.ui
            .widget(cx, ids!(doc_link))
            .set_visible(cx, menu.mode == Mode::Files && self.state.graph.is_some());
        self.ui.button(cx, ids!(doc_link)).set_text(
            cx,
            if self.state.has_step_link() {
                "STEP 关联"
            } else {
                "关联 STEP"
            },
        );
        self.ui.widget(cx, ids!(doc_unlink)).set_visible(
            cx,
            menu.mode == Mode::LinkStep && self.state.has_step_link() && menu.link.is_none(),
        );
        if menu.mode == Mode::LinkStep {
            let part = self.state.active_part().map_or("", |p| p.display_name.as_str());
            self.ui
                .label(cx, ids!(doc_title))
                .set_text(cx, &format!("{title} · {}", truncate_label(part, 26)));
        }
        self.ui.button(cx, ids!(doc_cancel)).set_text(
            cx,
            if menu.mode == Mode::Migrate && !self.state.migration_plan().is_some_and(|plan| plan.proceed) {
                "先查看 Esc"
            } else {
                "返回 Esc"
            },
        );
        self.ui.widget(cx, ids!(doc_toolbar)).set_visible(
            cx,
            !matches!(menu.mode, Mode::Migrate | Mode::Relink | Mode::References | Mode::Group),
        );
        let field = match menu.mode {
            Mode::Migrate => "确认数量 · 台",
            Mode::Relink | Mode::New => "源模型路径",
            Mode::Open => "路径",
            Mode::Group => "组名",
            Mode::Criteria => "验收文件",
            Mode::References => "资料路径",
            Mode::LinkStep => "STEP 路径",
            Mode::Handoff if menu.copied.is_some() => "输出文件",
            Mode::Handoff => "输出目录",
            Mode::Snapshot => "快照名称",
            Mode::Branch => "工程名称",
            Mode::Files | Mode::Closed => "",
        };
        self.ui.label(cx, ids!(doc_field_title)).set_text(cx, field);
        self.ui
            .label(cx, ids!(doc_field_title))
            .set_visible(cx, !field.is_empty());
        if menu.mode == Mode::Relink {
            let details = menu.missing.as_ref().map(|r| r.caption()).unwrap_or_default();
            self.ui.label(cx, ids!(doc_caption)).set_text(cx, &details);
            self.ui.label(cx, ids!(doc_title)).set_text(cx, "重新关联模型");
        } else if menu.mode == Mode::Migrate {
            let details = self
                .state
                .migration_plan()
                .map(|r| r.summary.as_str())
                .unwrap_or_default();
            self.ui.label(cx, ids!(doc_caption)).set_text(cx, details);
        } else if menu.mode == Mode::Criteria {
            self.ui
                .label(cx, ids!(doc_caption))
                .set_text(cx, &format!("{}\n{caption}", self.state.criteria_caption()));
        } else {
            self.ui.label(cx, ids!(doc_caption)).set_text(cx, group_caption.as_deref().unwrap_or(caption));
        }
        self.ui.button(cx, ids!(doc_submit)).set_text(cx, go);
        for id in [ids!(doc_save), ids!(doc_take), ids!(doc_branch), ids!(doc_close)] {
            self.ui.widget(cx, id).set_visible(cx, self.state.graph.is_some());
        }
        self.ui
            .widget(cx, ids!(doc_entry))
            .set_visible(cx, menu.mode != Mode::Files);
        self.ui.widget(cx, ids!(doc_list)).set_visible(
            cx,
            !menu.selection_only && matches!(
                menu.mode,
                Mode::New | Mode::Open | Mode::Files | Mode::Group | Mode::Criteria | Mode::References
            ),
        );
        self.ui
            .widget(cx, ids!(doc_stages))
            .set_visible(cx, menu.mode == Mode::Files);
        for (i, id) in [ids!(doc_1), ids!(doc_2), ids!(doc_3), ids!(doc_4)]
            .into_iter()
            .enumerate()
        {
            Self::style_layer_toggle(cx, &self.ui.widget(cx, id), i == menu.stage);
        }
        let matching = menu.matching();
        let start = menu.page * COUNT;
        for (row, id) in crate::ui_dsl::dialogs::FILES
        .into_iter()
        .enumerate()
        {
            let btn = self.ui.button(cx, id);
            let idx = matching.get(start + row).copied();
            btn.set_visible(cx, idx.is_some());
            if let Some(i) = idx {
                let item = &menu.entries[i];
                let mark = if menu.mode == Mode::Group {
                    if menu.checked.contains(&menu.members[i]) {
                        "☑  "
                    } else {
                        "☐  "
                    }
                } else if Some(i) == menu.selected {
                    "● "
                } else {
                    ""
                };
                btn.set_text(
                    cx,
                    &format!("{mark}{}    {}", truncate_label(&item.title, 36), item.status),
                );
            }
        }
        let count = matching.len();
        let note = if menu.mode == Mode::Group {
            format!(
                "第 {} / {} 页   ·   已选 {} / {} 件",
                menu.page + 1,
                count.div_ceil(COUNT),
                menu.checked.len(),
                count
            )
        } else if menu.scan.is_some() {
            "正在核对文件摘要…".into()
        } else if count == 0 {
            if menu.mode == Mode::Criteria {
                "未关联验收要求".into()
            } else {
                "暂无文件".into()
            }
        } else {
            format!(
                "第 {} / {} 页 · {} 项",
                menu.page + 1,
                count.div_ceil(COUNT),
                count
            )
        };
        self.ui.label(cx, ids!(doc_page)).set_text(cx, &note);
        self.ui.button(cx, ids!(doc_prev)).set_visible(cx, menu.page > 0);
        self.ui
            .button(cx, ids!(doc_next))
            .set_visible(cx, start + COUNT < count);
        let selected = menu.chosen();
        self.ui
            .widget(cx, ids!(doc_inspect))
            .set_visible(cx, selected.is_some() || menu.copied.is_some());
        self.ui
            .widget(cx, ids!(doc_actions))
            .set_visible(cx, selected.is_some() && menu.mode == Mode::Files);
        if let Some(path) = &menu.copied {
            self.ui
                .label(cx, ids!(doc_inspect))
                .set_text(cx, &crate::paths::output_location(path));
        } else if let Some(i) = menu
            .selected
            .filter(|_| matches!(menu.mode, Mode::Criteria | Mode::References))
        {
            self.ui
                .label(cx, ids!(doc_inspect))
                .set_text(cx, &menu.members[i]);
        } else if let Some(item) = selected {
            self.ui
                .label(cx, ids!(doc_inspect))
                .set_text(cx, &crate::paths::output_location(&item.path));
            self.ui.button(cx, ids!(doc_jump)).set_text(
                cx,
                if item.snapshot.is_some() {
                    "恢复至工作区（可撤销）"
                } else {
                    "进入关联阶段"
                },
            );
        }
        self.ui.label(cx, ids!(doc_problem)).set_text(cx, &crate::paths::diagnostic(&menu.error));
        self.ui
            .widget(cx, ids!(doc_problem))
            .set_visible(cx, !menu.error.is_empty());
    }

    pub(super) fn handle_document_event(&mut self, cx: &mut Cx, event: &Event) -> bool {
        if self.documents.mode == Mode::References && self.reference_drop(cx, event) {
            return true;
        }
        if matches!(self.documents.mode, Mode::LinkStep | Mode::Relink) {
            let relink = self.documents.mode == Mode::Relink;
            let items = match event {
                Event::Drag(e) => Some(&e.items),
                Event::Drop(e) => Some(&e.items),
                _ => None,
            };
            if let Some(items) = items {
                let candidate = match items.first() {
                    Some(DragItem::FilePath { path, .. }) if items.len() == 1 => {
                        Some(normalize_user_path(path))
                    }
                    _ => None,
                }
                .filter(|p| relink || crate::cad_loader::is_step_path(p));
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
                    if let Some(p) = candidate {
                        if self.documents.link.is_none() {
                            self.ui
                                .text_input(cx, ids!(doc_input))
                                .set_text(cx, &crate::paths::document_input(&p));
                            self.submit_document(cx);
                        }
                    } else {
                        self.documents.error = if relink {
                            "请一次仅选择一个模型"
                        } else {
                            "请选择一个 STEP 文件"
                        }
                        .into();
                        self.sync_ui(cx);
                    }
                }
                return true;
            }
        }
        if let Event::KeyDown(k) = event {
            if k.key_code == KeyCode::Escape {
                self.close_documents(cx);
                self.sync_ui(cx);
                return true;
            }
            if k.key_code == KeyCode::ReturnKey && self.documents.mode != Mode::Files {
                self.submit_document(cx);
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
                .widget(cx, ids!(document_modal))
                .handle_event(cx, event, &mut Scope::empty());
            return true;
        }
        false
    }

    fn document_result(&mut self, cx: &mut Cx, result: Result<(), String>) {
        match result {
            Ok(()) => self.close_documents(cx),
            Err(e) => self.documents.error = e,
        }
        self.sync_ui(cx);
    }

    fn submit_document(&mut self, cx: &mut Cx) {
        let input = self.ui.text_input(cx, ids!(doc_input)).text();
        let text = input.trim();
        let result = match self.documents.mode {
            Mode::Relink => {
                if let Some(request) = self.documents.missing.as_ref() {
                    let result = self.state.relink(request, &normalize_user_path(text));
                    self.document_result(cx, result);
                }
                return;
            }
            Mode::Migrate => self.state.migrate(text),
            Mode::References => {
                self.submit_references(cx, false);
                return;
            }
            Mode::Criteria if text.is_empty() => Err("请先输入当前源模型的验收文件路径".into()),
            Mode::Criteria => self.state.change_criteria(&normalize_user_path(text)),
            Mode::Handoff => {
                if let Some(p) = &self.documents.copied {
                    self.documents.error = match copy_document_path(cx, p) {
                        Ok(()) => "已复制 URDF 路径".into(),
                        Err(error) => error,
                    };
                } else if self.documents.simulation.is_none() {
                    match self
                        .state
                        .begin_handoff((!text.is_empty()).then(|| normalize_user_path(text)))
                    {
                        Ok(rx) => {
                            self.documents.simulation = Some(rx);
                            self.documents.error.clear();
                        }
                        Err(e) => self.documents.error = e,
                    }
                }
                self.sync_ui(cx);
                return;
            }
            Mode::Group if self.documents.unchanged_group(text) => return,
            Mode::Group => {
                let selected = &self.documents.checked;
                let result = self.state.regroup(selected, text, !self.documents.unlocked, false);
                if result.is_ok() && self.state.subsystem_selecting() {
                    self.state.sub_editor.selected = selected.clone();
                    if let Some(u) = self.state.selection_unit() {
                        let uid = u.unit_id.clone();
                        self.pick_unit(cx, &uid);
                        self.state.sub_editor.tab = crate::state::subsystems::EditorTab::Overview;
                    }
                }
                result
            }
            Mode::LinkStep => {
                if self.documents.link.is_none() {
                    match self.state.begin_step_link(normalize_user_path(text)) {
                        Ok(rx) => {
                            self.documents.link = Some(rx);
                            self.documents.error.clear();
                        }
                        Err(e) => self.documents.error = e,
                    }
                    self.sync_ui(cx);
                }
                return;
            }
            Mode::New | Mode::Open => {
                let path = normalize_user_path(text);
                let create = self.documents.mode == Mode::New;
                if !create && study::accepts(&path) {
                    self.close_documents(cx);
                    self.open_study(cx, path);
                    self.sync_ui(cx);
                    return;
                }
                if text.is_empty() || !(path.is_file() || !create && path.join("project.json").is_file()) {
                    Err("请选择已有源模型或工程目录".into())
                } else {
                    self.state.request_close_or_switch(if create {
                        PendingCloseAction::CreateFrom(path)
                    } else {
                        PendingCloseAction::OpenPath(path)
                    });
                    Ok(())
                }
            }
            Mode::Branch => self.state.save_as_named(text).map(|_| ()),
            Mode::Snapshot if text.is_empty() => Err("请填写快照名称".into()),
            Mode::Snapshot => self.state.save_snapshot(text),
            _ => return,
        };
        self.document_result(cx, result);
    }

    pub(super) fn document_actions(&mut self, cx: &mut Cx, actions: &Actions) {
        if self.ui.button(cx, ids!(doc_cancel)).clicked(actions) {
            self.close_documents(cx);
            self.sync_ui(cx);
            return;
        }
        for (id, mode) in [
            (ids!(doc_new), Mode::New),
            (ids!(doc_open), Mode::Open),
            (ids!(doc_branch), Mode::Branch),
            (ids!(doc_take), Mode::Snapshot),
            (ids!(doc_link), Mode::LinkStep),
            (ids!(doc_group), Mode::Group),
        ] {
            if self.ui.button(cx, id).clicked(actions) {
                self.open_documents(cx, mode);
                return;
            }
        }
        if self.documents.mode == Mode::References && self.reference_actions(cx, actions) {
            return;
        }
        if self.documents.mode == Mode::Group {
            if self.ui.text_input(cx, ids!(doc_input)).changed(actions).is_some() {
                self.documents.error.clear();
                self.sync_documents(cx);
            }
            if self.ui.button(cx, ids!(doc_group_split)).clicked(actions) {
                let result = self.state.regroup(&self.documents.checked, "", false, true);
                self.document_result(cx, result);
                return;
            }
            for (id, unlocked) in [(ids!(doc_group_lock), false), (ids!(doc_group_flex), true)] {
                if self.ui.button(cx, id).clicked(actions) {
                    self.documents.unlocked = unlocked;
                    self.documents.error.clear();
                    self.sync_ui(cx);
                    return;
                }
            }
        }
        if self.ui.button(cx, ids!(doc_unlink)).clicked(actions)
            && self.documents.mode == Mode::LinkStep
            && self.documents.link.is_none()
        {
            let reply = self.state.set_step_link(None);
            self.document_result(cx, reply);
            return;
        }
        if self.ui.button(cx, ids!(doc_save)).clicked(actions) {
            let result = self.state.save_active_project_verified();
            self.document_result(cx, result);
            return;
        }
        if self.ui.button(cx, ids!(doc_close)).clicked(actions) {
            self.close_documents(cx);
            self.state.request_close_or_switch(PendingCloseAction::CloseToHub);
            self.sync_ui(cx);
            return;
        }
        if self.ui.button(cx, ids!(doc_submit)).clicked(actions) {
            self.submit_document(cx);
            return;
        }
        for (i, id) in [ids!(doc_1), ids!(doc_2), ids!(doc_3), ids!(doc_4)]
            .into_iter()
            .enumerate()
        {
            if self.ui.button(cx, id).clicked(actions) {
                self.documents.stage = i;
                self.documents.page = 0;
                self.documents.selected = None;
                self.documents.error.clear();
                self.sync_ui(cx);
                return;
            }
        }
        let matching = self.documents.matching();
        let prev = self.ui.button(cx, ids!(doc_prev)).clicked(actions);
        let next = self.ui.button(cx, ids!(doc_next)).clicked(actions);
        if prev || next {
            if prev {
                self.documents.page = self.documents.page.saturating_sub(1);
            } else if (self.documents.page + 1) * COUNT < matching.len() {
                self.documents.page += 1;
            }
            self.documents.selected = None;
            self.documents.error.clear();
            self.sync_ui(cx);
            return;
        }
        for (row, id) in crate::ui_dsl::dialogs::FILES
        .into_iter()
        .enumerate()
        {
            if self.ui.button(cx, id).clicked(actions) {
                let Some(i) = matching.get(self.documents.page * COUNT + row).copied() else {
                    return;
                };
                if self.documents.mode == Mode::Group {
                    let id = &self.documents.members[i];
                    if !self.documents.checked.remove(id) {
                        self.documents.checked.insert(id.clone());
                    }
                    if self.documents.checked.len() > 1
                        && self.state.check_group_selection(&self.documents.checked, true, false).is_err()
                    {
                        self.documents.unlocked = true;
                    }
                } else {
                    self.documents.selected = Some(i);
                }
                self.documents.error.clear();
                if matches!(self.documents.mode, Mode::New | Mode::Open) {
                    let input = self.ui.text_input(cx, ids!(doc_input));
                    input.set_text(cx, &crate::paths::document_input(&self.documents.entries[i].path));
                    input.set_key_focus(cx);
                }
                self.sync_ui(cx);
                return;
            }
        }
        if let Some(item) = self.documents.chosen().cloned() {
            if self.ui.button(cx, ids!(doc_copy)).clicked(actions) {
                self.documents.error = match copy_document_path(cx, &item.path) {
                    Ok(()) => "已复制文件路径".into(),
                    Err(error) => error,
                };
                self.sync_ui(cx);
            } else if self.ui.button(cx, ids!(doc_jump)).clicked(actions) {
                let result = if let Some(name) = item.snapshot {
                    self.state.restore_snapshot(&name)
                } else {
                    match item.stage {
                        TopStage::Import => self.state.enter_import_stage(),
                        TopStage::Allocate => self.state.enter_allocate_stage(),
                        TopStage::Adapt => self.state.adapt_assigned_part(),
                        TopStage::Ship => self.state.enter_ship_stage(),
                    }
                    Ok(())
                };
                self.document_result(cx, result);
            }
        }
    }
}
