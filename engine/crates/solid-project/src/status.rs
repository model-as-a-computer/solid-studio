//! Workspace inventory and project status.
use super::*;

impl ProjectManager {
    /// 6. `project_status()` — active project metadata, dirty/stale flags, stage counts, snapshots, integrity.
    pub fn project_status(&self) -> ProjectStatusReport {
        let (Some(root), Some(m)) = (&self.active_root, &self.manifest) else {
            return ProjectStatusReport {
                open: false,
                project_path: None,
                project_id: None,
                name: None,
                schema_version: SCHEMA_VERSION.to_string(),
                active_stage: None,
                zoom_level: None,
                fullscreen: false,
                batch_volume: None,
                unit_tco_cny: None,
                dirty: false,
                delivery_stale: false,
                unsaved_summary: Vec::new(),
                counts: StageFileCounts {
                    brief: 0,
                    explore: 0,
                    tune: 0,
                    ship: 0,
                    total: 0,
                },
                recent_snapshots: Vec::new(),
                integrity: ProjectIntegritySummary {
                    verified: 0,
                    modified: 0,
                    missing: 0,
                    all_verified: true,
                },
            };
        };

        let counts = count_manifest_stages(&m.manifest_entries);
        let mut verified = 0;
        let mut modified = 0;
        let mut missing = 0;
        for e in &m.manifest_entries {
            match e.status.as_str() {
                "missing" => missing += 1,
                "modified" => modified += 1,
                _ => verified += 1,
            }
        }
        let mut snaps: Vec<String> = fs::read_dir(root.join("snapshots"))
            .ok()
            .map(|rd| {
                rd.flatten()
                    .filter(|de| de.path().is_file())
                    .map(|de| de.file_name().to_string_lossy().to_string())
                    .collect()
            })
            .unwrap_or_default();
        snaps.sort();
        snaps.reverse();
        snaps.truncate(10);

        let effective_batch = self
            .active_assembly
            .as_ref()
            .map(|a| a.batch_qty)
            .unwrap_or(m.studio_state.batch_volume);
        let effective_tco = self
            .active_assembly
            .as_ref()
            .map(|a| a.rollup.total_unit_cost_cny)
            .unwrap_or(m.studio_state.bom.unit_tco_cny);

        ProjectStatusReport {
            open: true,
            project_path: Some(root.display().to_string()),
            project_id: Some(m.project_id.clone()),
            name: Some(m.name.clone()),
            schema_version: m.schema_version.clone(),
            active_stage: Some(m.active_stage),
            zoom_level: Some(m.zoom_level),
            fullscreen: m.fullscreen,
            batch_volume: Some(effective_batch),
            unit_tco_cny: (!self.has_workspace()
                && self.active_assembly.as_ref().is_none_or(|a| {
                    a.rollup.unpriced_part_ids.is_empty()
                        && a.parts.iter().all(|p| p.metrics.printable_solid())
                }))
            .then_some(effective_tco),
            dirty: m.dirty,
            delivery_stale: m.delivery_stale,
            unsaved_summary: m.unsaved_summary.clone(),
            counts,
            recent_snapshots: snaps,
            integrity: ProjectIntegritySummary {
                verified,
                modified,
                missing,
                all_verified: modified == 0 && missing == 0,
            },
        }
    }
}

/// Scan `<projects_root>` (default `~/solidworks/projects/`) and return Project Hub cards for all `.solidproj/` bundles.
pub fn list_projects_in_workspace(projects_root: &Path) -> Vec<ProjectHubCard> {
    let mut cards = Vec::new();
    let Ok(rd) = fs::read_dir(projects_root) else {
        return cards;
    };
    for de in rd.flatten() {
        let p = de.path();
        if !de.file_type().is_ok_and(|t| t.is_dir()) {
            continue;
        }
        let fname = de.file_name().to_string_lossy().to_string();
        if !fname.ends_with(".solidproj") {
            continue;
        }
        let pj = p.join("project.json");
        if !pj.symlink_metadata().is_ok_and(|m| m.is_file())
            || solid_domain::storage::check_tree(&p).is_err()
        {
            continue;
        }
        let Ok(raw) = fs::read_to_string(&pj) else {
            continue;
        };
        let Ok(m) = parse_and_migrate_manifest(&raw, &p) else {
            continue;
        };
        let counts = count_manifest_stages(&m.manifest_entries);
        cards.push(ProjectHubCard {
            project_path: p.display().to_string(),
            folder_name: fname,
            project_id: m.project_id,
            name: m.name,
            template: m.template,
            updated_at_utc: m.updated_at_utc,
            active_stage: m.active_stage,
            zoom_level: m.zoom_level,
            batch_volume: m.studio_state.batch_volume,
            unit_tco_cny: m.studio_state.bom.unit_tco_cny,
            all_gates_passed: m.studio_state.has_current_delivery() && !m.delivery_stale,
            counts,
            dirty: m.dirty,
            delivery_stale: m.delivery_stale,
        });
    }
    cards.sort_by(|a, b| a.folder_name.cmp(&b.folder_name));
    cards
}

pub fn default_projects_root() -> PathBuf {
    solid_domain::resolve_solidworks_home().join("projects")
}

pub fn count_manifest_stages(entries: &[ManifestEntry]) -> StageFileCounts {
    let mut brief = 0;
    let mut explore = 0;
    let mut tune = 0;
    let mut ship = 0;
    for e in entries {
        match e.stage.as_str() {
            "brief" => brief += 1,
            "explore" => explore += 1,
            "tune" => tune += 1,
            "ship" => ship += 1,
            _ => {}
        }
    }
    StageFileCounts {
        brief,
        explore,
        tune,
        ship,
        total: brief + explore + tune + ship,
    }
}

/// Helper to summarize stage counts per manifest as a stable map (used in CLI/MCP reports).
pub fn stage_counts_map(entries: &[ManifestEntry]) -> BTreeMap<String, usize> {
    let c = count_manifest_stages(entries);
    let mut map = BTreeMap::new();
    map.insert("brief".into(), c.brief);
    map.insert("explore".into(), c.explore);
    map.insert("tune".into(), c.tune);
    map.insert("ship".into(), c.ship);
    map.insert("total".into(), c.total);
    map
}
