//! Match the project first, then the source. A filename alone cannot
//! identify an assembly. Old briefs don't prove per-mesh process decisions.
use super::*;
use crate::cad_loader::{file_digest, source_digest};
use serde_json::Value;
use std::path::Path;

#[derive(Clone)]
pub struct MissingSource {
    root: PathBuf,
    pub name: String,
    digest: String,
    full: bool,
    manifest: String,
    pub archive: Option<PathBuf>,
}

fn old_brief(root: &Path) -> Option<Value> {
    let file = root.join("01_brief/brief_state.json");
    if !file.symlink_metadata().is_ok_and(|m| m.is_file()) {
        return None;
    }
    serde_json::from_slice(&std::fs::read(file).ok()?).ok()
}

impl MissingSource {
    pub(super) fn read(root: &Path, hint: &Path) -> Option<Self> {
        let filename = hint.file_name()?;
        let file = root.join("project.json");
        let bytes = std::fs::read(file).ok()?;
        let document: Value = serde_json::from_slice(&bytes).ok()?;
        let workspace = document.get("workspace_revision").is_some();
        let archived_graph = document["schema_v2"] == true && document["source_archive"]["portable"] == true;
        let full = workspace || archived_graph;
        let expected = if workspace {
            document["workspace_revision"]["source_sha256"]
                .as_str()?
                .to_owned()
        } else if archived_graph {
            document["source_archive"]["source_sha256"].as_str()?.to_owned()
        } else if document["source_cad_relpath"].as_str().is_some_and(|p|Path::new(p)==hint) {
            document["manifest_entries"].as_array()?.iter().find(|row|
                row["path"]==document["source_cad_relpath"])?["sha256"].as_str()?.to_owned()
        } else {
            let sidecar = old_brief(root).unwrap_or_default();
            let direct = [
                &document["studio_state"],
                &document["snapshot"],
                &document,
                &sidecar,
            ];
            let known = direct
                .iter()
                .flat_map(|item| {
                    [
                        &item["brief"]["ingest_report"]["urdf"],
                        &item["ingest_report"]["urdf"],
                        &item["urdf"],
                    ]
                })
                .find(|v| {
                    v["path"].as_str().and_then(|s| Path::new(s).file_name()) == Some(filename)
                        && v["sha256"].is_string()
                });
            match known {
                Some(v) => v["sha256"].as_str()?.to_lowercase(),
                None => {
                    let archived = root.join("01_brief").join(filename);
                    if !archived.symlink_metadata().is_ok_and(|m| m.is_file()) {
                        return None;
                    }
                    file_digest(&archived).ok()?
                }
            }
        };
        if expected.len() != 64 || !expected.bytes().all(|v| v.is_ascii_hexdigit()) {
            return None;
        }
        let archive = &document["source_archive"];
        let copy = archive["path"]
            .as_str()
            .map(Path::new)
            .filter(|path| {
                full && archive["portable"] == true
                    && archive["source_sha256"] == expected
                    && path.starts_with(Path::new("01_brief").join(&expected))
                    && path
                        .components()
                        .all(|c| matches!(c, std::path::Component::Normal(_)))
            })
            .map(|rel| root.join(rel));
        Some(Self {
            root: root.to_owned(),
            name: filename.to_string_lossy().into_owned(),
            digest: expected,
            full,
            archive: copy,
            manifest: crate::cad_loader::digest_bytes(&bytes),
        })
    }
    pub(super) fn matches(&self, path: &Path) -> bool {
        if !is_directly_loadable_cad(path) {
            return false;
        }
        let found = if self.full {
            source_digest(path)
        } else {
            file_digest(path)
        };
        found.is_ok_and(|digest| digest == self.digest)
    }
    pub(super) fn verified_archive(&self) -> Option<PathBuf> {
        let copy = self.archive.as_ref()?;
        let canonical = copy.canonicalize().ok()?;
        let root = self.root.canonicalize().ok()?;
        if !canonical.starts_with(root) || !self.matches(copy) {
            return None;
        }
        Some(copy.clone())
    }
    pub fn caption(&self) -> String {
        let project = self.root.file_stem().unwrap_or_default().to_string_lossy();
        if self.archive.is_some() {
            return format!("{project} · {} 已变化。已填入工程内核对通过的副本。\n确认打开旧版本，或拖入其他匹配原版本的路径。\nSHA-256  {}",self.name,self.digest);
        }
        let checked = if self.full {
            "源模型及依赖"
        } else {
            "旧版源文件。依赖须齐全，旧记录未绑定网格版本"
        };
        format!(
            "{project} · 缺少 {} 或版本不匹配。\n请拖入原始文件或粘贴路径。核对{checked}。\nSHA-256  {}",
            self.name, self.digest
        )
    }
}

#[derive(Clone, Default)]
pub struct Plan {
    pub summary: String,
    pub conflict: bool,
    pub target: Option<String>,
    pub purpose: String,
    pub show: bool,
    pub proceed: bool,
}

// The old title may summarize a subsystem or a distinct run. Only use
// the quantity to flag a disagreement, never to overrule saved inputs.
fn headline_qty(text: &str) -> Option<u32> {
    let (before, _) = text.split_once('台')?;
    let token = before
        .trim_end()
        .rsplit(|c: char| !c.is_ascii_digit() && c != ',')
        .next()?;
    token
        .replace(',', "")
        .parse::<u32>()
        .ok()
        .filter(|n| (1..=50000).contains(n))
}

