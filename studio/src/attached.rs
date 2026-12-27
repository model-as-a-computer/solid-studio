//! Attach supplementary evidence without switching the active document.
//! Only Apply commits a complete draft to the same design revision.
use super::*;
use solid_ingest::references::{self, Reference};
use std::collections::{BTreeSet, HashMap};

type Index = HashMap<String, Vec<String>>;
type Reply = Result<(Vec<Reference>, Index), String>;

#[derive(Default)]
pub(super) struct Comparison {
    original: String,
    assets: Vec<Reference>,
    at: usize,
    names: Index,
    meshes: Index,
    targets: Vec<Option<String>>,
    summary: String,
    pending: Option<Receiver<Reply>>,
}

impl Comparison {
    pub(super) fn begin(&mut self, s: &StudioState) {
        self.original = s.engineering_fingerprint();
        self.assets = s.brief.intent.references.clone();
        if let Some(g) = &s.graph {
            for p in &g.parts {
                for name in [&p.part_id, &p.display_name] {
                    let key = name.trim().to_lowercase();
                    if key.is_empty() {
                        continue;
                    }
                    let ids = self.names.entry(key).or_default();
                    if !ids.contains(&p.part_id) {
                        ids.push(p.part_id.clone());
                    }
                }
            }
        }
    }
    pub(super) fn active(&self) -> bool {
        !self.assets.is_empty()
    }
    pub(super) fn busy(&self) -> bool {
        self.pending.is_some()
    }
    fn selected(&self, i: Option<usize>) -> Option<&String> {
        self.targets.get(i?)?.as_ref()
    }
}

impl FileMenu {
    fn compare_references(&mut self) {
        let r = &mut self.references;
        self.entries.clear();
        self.members.clear();
        self.error.clear();
        self.page = 0;
        self.selected = None;
        r.targets.clear();
        r.at = r.at.min(r.assets.len().saturating_sub(1));
        let Some(a) = r.assets.get(r.at) else { return };
        let sheet = references::spreadsheet(&a.source);
        let mut found = 0;
        let mut concerns = 0;
        let mut mentions = 0;
        let mut duplicate = BTreeSet::new();
        let mut seen = BTreeSet::new();
        for row in &a.rows {
            let key = row.name.trim().to_lowercase();
            if !seen.insert(key.clone()) {
                duplicate.insert(key);
            }
        }
        for row in &a.rows {
            let name = row.name.trim().to_lowercase();
            let exact = row.geometry_sha256.as_ref().and_then(|sha| r.meshes.get(sha));
            let ids = exact
                .or_else(|| r.names.get(&name))
                .map(Vec::as_slice)
                .unwrap_or_default();
            let single = if let [id] = ids { Some(id.clone()) } else { None };
            let status = match ids.len() {
                0 => "未匹配".to_string(),
                1 if exact.is_some() => "同坐标网格".to_string(),
                1 if sheet => "同名".to_string(),
                1 => "仅同名".to_string(),
                n => format!("对应 {n} 件"),
            };
            let warning = if sheet && duplicate.contains(&name) {
                "同名多行"
            } else if sheet && row.quantity.is_none() {
                "数量未知"
            } else if sheet && !ids.is_empty() && row.quantity != Some(ids.len() as u32) {
                "数量不符"
            } else if !sheet && row.attention {
                "需检查"
            } else {
                ""
            };
            if single.is_some() {
                found += 1;
            }
            if row.attention {
                mentions += 1;
            }
            if !warning.is_empty() || single.is_none() {
                concerns += 1;
            }
            let qty = row.quantity.map_or_else(|| "？".to_owned(), |n| n.to_string());
            let history = if sheet && row.attention {
                " · 查看损伤备注"
            } else {
                ""
            };
            let title = if sheet {
                format!("{}  × {qty}", truncate_label(&row.name, 20))
            } else {
                truncate_label(&row.name, 21)
            };
            let material = if row.material.is_empty() {
                String::new()
            } else {
                format!(" · {}", truncate_label(&row.material, 12))
            };
            self.entries.push(Item {
                title,
                status: format!("{status}  {warning}{history}"),
                stage: TopStage::Import,
                path: PathBuf::new(),
                snapshot: None,
            });
            let target = match &single {
                Some(id) => format!("对应 {id}"),
                None if ids.is_empty() => "当前装配中未找到同名或同网格的零件".to_string(),
                None => format!("有 {} 个候选，不自动定位", ids.len()),
            };
            self.members.push(format!(
                "{} · {}{material}  /  {}\n{}",
                truncate_label(&row.origin, 28),
                truncate_label(&row.name, 24),
                truncate_label(&target, 44),
                truncate_label(&row.comment, 74)
            ));
            r.targets.push(single);
        }
        let summary = if sheet {
            format!("识别 {} 张表 · 提及损伤 {mentions} 行", a.sheets.len())
        } else {
            format!("源与依赖 {} 份 · 薄壳或开口 {mentions} 件", a.files.len())
        };
        r.summary = format!(
            "{summary} · 单一匹配 {found} · 需核对 {concerns} · 版本 {}",
            solid_domain::prefix(&a.digest, 10)
        );
    }
}

