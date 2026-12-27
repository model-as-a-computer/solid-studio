//! Session history, close guards and workspace transitions.
use super::*;

/// Both painting and click routing use the same directory index. Filtering
/// never hides entries from the separate Open Project file dialog.
#[derive(Default)]
pub struct HubProjects {
    items: Vec<DiscoveredProject>,
    query: String,
    visible: Vec<usize>,
    page: usize,
}

impl HubProjects {
    const ROWS: usize = 6;

    pub(super) fn new(items: Vec<DiscoveredProject>) -> Self {
        let mut list = Self::default();
        list.replace(items);
        list
    }

    fn replace(&mut self, items: Vec<DiscoveredProject>) {
        self.items = items;
        self.filter();
    }

    pub fn all(&self) -> &[DiscoveredProject] {
        &self.items
    }

    fn filter(&mut self) {
        let pattern = self.query.trim().to_lowercase();
        self.visible = self.items.iter().enumerate().filter_map(|(i, p)| {
            (pattern.is_empty() || p.display_name.to_lowercase().contains(&pattern)
                || p.dir_name.to_lowercase().contains(&pattern)).then_some(i)
        }).collect();
        self.page = self.page.min(self.pages() - 1);
    }

    pub fn search(&mut self, text: &str) {
        self.query = text.to_owned();
        self.page = 0;
        self.filter();
    }

    pub fn query(&self) -> &str {
        &self.query
    }

    pub fn count(&self) -> usize {
        self.visible.len()
    }

    pub fn page(&self) -> usize {
        self.page + 1
    }

    pub fn pages(&self) -> usize {
        self.count().div_ceil(Self::ROWS).max(1)
    }

    pub fn advance(&mut self, forward: bool) {
        self.page = if forward {
            (self.page + 1).min(self.pages() - 1)
        } else {
            self.page.saturating_sub(1)
        };
    }

    pub fn row(&self, n: usize) -> Option<&DiscoveredProject> {
        if n >= Self::ROWS {
            return None;
        }
        self.items.get(*self.visible.get(self.page * Self::ROWS + n)?)
    }
}

impl StudioState {
    pub fn push_receipt(&mut self, text: impl Into<String>) {
        let message=text.into();
        // Replies remain visible when the conversation dock is folded.
        self.status_toast=message.clone();
        self.receipts.push(message);
        if self.receipts.len() > 2 {
            let drop_n = self.receipts.len() - 2;
            self.receipts.drain(0..drop_n);
        }
    }

    pub fn clear_chat(&mut self) {
        self.prompt_proposal=None;
        self.optimizer_result=None;
        self.cancel_optimizer_request();
        self.chat.clear();
        self.receipts.clear();
        self.push_chat(
            false,
            "已开启新对话。直接发指令即可联动左侧设计探索台与中央 3D 舞台。".to_string(),
        );
    }

    pub fn refresh_hub_discovery(&mut self) {
        self.hub_projects.replace(scan_existing_projects(&paths::projects_root()));
        self.discovered_cad_files = paths::discover_local_cad_files(8);
    }

    pub fn open_hub(&mut self) {
        self.cancel_in_flight_slice();
        self.stop_all_playback();
        self.octos_bridge.cancel_and_bump_epoch();
        self.fullscreen = false;
        self.screen = ScreenMode::Hub;
        self.refresh_hub_discovery();
    }

    /// Persist multi-turn Octos conversation strictly to `<proj>/chat_history.json`
    /// (NEVER modifies `project.json`!).
    pub fn save_chat_history_only(&self) {
        if self.legacy_preview(){return;}
        let Some(proj_dir) = &self.active_project_dir else {
            return;
        };
        if !proj_dir.is_dir() {
            return;
        }
        let now_unix = makepad_widgets::Cx::time_now().max(0.0) as u64;
        let turns: Vec<ChatTurnRecord> = self
            .chat
            .iter()
            .enumerate()
            .map(|(idx, m)| ChatTurnRecord {
                turn_id: (idx + 1) as u32,
                timestamp_unix: now_unix,
                role: if m.from_user {
                    "user".to_string()
                } else {
                    "assistant".to_string()
                },
                content: m.text.clone(),
            })
            .collect();
        let file = ChatHistoryFile {
            schema_version: "2.4".to_string(),
            turns,
        };
        let _ = file.save_to_project_dir(proj_dir);
    }

