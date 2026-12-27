//! Tool 57 (`v2.4` / `v1.0.0`): `project_lifecycle_op` — Full `.solidproj` Project Lifecycle
//! (`create`, `save_as`, `list`) and Multi-Turn Octos Conversation Persistence (`append_chat`,
//! `read_chat`) stored STRICTLY in `<project_dir>/chat_history.json` (NEVER touching `project.json`!).

use solid_domain::{ChatHistoryTurn, LifecycleProjectSummary, ProjectLifecycleOpReport};
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

#[derive(Debug, Clone)]
pub struct ProjectLifecycleOpRequest<'a> {
    pub action: &'a str,
    pub project_name: Option<&'a str>,
    pub source_path: Option<&'a Path>,
    pub project_dir: Option<&'a Path>,
    pub role: Option<&'a str>,
    pub content: Option<&'a str>,
}

pub fn sanitize_project_slug(name: &str) -> String {
    let cleaned: String = name
        .trim()
        .chars()
        .map(|c| {
            if c.is_alphanumeric() || c == '_' || c == '-' {
                c
            } else {
                '_'
            }
        })
        .collect();
    let trimmed = cleaned.trim_matches('_');
    if trimmed.is_empty() {
        "NewProject".to_string()
    } else {
        trimmed.to_string()
    }
}

fn now_unix() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

fn check_chat_project(project: &Path) -> Result<(), String> {
    solid_domain::storage::check_tree(project)?;
    if !project.join("project.json").is_file() {
        return Err("Missing project manifest".into());
    }
    Ok(())
}

