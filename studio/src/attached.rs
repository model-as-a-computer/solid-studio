//! Attach supplementary evidence without switching the active document.
//! Only Apply commits a complete draft to the same design revision.
use super::*;
use solid_ingest::references::{self, Reference};
use std::collections::{BTreeSet, HashMap, HashSet};

type Index = HashMap<String, Vec<String>>;
type Reviews = HashMap<String, Result<Vec<references::matching::PhysicalSuggestion>, String>>;
type Reply = Result<(Vec<Reference>, Index, Reviews), String>;

#[derive(Default)]
pub(super) struct Comparison {
    original: String,
    assets: Vec<Reference>,
    at: usize,
    names: references::matching::PartIndex,
    processes: HashMap<String, solid_domain::ProcessKind>,
    variants: Vec<String>,
    variant: usize,
    meshes: Index,
    urdf: bool,
    reviews: Reviews,
    targets: Vec<Option<String>>,
    summary: String,
    pending: Option<Receiver<Reply>>,
}

impl Comparison {
    pub(super) fn begin(&mut self, s: &StudioState) {
        self.original = s.engineering_fingerprint();
        self.assets = s.brief.intent.references.clone();
        if let Some(g) = &s.graph {
            self.urdf = g.source_format.eq_ignore_ascii_case("urdf");
            for p in &g.parts {
                self.names.add(&p.part_id, &p.display_name);
                self.processes
                    .insert(p.part_id.clone(), p.assigned_process.into());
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
        r.variants = a
            .rows
            .iter()
            .flat_map(|row| row.quantities.keys().cloned())
            .collect::<BTreeSet<_>>()
            .into_iter()
            .collect();
        let variant = r
            .variant
            .checked_sub(1)
            .and_then(|i| r.variants.get(i))
            .map(String::as_str);
        let mut suggestions = 0;
        let mut total = 0u64;
        let mut unknown = 0;
        let mut found = 0;
        let mut concerns = 0;
        let mut mentions = 0;
        let mut duplicate = BTreeSet::new();
        let mut seen = BTreeSet::new();
        let mut ordered: Vec<_> = a
            .rows
            .iter()
            .filter(|row| row.units(variant) != Some(0))
            .collect();
        if sheet && !r.variants.is_empty() {
            // Keep the manufacturer's source row in the detail. Bring actual
            // matches to the front without changing stored workbook order.
            ordered.sort_by_key(|row| r.names.exact(row).is_empty());
        }
        for row in &ordered {
            let key = row.name.trim().to_lowercase();
            if !seen.insert(key.clone()) {
                duplicate.insert(key);
            }
        }
        for row in ordered {
            let quantity = row.units(variant);
            if let Some(n) = quantity {
                total += u64::from(n);
            } else {
                unknown += 1;
            }
            let name = row.name.trim().to_lowercase();
            let exact = row
                .geometry_sha256
                .as_ref()
                .and_then(|sha| r.meshes.get(sha));
            let ids = exact
                .map(Vec::as_slice)
                .unwrap_or_else(|| r.names.exact(row));
            let hints = if sheet && ids.is_empty() {
                r.names.candidates(row)
            } else {
                vec![]
            };
            // Only a proven identity can enable the locate button. Keep
            // registration evidence out of the persisted attachment.
            let review = r.reviews.get(&a.digest).filter(|_| ids.is_empty());
            if !hints.is_empty() {
                suggestions += 1;
            }
            let single = if let [id] = ids {
                Some(id.clone())
            } else {
                None
            };
            let status = match ids.len() {
                0 if review.is_some() => match review.unwrap() {
                    Ok(v) if v.is_empty() => "未找到刚体配准候选".to_owned(),
                    Ok(v) => format!("几何候选 {} · 待核对", v.len()),
                    Err(_) => "未完成几何比对".into(),
                },
                0 if !hints.is_empty() => format!("部位候选 {} · 待核对", hints.len()),
                0 if !row.urdf_link.is_empty() => "连杆不存在".to_string(),
                0 => "未匹配".to_string(),
                1 if exact.is_some() => "同坐标网格".to_string(),
                1 if !row.urdf_link.is_empty() => "表内指定连杆".to_string(),
                1 if sheet => "同名或同料号".to_string(),
                1 => "仅同名".to_string(),
                n => format!("对应 {n} 件"),
            };
            let conflict = sheet
                && row.urdf_link.is_empty()
                && single
                    .as_ref()
                    .and_then(|id| r.processes.get(id))
                    .and_then(|p| row.material_review(*p))
                    .is_some();
            let warning = if conflict {
                "金属材料 · 复核 CNC"
            } else if sheet && duplicate.contains(&name) {
                "同名多行"
            } else if sheet && quantity.is_none() && variant.is_none() && !row.quantities.is_empty()
            {
                "请选配置"
            } else if sheet && quantity.is_none() {
                "数量未知"
            } else if sheet
                && row.urdf_link.is_empty()
                && !ids.is_empty()
                && quantity != Some(ids.len() as u32)
            {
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
            let qty = quantity.map_or_else(|| "？".to_owned(), |n| n.to_string());
            let history = if sheet && row.attention {
                " · 查看损伤备注"
            } else {
                ""
            };
            let title = if sheet {
                format!(
                    "{}  × {qty}",
                    truncate_label(format!("{} {}", row.name, row.description).trim(), 27)
                )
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
                None if !hints.is_empty() => format!("仅按部位推测 · {}", hints.join("、")),
                None if !row.urdf_link.is_empty() => format!("未找到连杆 {}", row.urdf_link),
                None if ids.is_empty() => "当前装配中未找到同名或同网格的零件".to_string(),
                None => format!("有 {} 个候选，不自动定位", ids.len()),
            };
            let note = if let Some(result) = review {
                match result {
                    Ok(items) if !items.is_empty() => items
                        .iter()
                        .map(|s| {
                            format!(
                                "{} 第 {} 块 · 双向 P95 {:.3}/{:.3} mm · 最大 {:.3} mm{}",
                                s.id,
                                s.component,
                                s.registration.source_p95_mm,
                                s.registration.reference_p95_mm,
                                s.registration.worst_mm,
                                if s.registration.pose_tied { " · 姿态多解" } else { "" }
                            )
                        })
                        .collect::<Vec<_>>()
                        .join("、"),
                    Ok(_) => row.comment.clone(),
                    Err(e) => e.clone(),
                }
            } else if hints.is_empty() {
                row.comment.clone()
            } else {
                format!("{}  {}", target, row.comment)
            };
            self.members.push(format!(
                "{} · {}{material}  /  {}\n{}",
                truncate_label(&row.origin, 28),
                truncate_label(&row.name, 24),
                if review.is_some() {
                    "仅供核对，未关联".to_owned()
                } else if hints.is_empty() {
                    truncate_label(&target, 44)
                } else {
                    format!("{} 个候选，未关联", hints.len())
                },
                truncate_label(&note, 155)
            ));
            r.targets.push(single);
        }
        let summary = if sheet && (!r.variants.is_empty() || suggestions > 0) {
            let qty = if unknown == 0 {
                format!("{total} 件")
            } else {
                format!("{unknown} 行用量待定")
            };
            format!(
                "{} 行 · {qty} · 部位候选 {suggestions} 行",
                self.entries.len()
            )
        } else if sheet {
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
        let Some(graph) = &self.state.graph else {
            return;
        };
        let targets = &mut self.documents.references;
        let mut review_assets = if targets.urdf && paths.is_empty() {
            targets
                .assets
                .iter()
                .filter(|a| a.single_step())
                .cloned()
                .collect::<Vec<_>>()
        } else {
            vec![]
        };
        let urdf = targets.urdf;
        let step = urdf
            && paths.iter().any(|p| {
                p.extension().and_then(|s| s.to_str()).is_some_and(|s| {
                    s.eq_ignore_ascii_case("step") || s.eq_ignore_ascii_case("stp")
                })
            });
        let index = (step
            || targets.meshes.is_empty()
                && (paths.iter().any(|p| !references::spreadsheet(p))
                    || targets
                        .assets
                        .iter()
                        .any(|r| !references::spreadsheet(&r.source))))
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
            let mut reviews = Reviews::new();
            let mut meshes = Index::new();
            if let Some(parts) = index {
                if urdf {
                    review_assets.extend(rows.iter().filter(|a| a.single_step()).cloned());
                }
                // A manufactured part can be attached to a differently named
                // link. Only BOM hints should use words in the file name.
                let regions: HashSet<_> = if review_assets.is_empty() {
                    HashSet::new()
                } else {
                    parts.iter().map(|p| p.part_id.clone()).collect()
                };
                let mut components = references::matching::ComponentIndex::default();
                meshes = crate::state::brief::geometry_index(&parts, &regions, &mut components);
                for a in &review_assets {
                    reviews.insert(a.digest.clone(), components.physical_step(a));
                }
            }
            let _ = tx.send(Ok((rows, meshes, reviews)));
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
        let result = reply.and_then(|(items, meshes, reviews)| {
            let new_index = if items.is_empty() {
                r.at
            } else {
                r.assets.len()
            };
            let mut draft = r.assets.clone();
            draft.extend(items);
            references::validate_set(&draft)?;
            r.assets = draft;
            r.reviews.extend(reviews);
            r.at = new_index;
            r.variant = 0;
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
        let valid = paths.len() == items.len()
            && !paths.is_empty()
            && paths.iter().all(|p| references::supports(p));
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
                self.state
                    .push_receipt(format!("参考定位 · {id} · 仅供比对"));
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
        } else if self.ui.button(cx, ids!(ref_variant)).clicked(actions) {
            r.variant = (r.variant + 1) % (r.variants.len() + 1);
            self.documents.compare_references();
            self.sync_ui(cx);
            return true;
        } else if self.ui.button(cx, ids!(ref_back)).clicked(actions) {
            r.at = r.at.saturating_sub(1);
        } else if self.ui.button(cx, ids!(ref_forward)).clicked(actions) {
            r.at += 1;
        } else if self.ui.button(cx, ids!(ref_detach)).clicked(actions) && r.at < r.assets.len() {
            r.reviews.remove(&r.assets.remove(r.at).digest);
        } else {
            return false;
        }
        r.variant = 0;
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
        let Some(asset) = r.assets.get(r.at) else {
            return;
        };
        let name = format!(
            "{}/{}  ·  {}",
            r.at + 1,
            r.assets.len(),
            truncate_label(&asset.label(), 27)
        );
        self.ui.label(cx, ids!(ref_name)).set_text(cx, &name);
        self.ui
            .widget(cx, ids!(ref_variant))
            .set_visible(cx, !r.variants.is_empty());
        let variant = r
            .variant
            .checked_sub(1)
            .and_then(|i| r.variants.get(i))
            .map(String::as_str)
            .unwrap_or("选择配置");
        self.ui
            .button(cx, ids!(ref_variant))
            .set_text(cx, &format!("{} ▸", truncate_label(variant, 16)));
        self.ui
            .label(cx, ids!(ref_summary))
            .set_text(cx, &r.summary);
        self.ui.widget(cx, ids!(ref_back)).set_visible(cx, r.at > 0);
        self.ui
            .widget(cx, ids!(ref_forward))
            .set_visible(cx, r.at + 1 < r.assets.len());
    }
}