impl Plan {
    pub(super) fn from_project(
        root: &Path,
        data: &Value,
        graph: &AssemblyGraph,
        batch: u32,
        view: Option<&StudioUiPrefs>,
        stage: TopStage,
    ) -> Option<Self> {
        let snapshot = &data["snapshot"];
        let state = &data["studio_state"];
        if !snapshot.is_object()
            && state["active_stage"].is_null()
            && data["active_stage"].is_null()
            && data["schema_version"].is_null()
        {
            return None;
        }
        let extra = old_brief(root).unwrap_or_default();
        let purpose = state["brief"]["intent_text"]
            .as_str()
            .or_else(|| extra["brief"]["intent_text"].as_str())
            .unwrap_or_default()
            .chars()
            .take(120)
            .collect::<String>();
        let headline = data["cost_prefix_text"].as_str().unwrap_or_default();
        let quote = data["cost_accent_text"].as_str().unwrap_or_default();
        let mismatch = headline_qty(headline).is_some_and(|n| n != batch)
            || snapshot["batch_volume"]
                .as_u64()
                .is_some_and(|n| n != batch as u64);
        let prefs = view
            .filter(|p| p.batch_qty != batch)
            .map(|p| format!(" · 界面缓存 {} 台（忽略）", p.batch_qty))
            .unwrap_or_default();
        let stage = match stage {
            TopStage::Import => "装配",
            TopStage::Allocate => "成本分配",
            TopStage::Adapt => "工艺改模",
            TopStage::Ship => "交付",
        };
        let target = data["zoom_target_id"]
            .as_str()
            .or_else(|| state["zoom"]["target_id"].as_str())
            .filter(|s| !s.is_empty());
        let selected = target
            .filter(|id| graph.part_by_id(id).is_some())
            .map(str::to_owned);
        let scope = data["last_location_label"]
            .as_str()
            .or_else(|| data["zoom_level"].as_str())
            .unwrap_or("范围未记录");
        let match_info = match target {
            Some(id) if selected.is_none() => format!(" · {id} 无对应零件"),
            Some(id) => format!(" · 对应 {id}"),
            None => "".into(),
        };
        let approval = if data["signed_off"] == true {
            "原已签核，需重新验证"
        } else {
            "原未签核"
        };
        let process = snapshot
            .as_object()
            .into_iter()
            .flat_map(|o| o.iter())
            .filter(|(key, _)| key.starts_with("bom_"))
            .filter_map(|(_, p)| p.as_object()?.keys().next().cloned())
            .collect::<std::collections::BTreeSet<_>>()
            .into_iter()
            .collect::<Vec<_>>()
            .join(" / ");
        let history = if process.is_empty() {
            String::new()
        } else {
            format!("\n原工艺组 · {process}")
        };
        let conflict = if mismatch {
            "记录不一致，请输入本次批量"
        } else {
            "核对本次批量"
        };
        let note = if headline.is_empty() && quote.is_empty() {
            "未记录报价".into()
        } else {
            format!("{headline}{quote}")
        };
        let summary = format!(
            "原方案 · {note} · {approval}\n范围 · {scope}{match_info}{history}\n\
            恢复 · {stage} · 记录 {batch} 台{prefs}\n\
            当前整机 {} 件。旧方案没有逐件版本依据，全部待确认。\n\
            {conflict}。迁移会保留原工程和历史清单，保存时另存分支。",
            graph.parts.len()
        );
        Some(Self {
            summary,
            conflict: mismatch,
            target: selected,
            purpose,
            show: true,
            proceed: false,
        })
    }
}

impl StudioState {
    pub fn relink(&mut self, request: &MissingSource, path: &Path) -> Result<(), String> {
        if file_digest(&request.root.join("project.json"))? != request.manifest {
            return Err("工程清单已更改，请重新打开".into());
        }
        let current = find_project_source_hint(&request.root)
            .and_then(|hint| MissingSource::read(&request.root, &hint))
            .ok_or("缺少可核对的源模型记录")?;
        if current.digest != request.digest || !request.matches(path) {
            return Err(format!("{} 与原版本不符或依赖不全，未载入", path.display()));
        }
        self.pending_source = None;
        self.load_cad_file_inner(path, Some(&request.root))
    }
    pub fn legacy_preview(&self) -> bool {
        self.workspace.plan.is_some()
    }
    pub fn migration_plan(&self) -> Option<&Plan> {
        self.workspace.plan.as_ref()
    }
    pub fn request_migration(&mut self) {
        if let Some(plan) = &mut self.workspace.plan {
            plan.show = true;
        }
    }
    pub fn finish_migration_prompt(&mut self) {
        if let Some(plan) = &mut self.workspace.plan {
            // Resume the guard on Escape as well as during a pending save.
            // Its action is consumed only by the matching acknowledgement.
            if std::mem::take(&mut plan.proceed) {
                self.close_guard_open = true;
            }
        }
    }
    pub fn take_migration_prompt(&mut self) -> bool {
        self.workspace
            .plan
            .as_mut()
            .is_some_and(|plan| std::mem::take(&mut plan.show))
    }
    pub fn migrate(&mut self, input: &str) -> Result<(), String> {
        if !self.legacy_preview() {
            return Err("此工程无需迁移".into());
        }
        let qty = input
            .trim()
            .replace(',', "")
            .parse::<u32>()
            .ok()
            .filter(|n| (1..=50_000).contains(n))
            .ok_or("请输入本次批量（1–50,000 台）")?;
        if !self.engine_ready() {
            return Err("引擎尚在核对工程身份和零件清单，请稍候再试".into());
        }
        self.set_global_batch(qty);
        self.save_migration_branch()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn old_scope_quantity_is_a_conflict_hint_only() {
        assert_eq!(headline_qty("首批 5,000 台 · 整机"), Some(5000));
        assert_eq!(headline_qty("试产 20 台 · 单侧"), Some(20));
        assert_eq!(headline_qty("报价 148 元"), None);
        assert_eq!(headline_qty("每台未知"), None);
    }
}