    pub(super) fn load_chat_history_from_project(&mut self, proj_dir: &Path) {
        if let Some(hist) = ChatHistoryFile::load_from_project_dir(proj_dir) {
            if !hist.turns.is_empty() {
                self.chat = hist
                    .turns
                    .into_iter()
                    .map(|t| ChatMessage {
                        from_user: t.role == "user",
                        text: t.content,
                    })
                    .collect();
                if self.chat.len() > 24 {
                    let drop_n = self.chat.len() - 24;
                    self.chat.drain(0..drop_n);
                }
            }
        }
    }

    pub fn recompute_dirty_and_stale(&mut self) {
        if self.graph.is_none() {
            self.engineering_dirty = false;
            self.delivery_stale = false;
            return;
        }
        let cur = self.engineering_fingerprint();
        self.engineering_dirty = !self.saved_fingerprint.is_empty() && cur != self.saved_fingerprint;
        self.delivery_stale =
            !self.exported_fingerprint.is_empty() && cur != self.exported_fingerprint;
    }

    pub fn push_undo_snapshot(&mut self) {
        if let Some(s) = self.snapshot() {
            self.undo_stack.push(s);
            if self.undo_stack.len() > 32 { self.undo_stack.remove(0); }
            self.redo_stack.clear();
        }
    }

    pub fn undo_engineering_change(&mut self) -> bool {
        let Some(prev) = self.undo_stack.pop() else { return false; };
        if let Some(current) = self.snapshot() { self.redo_stack.push(current); }
        if let Err(e)=self.apply_undo_snapshot(prev.clone()){
            self.undo_stack.push(prev); self.redo_stack.pop(); self.push_receipt(e); return false;
        }
        self.push_receipt("↩ 已撤销工程修改");
        true
    }

    pub fn redo_engineering_change(&mut self) -> bool {
        let Some(next) = self.redo_stack.pop() else { return false; };
        if let Some(current) = self.snapshot() { self.undo_stack.push(current); }
        if let Err(e)=self.apply_undo_snapshot(next.clone()){
            self.redo_stack.push(next); self.undo_stack.pop(); self.push_receipt(e); return false;
        }
        self.push_receipt("↪ 已重做工程修改");
        true
    }

    /// Close / switch project guard: if canonical `engineering_dirty` is true, open guard modal
    /// and store `pending_close_action` instead of losing unsaved work!
    pub fn request_close_or_switch(&mut self, action: PendingCloseAction) {
        if self.saving() { self.status_toast = "请等待保存结果".into(); return; }
        if self.reviewing_prints() { self.status_toast="正在复核打印成员，请稍后关闭".into();return; }
        self.recompute_dirty_and_stale();
        if !self.engineering_dirty {
            self.execute_pending_close_action(action);
        } else {
            self.pending_close_action = action;
            self.close_guard_open = true;
            self.last_save_error.clear();
        }
    }

    /// P1-16 #1 Save-and-Proceed failure safety:
    /// When save fails, NEVER close or switch — preserve open project, keep `engineering_dirty = true`,
    /// retain `pending_close_action` and `close_guard_open = true`, and surface visible error!
    pub fn confirm_save_and_proceed(&mut self) -> Result<(), String> {
        if self.saving() { return Err("请等待保存确认".into()); }
        if let Err(e) = self.save_request(true, None) {
            self.close_guard_open = true;
            self.save_error(e.clone());
            return Err(e);
        }
        Ok(())
    }

    pub fn discard_and_proceed(&mut self) {
        if self.saving() { return; }
        let act = std::mem::take(&mut self.pending_close_action);
        self.close_guard_open = false;
        self.last_save_error.clear();
        self.execute_pending_close_action(act);
    }

    pub fn cancel_close_guard(&mut self) {
        if self.saving() { return; }
        self.close_guard_open = false;
        self.pending_close_action = PendingCloseAction::None;
        self.last_save_error.clear();
    }

    pub(super) fn execute_pending_close_action(&mut self, action: PendingCloseAction) {
        match action {
            PendingCloseAction::None => {}
            PendingCloseAction::CloseToHub => self.close_active_project(),
            PendingCloseAction::Quit => self.quit_confirmed=true,
            PendingCloseAction::CreateFrom(path)=>{
                if let Err(e)=self.create_new_project_from_source(Some(&path)){
                    self.hub_status=format!("创建失败 · {}",launch::input_error(&path,&e));
                    self.hub_status_is_err=true;
                    self.status_toast=self.hub_status.clone();
                    self.push_receipt(self.status_toast.clone());
                }
            }
            PendingCloseAction::OpenPath(path) => {
                if let Err(e)=self.load_cad_path(&path){
                    self.hub_status=format!("无法打开 · {}",launch::input_error(&path,&e));
                    self.hub_status_is_err=true;
                    self.status_toast=self.hub_status.clone();
                    self.push_receipt(self.status_toast.clone());
                }
            }
            PendingCloseAction::SwitchProject(dir) => {
                if let Err(e) = self.open_project_dir(&dir) {
                    self.hub_status = format!("切换工程失败：{e}");
                    self.hub_status_is_err = true;
                }
            }
        }
    }

