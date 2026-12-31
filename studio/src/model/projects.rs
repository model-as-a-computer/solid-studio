//! Project discovery and view preferences.
use super::*;

#[derive(Clone, Debug, Default)]
pub struct DiscoveredProject {
    pub dir_name: String,
    pub display_name: String,
    pub path: PathBuf,
    pub assembly_source: Option<PathBuf>,
    pub part_count_hint: usize,
    pub updated_label: String,
}

/// UI-only camera/panel/stage prefs stored strictly in `<proj>.solidproj/studio_ui.json`
/// (NEVER overwrites `project.json`!).
#[derive(Clone, Debug, Default, SerJson, DeJson)]
pub struct StudioUiPrefs {
    pub schema_version: String,
    pub active_part_id: String,
    pub color_mode: ColorCodeMode,
    pub view_mode: PeelViewMode,
    pub peel_factor: f32,
    pub cam_yaw: f32,
    pub cam_pitch: f32,
    pub cam_distance: f32,
    pub cam_pan: Option<[f32; 2]>,
    pub section: Option<Section>,
    pub orthographic: Option<bool>,
    pub ai_follow: bool,
    pub left_open: bool,
    pub right_open: bool,
    pub batch_qty: u32,
    pub printer_protocol: Option<String>,
    pub printer_host: Option<String>,
    pub printer_port: Option<u16>,
    pub printer_serial: Option<String>,
}

impl StudioUiPrefs {
    pub fn save_to_project_dir(&self, proj_dir: &Path) -> std::io::Result<PathBuf> {
        let _lock = solid_domain::storage::lock_project(proj_dir).map_err(std::io::Error::other)?;
        let target = solid_domain::storage::checked_child(proj_dir, Path::new("studio_ui.json"))
            .map_err(std::io::Error::other)?;
        solid_domain::storage::atomic_write(&target, self.serialize_json().as_bytes())?;
        Ok(target)
    }

    pub fn load_from_project_dir(proj_dir: &Path) -> Option<Self> {
        let path =
            solid_domain::storage::checked_child(proj_dir, Path::new("studio_ui.json")).ok()?;
        let raw = std::fs::read_to_string(path).ok()?;
        Self::deserialize_json(&raw).ok()
    }
}

/// Extract the best stored assembly source hint from a `.solidproj` directory (preserving cross-machine
/// paths so `state::resolve_project_assembly_source` can relocate them cleanly on any Mac).
pub fn find_project_source_hint(proj_dir: &Path) -> Option<PathBuf> {
    let doc = project_record(proj_dir, "project.json")?;
    project_source(proj_dir, &doc)
}

fn project_record(proj_dir: &Path, name: &str) -> Option<serde_json::Value> {
    let path = solid_domain::storage::checked_child(proj_dir, Path::new(name)).ok()?;
    serde_json::from_slice(&std::fs::read(path).ok()?).ok()
}

fn project_source(proj_dir: &Path, doc: &serde_json::Value) -> Option<PathBuf> {
    if let Some(design) = doc.get("workspace_revision") {
        return design["source_path"]
            .as_str()
            .filter(|s| !s.trim().is_empty())
            .map(PathBuf::from);
    }
    if let Some(path) = doc["source_archive"]["path"]
        .as_str()
        .filter(|_| doc["source_archive"]["portable"] == true)
    {
        return Some(PathBuf::from(path));
    }
    for field in [
        "/source_cad_relpath",
        "/source_path",
        "/studio_state/brief/ingest_report/urdf/path",
        "/snapshot/brief/ingest_report/urdf/path",
        "/brief/ingest_report/urdf/path",
        "/ingest_report/urdf/path",
        "/urdf/path",
    ] {
        if let Some(path) = doc
            .pointer(field)
            .and_then(|v| v.as_str())
            .filter(|s| !s.trim().is_empty())
        {
            return Some(PathBuf::from(path));
        }
    }
    if let Some(brief) = project_record(proj_dir, "01_brief/brief_state.json") {
        if let Some(path) = brief
            .pointer("/brief/ingest_report/urdf/path")
            .and_then(|v| v.as_str())
            .filter(|s| !s.trim().is_empty())
        {
            return Some(PathBuf::from(path));
        }
    }
    // Older projects sometimes persisted the source in an assembly graph.
    // A random file from a brief or delivery is not a source declaration.
    let graph = project_record(proj_dir, "01_brief/assembly_graph.json")?;
    graph["source_path"]
        .as_str()
        .filter(|s| !s.trim().is_empty())
        .map(PathBuf::from)
}

pub fn scan_existing_projects(projects_root: &Path) -> Vec<DiscoveredProject> {
    let mut out = Vec::new();
    let Ok(entries) = std::fs::read_dir(projects_root) else {
        return out;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if !entry.file_type().is_ok_and(|t| t.is_dir())
            || solid_domain::storage::check_directory(&path).is_err()
        {
            continue;
        }
        let dir_name = entry.file_name().to_string_lossy().to_string();
        if !dir_name.ends_with(".solidproj") {
            continue;
        }
        let stem = dir_name.trim_end_matches(".solidproj").to_string();
        let mut display_name = stem.replace('_', " ");
        let record = project_record(&path, "project.json");
        let assembly_source = record.as_ref().and_then(|doc| project_source(&path, doc));
        let mut updated_label = "清单不可读";
        let mut part_count_hint = 0;
        if let Some(doc) = record {
            if let Some(name) = doc["display_name"]
                .as_str()
                .or_else(|| doc["name"].as_str())
                .filter(|s| !s.trim().is_empty())
            {
                display_name = name.to_owned();
            }
            let saved = &doc["workspace_revision"];
            part_count_hint = saved["engineering"]["part_states"]
                .as_array()
                .map_or(0, Vec::len);
            updated_label = if assembly_source.is_none() {
                "缺少源模型记录"
            } else if saved.is_null() {
                "旧版方案 · 待迁移"
            } else if saved["schema"] != 1 || part_count_hint == 0 {
                "待检查工程版本"
            } else if doc["delivery_stale"] == true {
                "已保存 · 交付待核对"
            } else {
                "打开时核对版本"
            };
        }
        out.push(DiscoveredProject {
            dir_name,
            display_name,
            path,
            assembly_source,
            part_count_hint,
            updated_label: updated_label.to_owned(),
        });
    }
    out.sort_by(|a, b| a.dir_name.cmp(&b.dir_name));
    out
}