/// Tool 57 entry point: execute `create`, `save_as`, `list`, `append_chat`, or `read_chat`.
pub fn project_lifecycle_op(
    req: &ProjectLifecycleOpRequest<'_>,
) -> Result<ProjectLifecycleOpReport, String> {
    let act = req.action.trim().to_ascii_lowercase();
    match act.as_str() {
        "create" => {
            let name = req
                .project_name
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .ok_or("project_lifecycle_op action='create' requires 'project_name'")?;
            let slug = sanitize_project_slug(name);
            let root = req
                .project_dir
                .map(PathBuf::from)
                .unwrap_or_else(crate::default_projects_root);
            let target_dir = if root
                .extension()
                .map(|e| e.eq_ignore_ascii_case("solidproj"))
                .unwrap_or(false)
            {
                root
            } else {
                root.join(format!("{}.solidproj", slug))
            };
            if let Some(src) = req.source_path {
                if !src.symlink_metadata().is_ok_and(|m|m.is_file()) {
                    return Err("Expected a regular source file".into());
                }
            }
            if let Some(parent) = target_dir.parent() {
                std::fs::create_dir_all(parent).map_err(|e|e.to_string())?;
            }
            std::fs::create_dir(&target_dir).map_err(|e| format!("Cannot create project: {e}"))?;
            let write = || -> Result<(),String> {
            for sub in ["01_brief", "02_explore", "03_tune", "03_adapt", "04_ship", "snapshots", "agent_log", ".trash"] {
                std::fs::create_dir_all(target_dir.join(sub)).map_err(|e| e.to_string())?;
            }
            let mut imported_rel: Option<String> = None;
            if let Some(src) = req.source_path {
                if src.is_file() {
                    if let Some(fname) = src.file_name() {
                        let rel = format!("01_brief/{}", fname.to_str().ok_or("Invalid source filename")?);
                        let dst = crate::sandbox::resolve_sandboxed_path(&target_dir, &rel)?;
                        crate::files::reject_reserved_internal_path(&dst.rel_posix).map_err(|e|e.to_string())?;
                        std::fs::copy(src, &dst.abs_path).map_err(|e| e.to_string())?;
                        imported_rel = Some(dst.rel_posix);
                    }
                }
            }
            let ts = now_unix();
            let pj = serde_json::json!({
                "schema_version": "3.0",
                "project_id": crate::fresh_project_id(&slug),
                "name": name,
                "template": "blank",
                "created_at_utc": format!("{}", ts),
                "updated_at_utc": format!("{}", ts),
                "active_stage": "brief",
                "zoom_level": "l0_system",
                "zoom_target_id": slug.to_ascii_lowercase(),
                "fullscreen": false,
                "dirty": false,
                "delivery_stale": true,
                "signed_off": false,
                "unsaved_summary": [],
                "created_unix": ts,
                "source_cad_relpath": imported_rel,
                "manifest_entries": []
            });
            crate::sandbox::atomic_write_bytes(&target_dir.join("project.json"),
                &serde_json::to_vec_pretty(&pj).map_err(|e|e.to_string())?)?;
            solid_domain::chat::append(&target_dir, &[])?;
            Ok(())
            };
            if let Err(e) = write() {
                let _ = std::fs::remove_dir_all(&target_dir);
                return Err(e);
            }
            let chat_path = target_dir.join("chat_history.json");
            Ok(ProjectLifecycleOpReport {
                action: "create".to_string(),
                project_dir: Some(target_dir.display().to_string()),
                project_name: Some(name.to_string()),
                project_json_touched: true,
                chat_history_path: Some(chat_path.display().to_string()),
                chat_turn_count: 0,
                chat_turns: Vec::new(),
                projects: Vec::new(),
            })
        }
        "save_as" => {
            let src_dir = req
                .source_path
                .or(req.project_dir)
                .ok_or("project_lifecycle_op action='save_as' requires 'source_path' (existing .solidproj dir)")?;
            if !src_dir.is_dir() {
                return Err(format!("Source project dir does not exist: {}", src_dir.display()));
            }
            let new_name = req
                .project_name
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .ok_or("project_lifecycle_op action='save_as' requires 'project_name'")?;
            let slug = sanitize_project_slug(new_name);
            let dst_dir = if let Some(pdir) = req.project_dir.filter(|p| *p != src_dir) {
                if pdir
                    .extension()
                    .map(|e| e.eq_ignore_ascii_case("solidproj"))
                    .unwrap_or(false)
                {
                    pdir.to_path_buf()
                } else {
                    pdir.join(format!("{}.solidproj", slug))
                }
            } else {
                src_dir
                    .parent()
                    .unwrap_or_else(|| Path::new("."))
                    .join(format!("{}.solidproj", slug))
            };
            if dst_dir.exists() {
                return Err(format!(
                    "Destination project already exists (refusing to overwrite): {}",
                    dst_dir.display()
                ));
            }

            let mut project = crate::ProjectManager::default();
            project.load_project(src_dir, false, false).map_err(|e|e.to_string())?;
            let turns = solid_domain::chat::read(src_dir)?;
            project.project_save_as(&dst_dir, new_name).map_err(|e|e.to_string())?;
            let chat_path = dst_dir.join("chat_history.json");
            Ok(ProjectLifecycleOpReport {
                action: "save_as".to_string(),
                project_dir: Some(dst_dir.display().to_string()),
                project_name: Some(new_name.to_string()),
                project_json_touched: true,
                chat_history_path: Some(chat_path.display().to_string()),
                chat_turn_count: turns.len(),
                chat_turns: turns,
                projects: Vec::new(),
            })
        }
        "list" => {
            let root = req
                .project_dir
                .map(PathBuf::from)
                .unwrap_or_else(crate::default_projects_root);
            let mut list: Vec<LifecycleProjectSummary> = Vec::new();
            if let Ok(entries) = std::fs::read_dir(&root) {
                for ent in entries.flatten() {
                    let p = ent.path();
                    if ent.file_type().is_ok_and(|t|t.is_dir())
                        && p.extension()
                            .map(|e| e.eq_ignore_ascii_case("solidproj"))
                            .unwrap_or(false)
                    {
                        let pj_path = p.join("project.json");
                        let has_pj = pj_path.symlink_metadata().is_ok_and(|m|m.is_file());
                        let pname = if has_pj {
                            std::fs::read(&pj_path)
                                .ok()
                                .and_then(|b| serde_json::from_slice::<serde_json::Value>(&b).ok())
                                .and_then(|v| v.get("name").and_then(|n| n.as_str()).map(|s| s.to_string()))
                                .unwrap_or_else(|| {
                                    p.file_stem()
                                        .map(|s| s.to_string_lossy().to_string())
                                        .unwrap_or_default()
                                })
                        } else {
                            p.file_stem()
                                .map(|s| s.to_string_lossy().to_string())
                                .unwrap_or_default()
                        };
                        let turns = solid_domain::chat::read(&p)?;
                        list.push(LifecycleProjectSummary {
                            project_name: pname,
                            project_dir: p.display().to_string(),
                            has_project_json: has_pj,
                            chat_turn_count: turns.len(),
                        });
                    }
                }
            }
            list.sort_by(|a, b| a.project_name.cmp(&b.project_name));
            Ok(ProjectLifecycleOpReport {
                action: "list".to_string(),
                project_dir: Some(root.display().to_string()),
                project_name: None,
                project_json_touched: false,
                chat_history_path: None,
                chat_turn_count: 0,
                chat_turns: Vec::new(),
                projects: list,
            })
        }
        "append_chat" => {
            let proj_dir = req
                .project_dir
                .ok_or("project_lifecycle_op action='append_chat' requires 'project_dir'")?;
            if !proj_dir.is_dir() {
                return Err(format!("Project directory does not exist: {}", proj_dir.display()));
            }
            let content = req
                .content
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .ok_or("project_lifecycle_op action='append_chat' requires non-empty 'content'")?;
            let role = match req.role.unwrap_or("user").trim().to_ascii_lowercase().as_str() {
                "assistant" => "assistant",
                "system" => "system",
                _ => "user",
            };
            // STRICT ISOLATION: writes ONLY `<proj_dir>/chat_history.json` — NEVER touches `project.json`!
            let chat_path = proj_dir.join("chat_history.json");
            check_chat_project(proj_dir)?;
            let turns=solid_domain::chat::append(proj_dir,&[ChatHistoryTurn {
                turn_id: 0,
                timestamp_unix: now_unix(),
                role: role.to_string(),
                content: content.to_string(),
            }])?;
            let pname = proj_dir
                .file_stem()
                .map(|s| s.to_string_lossy().to_string());
            Ok(ProjectLifecycleOpReport {
                action: "append_chat".to_string(),
                project_dir: Some(proj_dir.display().to_string()),
                project_name: pname,
                project_json_touched: false,
                chat_history_path: Some(chat_path.display().to_string()),
                chat_turn_count: turns.len(),
                chat_turns: turns,
                projects: Vec::new(),
            })
        }
        "read_chat" => {
            let proj_dir = req
                .project_dir
                .ok_or("project_lifecycle_op action='read_chat' requires 'project_dir'")?;
            if !proj_dir.is_dir() {
                return Err(format!("Project directory does not exist: {}", proj_dir.display()));
            }
            let chat_path = proj_dir.join("chat_history.json");
            check_chat_project(proj_dir)?;
            let turns = solid_domain::chat::read(proj_dir)?;
            let pname = proj_dir
                .file_stem()
                .map(|s| s.to_string_lossy().to_string());
            Ok(ProjectLifecycleOpReport {
                action: "read_chat".to_string(),
                project_dir: Some(proj_dir.display().to_string()),
                project_name: pname,
                project_json_touched: false,
                chat_history_path: Some(chat_path.display().to_string()),
                chat_turn_count: turns.len(),
                chat_turns: turns,
                projects: Vec::new(),
            })
        }
        other => Err(format!(
            "Unsupported action '{}' for project_lifecycle_op (use create|save_as|list|append_chat|read_chat)",
            other
        )),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use solid_ingest::sha256_file;

    #[test]
    fn lifecycle_create_save_as_list_and_chat_never_touches_project_json() {
        let tmp = std::env::temp_dir().join(format!("solid_lifecycle_v24_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&tmp);
        std::fs::create_dir_all(&tmp).unwrap();

        let created = project_lifecycle_op(&ProjectLifecycleOpRequest {
            action: "create",
            project_name: Some("AlphaBot"),
            source_path: None,
            project_dir: Some(&tmp),
            role: None,
            content: None,
        })
        .unwrap();
        let proj_dir = PathBuf::from(created.project_dir.as_ref().unwrap());
        let pj = proj_dir.join("project.json");
        assert!(pj.is_file());
        let (_, sha_before) = sha256_file(&pj).unwrap();

        // Append 2 chat turns -> MUST NEVER modify project.json!
        let c1 = project_lifecycle_op(&ProjectLifecycleOpRequest {
            action: "append_chat",
            project_name: None,
            source_path: None,
            project_dir: Some(&proj_dir),
            role: Some("user"),
            content: Some("200台压到1万内且末端1kg不断裂"),
        })
        .unwrap();
        assert!(!c1.project_json_touched);
        assert_eq!(c1.chat_turn_count, 1);

        let c2 = project_lifecycle_op(&ProjectLifecycleOpRequest {
            action: "append_chat",
            project_name: None,
            source_path: None,
            project_dir: Some(&proj_dir),
            role: Some("assistant"),
            content: Some("已生成3套量化候选方案"),
        })
        .unwrap();
        assert_eq!(c2.chat_turn_count, 2);

        let rd = project_lifecycle_op(&ProjectLifecycleOpRequest {
            action: "read_chat",
            project_name: None,
            source_path: None,
            project_dir: Some(&proj_dir),
            role: None,
            content: None,
        })
        .unwrap();
        assert_eq!(rd.chat_turns.len(), 2);

        let (_, sha_after) = sha256_file(&pj).unwrap();
        assert_eq!(
            sha_before, sha_after,
            "chat_history ops MUST NEVER modify project.json!"
        );

        // save_as clone + list
        let cloned = project_lifecycle_op(&ProjectLifecycleOpRequest {
            action: "save_as",
            project_name: Some("AlphaBot_Fork"),
            source_path: Some(&proj_dir),
            project_dir: Some(&tmp),
            role: None,
            content: None,
        })
        .unwrap();
        assert_eq!(cloned.chat_turn_count, 2);

        let listed = project_lifecycle_op(&ProjectLifecycleOpRequest {
            action: "list",
            project_name: None,
            source_path: None,
            project_dir: Some(&tmp),
            role: None,
            content: None,
        })
        .unwrap();
        assert_eq!(listed.projects.len(), 2);

        let _ = std::fs::remove_dir_all(&tmp);
    }
}
