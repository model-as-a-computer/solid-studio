//! Files linked to the open project. Indexing and hashing can be expensive,
//! so the desktop runs this scanner off the UI thread when the menu opens.
use crate::cad_loader::{file_digest, source_digest};
use crate::model::TopStage;
use serde_json::Value;
use std::{
    collections::BTreeMap,
    fs,
    path::{Component, Path, PathBuf},
};

#[derive(Clone, Debug)]
pub struct Item {
    pub title: String,
    pub path: PathBuf,
    pub status: String,
    pub stage: TopStage,
    pub snapshot: Option<String>,
}
pub struct Index {
    pub dir: Option<PathBuf>,
    pub path: PathBuf,
    pub source_hash: String,
    pub revision: String,
    pub manifest_hash: String,
}
fn object(p: &Path) -> Option<Value> {
    let meta = fs::symlink_metadata(p).ok()?;
    if !meta.is_file() || meta.len() > 64 * 1024 * 1024 {
        return None;
    }
    serde_json::from_slice(&fs::read(p).ok()?).ok()
}
fn local(rel: &Path) -> bool {
    !rel.as_os_str().is_empty() && rel.components().all(|v| matches!(v, Component::Normal(_)))
}
fn collect(folder: &Path, all: &mut Vec<PathBuf>) {
    if !fs::symlink_metadata(folder).is_ok_and(|m| m.is_dir()) {
        return;
    }
    let Ok(list) = fs::read_dir(folder) else {
        return;
    };
    for item in list.flatten() {
        if item.file_name().to_string_lossy().starts_with('.') {
            continue;
        }
        let Ok(kind) = item.file_type() else {
            continue;
        };
        if kind.is_dir() {
            collect(&item.path(), all);
        }
        if kind.is_file() {
            all.push(item.path());
        }
    }
}
fn label(path: &Path) -> String {
    path.file_name().unwrap_or_default().to_string_lossy().into()
}
fn digest_status(path: &Path, hash: Option<&str>) -> String {
    let Some(hash) = hash else {
        return "未登记摘要".into();
    };
    match file_digest(path) {
        Ok(actual) if actual == hash => "已核对".into(),
        Ok(_) => "内容变更".into(),
        Err(_) => "文件缺失".into(),
    }
}

impl Index {
    pub fn scan(&self) -> Vec<Item> {
        let mut items = Vec::new();
        let verified = source_digest(&self.path).ok().as_ref() == Some(&self.source_hash);
        items.push(Item {
            title: format!("源模型 · {}", label(&self.path)),
            path: self.path.clone(),
            status: if verified {
                "已核对"
            } else {
                "缺失或内容变更"
            }
            .into(),
            stage: TopStage::Import,
            snapshot: None,
        });
        let Some(root) = self.dir.as_ref() else {
            return items;
        };
        let manifest = root.join("project.json");
        let Some(doc) = object(&manifest) else {
            return items;
        };
        let unaltered = file_digest(&manifest).ok().as_ref() == Some(&self.manifest_hash);
        let current = doc["workspace_revision"]["revision"] == self.revision;
        items.push(Item {
            title: "工程清单 · 工艺分配与批量".into(),
            path: manifest,
            status: if !unaltered {
                "外部变更"
            } else if current {
                "已核对"
            } else {
                "设计有修改"
            }
            .into(),
            stage: TopStage::Allocate,
            snapshot: None,
        });
        let mut expected = BTreeMap::new();
        for row in doc["source_archive"]["files"]
            .as_array()
            .into_iter()
            .flatten()
            .chain(doc["manifest_entries"].as_array().into_iter().flatten())
        {
            if let (Some(path), Some(hash)) = (row["path"].as_str(), row["sha256"].as_str()) {
                if local(Path::new(path)) {
                    expected.insert(root.join(path), hash.to_owned());
                }
            }
        }
        for s in doc["snapshots"].as_array().into_iter().flatten().rev() {
            let Some(name) = s["file_name"].as_str() else {
                continue;
            };
            if !local(Path::new(name)) || Path::new(name).components().count() != 1 {
                continue;
            }
            let file = root.join("snapshots").join(name);
            let title = format!("恢复快照 · {}", s["label"].as_str().unwrap_or(name));
            let status = if fs::symlink_metadata(&file).is_ok_and(|m| m.is_file())
                && fs::symlink_metadata(root.join("snapshots")).is_ok_and(|m| m.is_dir())
            {
                digest_status(&file, s["sha256"].as_str())
            } else {
                "无法验证".into()
            };
            items.push(Item {
                title,
                path: file,
                status,
                stage: TopStage::Allocate,
                snapshot: Some(name.to_string()),
            });
        }
        for (folder, stage) in [
            ("01_brief", TopStage::Import),
            ("02_explore", TopStage::Allocate),
            ("03_tune", TopStage::Adapt),
            ("03_adapt", TopStage::Adapt),
            ("04_ship", TopStage::Ship),
        ] {
            let mut files = Vec::new();
            collect(&root.join(folder), &mut files);
            files.sort();
            let mut receipts = Vec::new();
            if stage == TopStage::Ship {
                for path in files
                    .iter()
                    .filter(|p| p.file_name().is_some_and(|s| s == "manifest.json"))
                {
                    let Some(m) = object(path) else {
                        continue;
                    };
                    let Some(dir) = path.parent() else {
                        continue;
                    };
                    let tag = if m["revision"] != self.revision {
                        "历史版本"
                    } else if m["all_validated"] == true {
                        "已导出"
                    } else {
                        "草稿"
                    };
                    receipts.push((dir.to_path_buf(), tag));
                    for f in m["files"].as_array().into_iter().flatten() {
                        if let (Some(rel), Some(hash)) = (f["relative_path"].as_str(), f["sha256"].as_str()) {
                            if local(Path::new(rel)) {
                                expected.insert(dir.join(rel), hash.into());
                            }
                        }
                    }
                }
            }
            for path in files {
                let mut status = digest_status(&path, expected.remove(&path).as_deref());
                if path.ends_with("03_tune/spatial_pins.json") {
                    status = if object(&path).is_some_and(|x| {
                        x["revision"] == self.revision
                            && x["spatial_pins"] == doc["workspace_revision"]["engineering"]["pins"]
                    }) {
                        "已核对"
                    } else {
                        "需复核"
                    }
                    .into();
                }
                if let Some((_, tag)) = receipts.iter().find(|(dir, _)| path.starts_with(dir)) {
                    status = format!("{tag} · {status}");
                }
                items.push(Item {
                    title: label(&path),
                    path,
                    status,
                    stage,
                    snapshot: None,
                });
            }
        }
        for (path, _) in expected {
            let Some(first) = path.strip_prefix(root).ok().and_then(|p| p.iter().next()) else {
                continue;
            };
            let stage = match first.to_str() {
                Some("01_brief") => TopStage::Import,
                Some("02_explore") => TopStage::Allocate,
                Some("03_tune" | "03_adapt") => TopStage::Adapt,
                Some("04_ship") => TopStage::Ship,
                _ => continue,
            };
            items.push(Item {
                title: label(&path),
                path,
                status: "缺失或不可用".into(),
                stage,
                snapshot: None,
            });
        }
        items
    }
}