    /// Flush `studio_ui.json` + `chat_history.json` (NEVER `project.json`), cleanly close project & return to Hub.
    pub fn close_active_project(&mut self) {
        self.save_ui_prefs_only();
        self.save_chat_history_only();
        let closed_name = self
            .active_project_dir
            .as_ref()
            .and_then(|p| p.file_name())
            .map(|s| s.to_string_lossy().to_string())
            .or_else(|| self.graph.as_ref().map(|g| g.assembly_name.clone()))
            .unwrap_or_else(|| "当前工程".to_string());
        self.cancel_in_flight_slice();
        self.stop_all_playback();
        self.octos_bridge.cancel_and_bump_epoch();
        self.active_project_dir = None;
        self.pending_source=None;
        self.step_rx = None;
        self.step_loading_in_progress = false;
        self.creating_after_step = None;
        self.stl_confirmation=None;
        self.deferred_cli=None;
        self.dfm_export_rx = None;
        self.delivery = delivery::Delivery::default();
        self.printer_dispatch_ack = "待下发".into();
        self.printer_job = PrinterJobState::default();
        self.exporting_in_progress = false;
        self.chat.clear();
        self.receipts.clear();
        self.batch_qty = 200;
        self.workspace = workspace::Workspace::default();
        self.engineering=engineering::Engineering::default();
        self.graph = None;
        self.clear_fdm_preview();
        self.optimizer_result = None;
        self.last_delivery = None;
        self.printer_job = PrinterJobState::default();
        self.saved_fingerprint.clear();
        self.exported_fingerprint.clear();
        self.engineering_dirty = false;
        self.delivery_stale = false;
        self.close_guard_open = false;
        self.pending_close_action = PendingCloseAction::None;
        self.undo_stack.clear();
        self.redo_stack.clear();
        self.fullscreen = false;
        self.screen = ScreenMode::Hub;
        self.refresh_hub_discovery();
        self.hub_status = format!("✓ 已保存视图与对话并关闭「{closed_name}」");
        self.hub_status_is_err = false;
    }
}

#[cfg(test)]
mod hub_tests {
    use super::*;

    fn records(count: usize) -> Vec<DiscoveredProject> {
        (0..count).map(|i| {
            let dir_name = format!("Batch_{i:02}.solidproj");
            DiscoveredProject {
                path: PathBuf::from(&dir_name),
                dir_name,
                display_name: format!("齿轮 {}", i % 10),
                assembly_source: None,
                part_count_hint: 0,
                updated_label: String::new(),
            }
        }).collect()
    }

    #[test]
    fn project_pages_cover_the_last_partial_page_and_clamp_after_refresh() {
        let mut list = HubProjects::new(records(55));
        assert_eq!(list.pages(), 10);
        list.advance(false);
        let mut visited = Vec::new();
        for page in 1..=10 {
            assert_eq!(list.page(), page);
            for slot in 0..6 {
                if let Some(project) = list.row(slot) {
                    visited.push(project.path.clone());
                }
            }
            assert!(list.row(6).is_none());
            list.advance(true);
        }
        assert_eq!(visited, list.all().iter().map(|p| p.path.clone()).collect::<Vec<_>>());
        assert_eq!(list.page(), 10);
        list.replace(records(7));
        assert_eq!(list.page(), 2);
        assert_eq!(list.row(0).unwrap().dir_name, "Batch_06.solidproj");
        assert!(list.row(1).is_none());
        list.replace(Vec::new());
        assert_eq!(list.page(), 1);
        assert!(list.row(0).is_none());
    }

    #[test]
    fn project_filter_preserves_duplicate_titles_and_targets_the_named_folder() {
        let mut list = HubProjects::new(records(55));
        list.advance(true);
        list.search(" 齿轮 2 ");
        assert_eq!(list.count(), 6);
        assert_eq!(list.page(), 1);
        assert_eq!(list.row(5).unwrap().dir_name, "Batch_52.solidproj");
        list.search("bAtCh_32.sOLiDprOj");
        assert_eq!(list.count(), 1);
        assert_eq!(list.row(0).unwrap().dir_name, "Batch_32.solidproj");
        list.replace(records(16));
        assert_eq!(list.count(), 0);
        assert!(list.row(0).is_none());
        list.search("");
        assert_eq!(list.count(), 16);
        assert_eq!(list.row(0).unwrap().dir_name, "Batch_00.solidproj");
    }
}
