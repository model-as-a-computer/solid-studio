//! Link an isolated STEP to the finished geometry. A later geometry change
//! makes the link dormant. Undo reactivates it only on an exact mesh match.
use super::*;
use solid_ingest::linked_step::{self, Link};

pub type Selection = (String, String, Link);
pub type Reply = Receiver<Result<Selection, String>>;

impl StudioState {
    pub fn has_step_link(&self) -> bool {
        self.engineering.step_links.contains_key(&self.selected_part_id)
    }

    pub fn begin_step_link(&self, source: PathBuf) -> Result<Reply, String> {
        if self.saving() || self.adapting() || self.delivery.busy() || self.reviewing_prints() {
            return Err("请先等待当前提交完成".into());
        }
        let part = self.active_part().ok_or("请先选择要关联的零件")?.clone();
        if !part.metrics.is_watertight {
            return Err("零件网格未闭合".into());
        }
        let revision = self.engineering_fingerprint();
        let bin = crate::paths::resolve_occt_cli_bin().ok_or("缺少 STEP 读取工具")?;
        let cache = crate::paths::step_cache_dir();
        let (tx, rx) = std::sync::mpsc::channel();
        std::thread::spawn(move || {
            let result = spatial::triangles(&part)
                .and_then(|mesh| linked_step::select(&source, &mesh, &bin, &cache))
                .map(|step| (revision, part.part_id, step));
            let _ = tx.send(result);
        });
        Ok(rx)
    }

    pub fn set_step_link(&mut self, selection: Option<Selection>) -> Result<(), String> {
        if self.saving() || self.adapting() || self.delivery.busy() || self.reviewing_prints() {
            return Err("提交进行中，未更改 STEP 关联".into());
        }
        let p = self.active_part().ok_or("请先选择要关联的零件")?;
        let id = p.part_id.clone();
        let status = if let Some((rev, selected, link)) = selection {
            if self.engineering_fingerprint() != rev
                || selected != id
                || solid_geometry::dfm::digest(&spatial::triangles(p)?) != link.design_sha256
            {
                return Err("选择或几何已变更，请重新关联".into());
            }
            link.cached()?;
            if self.engineering.step_links.get(&id) == Some(&link) {
                return Ok(());
            }
            self.push_undo_snapshot();
            self.engineering.step_links.insert(id.clone(), link);
            format!("{id} · 已核对并关联 STEP 实体")
        } else {
            if !self.engineering.step_links.contains_key(&id) {
                return Err("未设置外部关联".into());
            }
            self.push_undo_snapshot();
            self.engineering.step_links.remove(&id);
            format!("{id} · 已取消 STEP 关联")
        };
        self.invalidate_engineering();
        self.engineering.error.clear();
        self.refresh_tco();
        self.push_receipt(status.clone());
        self.status_toast = status;
        Ok(())
    }
}