impl App {
    pub(super) fn read_references(&mut self, cx: &mut Cx, paths: Vec<PathBuf>) {
        let Some(graph) = &self.state.graph else { return };
        let targets = &mut self.documents.references;
        let index = (targets.meshes.is_empty()
            && (paths.iter().any(|p| !references::spreadsheet(p))
                || targets.assets.iter().any(|r| !references::spreadsheet(&r.source))))
        .then(|| graph.parts.clone());
        let (tx, rx) = mpsc::channel();
        targets.pending = Some(rx);
        self.documents.error.clear();
        self.ui.text_input(cx, ids!(doc_input)).set_text(cx, "");
        std::thread::spawn(move || {
            let mut rows = vec![];
            for path in paths {
                match Reference::collect(&path) {
                    Ok(reference) => rows.push(reference),
                    Err(e) => {
                        let name = path.file_name().unwrap_or_default().to_string_lossy();
                        let _ = tx.send(Err(format!("{name} · {e}")));
                        SignalToUI::set_ui_signal();
                        return;
                    }
                }
            }
            let meshes = index
                .map(|parts| crate::state::brief::geometry_index(&parts))
                .unwrap_or_default();
            let _ = tx.send(Ok((rows, meshes)));
            SignalToUI::set_ui_signal();
        });
    }

    pub(super) fn poll_references(&mut self, _cx: &mut Cx) -> bool {
        let menu = &mut self.documents;
        let Some(rx) = &menu.references.pending else {
            return false;
        };
        let reply = match rx.try_recv() {
            Ok(value) => value,
            Err(mpsc::TryRecvError::Empty) => return false,
            Err(_) => Err("读取参考资料中断".into()),
        };
        menu.references.pending = None;
        let r = &mut menu.references;
        let result = reply.and_then(|(items, meshes)| {
            let new_index = if items.is_empty() { r.at } else { r.assets.len() };
            let mut draft = r.assets.clone();
            draft.extend(items);
            references::validate_set(&draft)?;
            r.assets = draft;
            r.at = new_index;
            if !meshes.is_empty() {
                r.meshes = meshes;
            }
            Ok(())
        });
        menu.compare_references();
        let state = if let Err(error) = result {
            menu.error = truncate_label(&error, 150);
            "references-rejected"
        } else {
            "references"
        };
        if std::env::var_os("SOLID_CAPTURE_ROOT").is_some() {
            eprintln!("[studio-ready] {state}");
        }
        true
    }

    pub(in crate::app) fn reference_drop(&mut self, cx: &mut Cx, event: &Event) -> bool {
        let items = match event {
            Event::Drag(e) => &e.items,
            Event::Drop(e) => &e.items,
            _ => return false,
        };
        let paths = items
            .iter()
            .filter_map(|item| {
                if let DragItem::FilePath { path, .. } = item {
                    Some(normalize_user_path(path))
                } else {
                    None
                }
            })
            .collect::<Vec<_>>();
        let valid =
            paths.len() == items.len() && !paths.is_empty() && paths.iter().all(|p| references::supports(p));
        if let Event::Drag(e) = event {
            *e.response.lock().unwrap_or_else(|e| e.into_inner()) = if valid {
                DragResponse::Copy
            } else {
                DragResponse::None
            };
            *e.handled.lock().unwrap_or_else(|e| e.into_inner()) = true;
        }
        if let Event::Drop(e) = event {
            *e.handled.lock().unwrap_or_else(|e| e.into_inner()) = true;
            let open = self.documents.mode == Mode::References;
            if !open {
                self.open_documents(cx, Mode::References);
            }
            if self.documents.mode == Mode::References {
                if !valid {
                    self.documents.error = "支持多选 URDF、STEP / STP、3MF、XLS 和 XLSX。".into();
                } else if open && self.documents.references.busy() {
                    self.documents.error = "正在读取，请完成后再添加".into();
                } else {
                    self.read_references(cx, paths);
                }
            }
            self.sync_ui(cx);
        }
        true
    }

    pub(super) fn submit_references(&mut self, cx: &mut Cx, locate: bool) {
        let r = &self.documents.references;
        if r.busy() {
            return;
        }
        let input = self.ui.text_input(cx, ids!(doc_input)).text();
        if !input.trim().is_empty() {
            self.read_references(cx, vec![normalize_user_path(&input)]);
            self.sync_ui(cx);
            return;
        }
        let id = if locate {
            r.selected(self.documents.selected).cloned()
        } else {
            None
        };
        let result = self.state.apply_references(&r.original, &r.assets);
        if result.is_ok() {
            if let Some(id) = id {
                self.state.enter_import_stage();
                self.state.set_panel(crate::state::brief::Panel::Goals);
                self.state.select_part(&id);
                self.state.push_receipt(format!("参考定位 · {id} · 仅供比对"));
            }
        }
        self.document_result(cx, result);
    }

    pub(super) fn reference_actions(&mut self, cx: &mut Cx, actions: &Actions) -> bool {
        let r = &mut self.documents.references;
        if r.busy() {
            return true;
        }
        if self.ui.button(cx, ids!(ref_locate)).clicked(actions) {
            self.submit_references(cx, true);
            return true;
        } else if self.ui.button(cx, ids!(ref_read)).clicked(actions) {
            let path = self.ui.text_input(cx, ids!(doc_input)).text();
            if path.trim().is_empty() {
                self.documents.error = "请粘贴路径或直接拖入文件".into();
            } else {
                self.read_references(cx, vec![normalize_user_path(&path)]);
            }
            self.sync_ui(cx);
            return true;
        } else if self.ui.button(cx, ids!(ref_back)).clicked(actions) {
            r.at = r.at.saturating_sub(1);
        } else if self.ui.button(cx, ids!(ref_forward)).clicked(actions) {
            r.at += 1;
        } else if self.ui.button(cx, ids!(ref_detach)).clicked(actions) && r.at < r.assets.len() {
            r.assets.remove(r.at);
        } else {
            return false;
        }
        self.documents.compare_references();
        self.sync_ui(cx);
        true
    }

    pub(super) fn sync_references(&self, cx: &mut Cx) {
        let menu = &self.documents;
        let r = &menu.references;
        let show = menu.mode == Mode::References;
        self.ui
            .widget(cx, ids!(ref_read))
            .set_visible(cx, show && !r.busy());
        self.ui
            .widget(cx, ids!(ref_files))
            .set_visible(cx, show && r.active());
        self.ui
            .widget(cx, ids!(ref_locate))
            .set_visible(cx, show && !r.busy() && r.selected(menu.selected).is_some());
        if !show {
            return;
        }
        let Some(asset) = r.assets.get(r.at) else { return };
        let name = format!(
            "{}/{}  ·  {}",
            r.at + 1,
            r.assets.len(),
            truncate_label(&asset.label(), 27)
        );
        self.ui.label(cx, ids!(ref_name)).set_text(cx, &name);
        self.ui.label(cx, ids!(ref_summary)).set_text(cx, &r.summary);
        self.ui.widget(cx, ids!(ref_back)).set_visible(cx, r.at > 0);
        self.ui
            .widget(cx, ids!(ref_forward))
            .set_visible(cx, r.at + 1 < r.assets.len());
    }
}
