//! Sandboxed file operations and manifest entries.
use super::*;

impl ProjectManager {
    // =========================================================================
    // Sandboxed Agent File-Ops (`fs_list`, `fs_read`, `fs_write`, `fs_import_asset`,
    // `fs_move_or_copy`, `fs_delete` to `.trash/` + restore)
    // =========================================================================

    /// 7. `fs_list(stage, rel_dir)` — list sandboxed files filterable by stage or subfolder.
    pub fn fs_list(&self, stage_filter: &str, rel_dir: Option<&str>) -> Result<Vec<FsListEntry>> {
        let root = self.active_root()?;
        let manifest = self
            .manifest
            .as_ref()
            .ok_or(ProjectError::NoActiveProject)?;
        let filter = normalize_stage_filter(stage_filter);

        // Validate rel_dir inside sandbox if provided
        let prefix = if let Some(rd) = rel_dir {
            let trimmed = rd.trim().trim_matches('/');
            if !trimmed.is_empty() && trimmed != "." {
                let _ =
                    resolve_sandboxed_dir(root, trimmed).map_err(ProjectError::SandboxViolation)?;
                Some(format!("{}/", trimmed))
            } else {
                None
            }
        } else {
            None
        };

        if filter == "snapshots" || filter == "trash" {
            let dir_name = if filter == "snapshots" {
                "snapshots"
            } else {
                ".trash"
            };
            solid_domain::storage::check_tree(root).map_err(ProjectError::SandboxViolation)?;
            let abs_dir = root.join(dir_name);
            let mut out = Vec::new();
            if abs_dir.is_dir() {
                for de in fs::read_dir(&abs_dir).map_err(|e| ProjectError::Io(e.to_string()))? {
                    let de = de.map_err(|e| ProjectError::Io(e.to_string()))?;
                    let p = de.path();
                    if p.is_file() {
                        let fname = de.file_name().to_string_lossy().to_string();
                        let (sz, sha) = hash_file_bytes(&p)?;
                        out.push(FsListEntry {
                            path: format!("{}/{}", dir_name, fname),
                            stage: filter.clone(),
                            kind: infer_kind(&fname).to_string(),
                            size_bytes: sz,
                            sha256: sha,
                            status: if filter == "trash" {
                                "trashed".to_string()
                            } else {
                                "verified".to_string()
                            },
                            display_title: fname,
                            display_sub: if filter == "trash" {
                                "可恢复回收站文件".to_string()
                            } else {
                                "命名项目快照".to_string()
                            },
                        });
                    }
                }
            }
            out.sort_by(|a, b| a.path.cmp(&b.path));
            return Ok(out);
        }

        let mut out: Vec<FsListEntry> = manifest
            .manifest_entries
            .iter()
            .filter(|e| filter == "all" || e.stage == filter)
            .filter(|e| {
                prefix
                    .as_ref()
                    .map(|p| e.path.starts_with(p))
                    .unwrap_or(true)
            })
            .map(|e| FsListEntry {
                path: e.path.clone(),
                stage: e.stage.clone(),
                kind: e.kind.clone(),
                size_bytes: e.size_bytes,
                sha256: e.sha256.clone(),
                status: e.status.clone(),
                display_title: e.display_title.clone(),
                display_sub: e.display_sub.clone(),
            })
            .collect();
        out.sort_by(|a, b| a.path.cmp(&b.path));
        Ok(out)
    }

    /// 8. `fs_read(rel_path, max_bytes)` — read text safely or return structured metadata for binary CAD/Office files.
    pub fn fs_read(&self, rel_path: &str, max_bytes: Option<usize>) -> Result<FsReadResult> {
        let root = self.active_root()?;
        let sp = resolve_sandboxed_path(root, rel_path).map_err(ProjectError::SandboxViolation)?;
        if !sp.abs_path.is_file() {
            return Err(ProjectError::NotFound(format!(
                "File not found inside project: {}",
                sp.rel_posix
            )));
        }

        let limit = max_bytes.unwrap_or(DEFAULT_READ_MAX_BYTES);
        if !(64..=MAX_READ_BYTES).contains(&limit) {
            return Err(ProjectError::InvalidProject(format!(
                "Expected max_bytes between 64 and {MAX_READ_BYTES}"
            )));
        }
        let kind = infer_kind(&sp.rel_posix).to_string();
        let stage = infer_stage_from_rel(&sp.rel_posix).to_string();
        let is_binary_ext = matches!(
            kind.as_str(),
            "3mf" | "xlsx" | "xls" | "pptx" | "zip" | "stl" | "png" | "binary"
        );
        let mut file = fs::File::open(&sp.abs_path).map_err(|e| ProjectError::Io(e.to_string()))?;
        let preview = if is_binary_ext { 32 } else { limit.max(4096) };
        let mut bytes = Vec::new();
        let (size_bytes, sha256) = sandbox::stream_file(&mut file, |chunk| {
            let keep = (preview - bytes.len()).min(chunk.len());
            bytes.extend_from_slice(&chunk[..keep]);
            Ok(())
        })
        .map_err(|e| ProjectError::Io(e.to_string()))?;
        let is_binary = is_binary_ext
            || std::str::from_utf8(&bytes).is_err_and(|error| {
                error.error_len().is_some() || size_bytes == bytes.len() as u64
            });

        if is_binary {
            let magic = detect_magic(&bytes);
            let preview_len = bytes.len().min(32);
            let header_preview = hex_encode(&bytes[..preview_len]);
            Ok(FsReadResult {
                path: sp.rel_posix,
                stage,
                kind,
                is_binary: true,
                size_bytes,
                sha256,
                truncated: false,
                content: None,
                format_magic: Some(magic),
                header_preview: Some(header_preview),
            })
        } else {
            let truncated = size_bytes > limit as u64;
            let slice = &bytes[..bytes.len().min(limit)];
            // Keep a valid UTF-8 prefix when a multibyte scalar straddles the byte limit.
            let text = match std::str::from_utf8(slice) {
                Ok(s) => s.to_owned(),
                Err(e) => String::from_utf8_lossy(&slice[..e.valid_up_to()]).into_owned(),
            };
            Ok(FsReadResult {
                path: sp.rel_posix,
                stage,
                kind,
                is_binary: false,
                size_bytes,
                sha256,
                truncated,
                content: Some(text),
                format_magic: Some("UTF-8 Text".to_string()),
                header_preview: None,
            })
        }
    }

    /// Atomically write inside project sandbox (`fs_write`), updating manifest,
    /// `dirty` / `delivery_stale` flags, and audit log.
    pub fn fs_write(
        &mut self,
        rel_path: &str,
        content: &str,
        stage_opt: Option<&str>,
    ) -> Result<ManifestEntry> {
        let root = self.active_root()?.to_path_buf();
        let _lock = self.reserve_current(&root)?;
        let target_rel = prefix_stage_if_needed(rel_path, stage_opt);
        let sp =
            resolve_sandboxed_path(&root, &target_rel).map_err(ProjectError::SandboxViolation)?;
        reject_reserved_internal_path(&sp.rel_posix)?;

        let bytes = content.as_bytes();
        let sha = sha256_bytes(bytes);
        let stage = infer_stage_from_rel(&sp.rel_posix).to_string();
        if stage_opt.is_some_and(|s| normalize_stage_name(s) != stage) {
            return Err(ProjectError::InvalidProject(
                "Stage and destination disagree".into(),
            ));
        }
        let kind = infer_kind(&sp.rel_posix).to_string();
        let entry = ManifestEntry {
            path: sp.rel_posix.clone(),
            stage: stage.clone(),
            kind,
            size_bytes: bytes.len() as u64,
            sha256: sha.clone(),
            status: "modified".to_string(),
            display_title: default_display_title(&sp.rel_posix),
            display_sub: format!("{} · Agent 写入 ({} B)", stage, bytes.len()),
        };

        sandbox::write_with_receipt(&sp.abs_path, bytes, || {
            self.write_audit(
                "fs_write",
                &sp.rel_posix,
                Some(sha),
                &format!("stage={} bytes={}", stage, bytes.len()),
            )
            .map_err(|e| e.to_string())
        })
        .map_err(ProjectError::Io)?;

        if let Some(ref mut m) = self.manifest {
            upsert_manifest_entry(&mut m.manifest_entries, entry.clone());
            m.dirty = true;
            m.delivery_stale = true;
            mark_ship_zip_stale(&mut m.manifest_entries);
            m.unsaved_summary.push(format!("写入文件 {}", sp.rel_posix));
            m.updated_at_utc = now_utc_iso();
        }

        Ok(entry)
    }

    /// 10. `fs_import_asset(source_abs_path, stage, copy_mode)` — import external file into stage folder.
    pub fn fs_import_asset(
        &mut self,
        source_abs_path: &Path,
        stage: &str,
        copy_mode: &str,
        custom_rel_subpath: Option<&str>,
        display_title: Option<&str>,
        display_sub: Option<&str>,
    ) -> Result<ManifestEntry> {
        let root = self.active_root()?.to_path_buf();
        let _lock = self.reserve_current(&root)?;
        if !source_abs_path.is_file() {
            return Err(ProjectError::NotFound(format!(
                "External asset not found: {}",
                source_abs_path.display()
            )));
        }

        let norm_stage = normalize_stage_name(stage);
        let stage_dir = stage_to_dir(&norm_stage);
        let rel_path = if let Some(sub) = custom_rel_subpath {
            let trimmed = sub.trim();
            if trimmed.starts_with(['/', '\\']) {
                return Err(ProjectError::SandboxViolation(
                    "Expected relative subpath".into(),
                ));
            }
            if trimmed.starts_with(&format!("{stage_dir}/")) {
                trimmed.to_string()
            } else {
                format!("{}/{}", stage_dir, trimmed)
            }
        } else {
            let fname = source_abs_path
                .file_name()
                .ok_or_else(|| ProjectError::InvalidProject("Invalid source file name".into()))?
                .to_string_lossy()
                .to_string();
            format!("{}/{}", stage_dir, fname)
        };

        let sp =
            resolve_sandboxed_path(&root, &rel_path).map_err(ProjectError::SandboxViolation)?;
        reject_reserved_internal_path(&sp.rel_posix)?;

        let receipt = |sha: String| {
            self.write_audit(
                "fs_import_asset",
                &sp.rel_posix,
                Some(sha),
                &format!(
                    "from={} stage={} mode={}",
                    source_abs_path.display(),
                    norm_stage,
                    copy_mode
                ),
            )
            .map_err(|e| e.to_string())
        };
        let (size_bytes, sha) = if copy_mode.eq_ignore_ascii_case("link") {
            let (orig_sz, orig_sha) = hash_file_bytes(source_abs_path)?;
            let bytes = serde_json::to_vec_pretty(&serde_json::json!({
                "asset_link": true,
                "source_abs_path": source_abs_path.display().to_string(),
                "source_size_bytes": orig_sz,
                "source_sha256": orig_sha,
            }))
            .map_err(|e| ProjectError::Io(e.to_string()))?;
            let sha = sha256_bytes(&bytes);
            sandbox::write_with_receipt(&sp.abs_path, &bytes, || receipt(sha.clone()))
                .map_err(ProjectError::Io)?;
            (bytes.len() as u64, sha)
        } else if copy_mode.eq_ignore_ascii_case("copy") {
            sandbox::copy_with_receipt(source_abs_path, &sp.abs_path, |(_, sha)| {
                receipt(sha.clone())
            })
            .map_err(ProjectError::Io)?
        } else {
            return Err(ProjectError::InvalidProject("Expected copy or link".into()));
        };

        let kind = infer_kind(&sp.rel_posix).to_string();
        let entry = ManifestEntry {
            path: sp.rel_posix.clone(),
            stage: norm_stage.clone(),
            kind,
            size_bytes,
            sha256: sha.clone(),
            status: "verified".to_string(),
            display_title: display_title
                .map(|s| s.to_string())
                .unwrap_or_else(|| default_display_title(&sp.rel_posix)),
            display_sub: display_sub
                .map(|s| s.to_string())
                .unwrap_or_else(|| format!("已导入 {} ({} B)", norm_stage, size_bytes)),
        };

        if let Some(ref mut m) = self.manifest {
            upsert_manifest_entry(&mut m.manifest_entries, entry.clone());
            m.dirty = true;
            m.delivery_stale = true;
            mark_ship_zip_stale(&mut m.manifest_entries);
            m.unsaved_summary.push(format!("导入资产 {}", sp.rel_posix));
            m.updated_at_utc = now_utc_iso();
        }

        Ok(entry)
    }

    /// 11. `fs_move_or_copy(src_rel_path, dst_rel_path, mode)` — move or copy strictly inside sandbox.
    pub fn fs_move_or_copy(
        &mut self,
        src_rel_path: &str,
        dst_rel_path: &str,
        mode: &str,
    ) -> Result<ManifestEntry> {
        let root = self.active_root()?.to_path_buf();
        let _lock = self.reserve_current(&root)?;
        let src =
            resolve_sandboxed_path(&root, src_rel_path).map_err(ProjectError::SandboxViolation)?;
        let dst =
            resolve_sandboxed_path(&root, dst_rel_path).map_err(ProjectError::SandboxViolation)?;
        reject_reserved_internal_path(&src.rel_posix)?;
        reject_reserved_internal_path(&dst.rel_posix)?;

        if !src.abs_path.is_file() {
            return Err(ProjectError::NotFound(format!(
                "Source file not found in project: {}",
                src.rel_posix
            )));
        }

        if src.rel_posix.eq_ignore_ascii_case(&dst.rel_posix)
            || dst
                .abs_path
                .try_exists()
                .map_err(|e| ProjectError::Io(e.to_string()))?
        {
            return Err(ProjectError::DestExists(dst.rel_posix));
        }
        let is_move = mode.eq_ignore_ascii_case("move");
        let receipt = |sha: &String| {
            self.write_audit(
                if is_move { "fs_move" } else { "fs_copy" },
                &dst.rel_posix,
                Some(sha.clone()),
                &format!("src={} dst={}", src.rel_posix, dst.rel_posix),
            )
            .map_err(|e| e.to_string())
        };
        let (size_bytes, sha) = if is_move {
            let stats = hash_file_bytes(&src.abs_path)?;
            sandbox::rename_with_receipt(&src.abs_path, &dst.abs_path, || receipt(&stats.1))
                .map_err(ProjectError::Io)?;
            stats
        } else if mode.eq_ignore_ascii_case("copy") {
            sandbox::copy_with_receipt(&src.abs_path, &dst.abs_path, |(_, sha)| receipt(sha))
                .map_err(ProjectError::Io)?
        } else {
            return Err(ProjectError::InvalidProject("Expected move or copy".into()));
        };
        let dst_stage = infer_stage_from_rel(&dst.rel_posix).to_string();
        let entry = ManifestEntry {
            path: dst.rel_posix.clone(),
            stage: dst_stage.clone(),
            kind: infer_kind(&dst.rel_posix).to_string(),
            size_bytes,
            sha256: sha,
            status: "modified".to_string(),
            display_title: default_display_title(&dst.rel_posix),
            display_sub: format!(
                "{} from {}",
                if is_move { "Moved" } else { "Copied" },
                src.rel_posix
            ),
        };

        if let Some(ref mut m) = self.manifest {
            if is_move {
                m.manifest_entries.retain(|e| e.path != src.rel_posix);
            }
            upsert_manifest_entry(&mut m.manifest_entries, entry.clone());
            m.dirty = true;
            m.delivery_stale = true;
            mark_ship_zip_stale(&mut m.manifest_entries);
            m.unsaved_summary.push(format!(
                "{} {} -> {}",
                if is_move { "移动" } else { "复制" },
                src.rel_posix,
                dst.rel_posix
            ));
            m.updated_at_utc = now_utc_iso();
        }

        Ok(entry)
    }

    /// Soft-delete to `.trash/` (`fs_delete`, never hard delete) or restore
    /// from `.trash/` back into the project sandbox and `project.json`.
    pub fn fs_delete(
        &mut self,
        rel_path: &str,
        restore_from_trash: bool,
    ) -> Result<FsDeleteResult> {
        let root = self.active_root()?.to_path_buf();
        let _lock = self.reserve_current(&root)?;
        let trash_dir = resolve_sandboxed_path(&root, ".trash")
            .map_err(ProjectError::SandboxViolation)?
            .abs_path;
        fs::create_dir_all(&trash_dir).map_err(|e| ProjectError::Io(e.to_string()))?;

        if !restore_from_trash {
            let sp =
                resolve_sandboxed_path(&root, rel_path).map_err(ProjectError::SandboxViolation)?;
            reject_reserved_internal_path(&sp.rel_posix)?;
            if !sp.abs_path.is_file() {
                return Err(ProjectError::NotFound(format!(
                    "File not found for soft-delete: {}",
                    sp.rel_posix
                )));
            }

            let (_, sha) = hash_file_bytes(&sp.abs_path)?;
            let time = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map_err(|e| ProjectError::Io(e.to_string()))?
                .as_nanos();
            let seq = ID_SEQ.fetch_add(1, Ordering::Relaxed);
            let encoded = sp.rel_posix.replace('%', "%25").replace('/', "%2F");
            let trash_id = format!("v2_{time:024}_{}_{seq:020}__{encoded}", std::process::id());
            let trash_abs = trash_dir.join(&trash_id);
            sandbox::rename_with_receipt(&sp.abs_path, &trash_abs, || {
                self.write_audit(
                    "fs_delete_to_trash",
                    &sp.rel_posix,
                    Some(sha),
                    &format!("trash_id={trash_id}"),
                )
                .map_err(|e| e.to_string())
            })
            .map_err(ProjectError::Io)?;

            if let Some(ref mut m) = self.manifest {
                m.manifest_entries.retain(|e| e.path != sp.rel_posix);
                m.dirty = true;
                m.delivery_stale = true;
                mark_ship_zip_stale(&mut m.manifest_entries);
                m.unsaved_summary
                    .push(format!("移入回收站 {}", sp.rel_posix));
                m.updated_at_utc = now_utc_iso();
            }

            Ok(FsDeleteResult {
                op: "soft_deleted_to_trash".to_string(),
                path: sp.rel_posix,
                trash_id: trash_id.clone(),
                trash_rel_path: format!(".trash/{}", trash_id),
                recoverable: true,
                dirty: true,
            })
        } else {
            // Restore either by exact trash_id, ".trash/<trash_id>", or original relative path
            let needle = rel_path.trim().trim_start_matches(".trash/");
            let mut candidates = Vec::new();
            for entry in fs::read_dir(&trash_dir).map_err(|e| ProjectError::Io(e.to_string()))? {
                let de = entry.map_err(|e| ProjectError::Io(e.to_string()))?;
                if !de
                    .file_type()
                    .map_err(|e| ProjectError::Io(e.to_string()))?
                    .is_file()
                {
                    continue;
                }
                let name = de
                    .file_name()
                    .into_string()
                    .map_err(|_| ProjectError::InvalidProject("Non-UTF-8 trash ID".into()))?;
                let Some((tag, encoded)) = name.split_once("__") else {
                    continue;
                };
                let original = if tag.starts_with("v2_") {
                    encoded.replace("%2F", "/").replace("%25", "%")
                } else {
                    encoded.replace("__SLASH__", "/")
                };
                if name == needle || original == needle {
                    candidates.push((name == needle, name, original));
                }
            }
            let (_, chosen_trash_id, original_rel) =
                candidates.into_iter().max().ok_or_else(|| {
                    ProjectError::NotFound(format!("No matching item in .trash/ for '{rel_path}'"))
                })?;

            let dst = resolve_sandboxed_path(&root, &original_rel)
                .map_err(ProjectError::SandboxViolation)?;
            reject_reserved_internal_path(&dst.rel_posix)?;
            let trash_abs = resolve_sandboxed_path(&root, &format!(".trash/{chosen_trash_id}"))
                .map_err(ProjectError::SandboxViolation)?
                .abs_path;
            if dst
                .abs_path
                .try_exists()
                .map_err(|e| ProjectError::Io(e.to_string()))?
            {
                return Err(ProjectError::DestExists(dst.rel_posix));
            }
            let (sz, sha) = hash_file_bytes(&trash_abs)?;
            sandbox::rename_with_receipt(&trash_abs, &dst.abs_path, || {
                self.write_audit(
                    "fs_restore_from_trash",
                    &dst.rel_posix,
                    Some(sha.clone()),
                    &format!("restored_from={chosen_trash_id}"),
                )
                .map_err(|e| e.to_string())
            })
            .map_err(ProjectError::Io)?;
            let stage = infer_stage_from_rel(&dst.rel_posix).to_string();
            let entry = ManifestEntry {
                path: dst.rel_posix.clone(),
                stage,
                kind: infer_kind(&dst.rel_posix).to_string(),
                size_bytes: sz,
                sha256: sha.clone(),
                status: "verified".to_string(),
                display_title: default_display_title(&dst.rel_posix),
                display_sub: format!("已从回收站恢复 ({} B)", sz),
            };

            if let Some(ref mut m) = self.manifest {
                upsert_manifest_entry(&mut m.manifest_entries, entry);
                m.dirty = true;
                m.delivery_stale = true;
                mark_ship_zip_stale(&mut m.manifest_entries);
                m.unsaved_summary
                    .push(format!("从回收站恢复 {}", dst.rel_posix));
                m.updated_at_utc = now_utc_iso();
            }

            Ok(FsDeleteResult {
                op: "restored_from_trash".to_string(),
                path: dst.rel_posix,
                trash_id: chosen_trash_id.clone(),
                trash_rel_path: format!(".trash/{}", chosen_trash_id),
                recoverable: false,
                dirty: true,
            })
        }
    }
}

pub(super) fn reject_reserved_internal_path(rel_posix: &str) -> Result<()> {
    let folded = rel_posix.to_ascii_lowercase();
    let mut parts = folded.split('/');
    let key = parts.next().unwrap_or_default();
    let stage_item = parts.next().unwrap_or_default();
    let managed = match key {
        "01_brief" => {
            matches!(
                stage_item,
                "brief_state.json"
                    | "assembly_graph.json"
                    | "meshes"
                    | "assembly_cache"
                    | "linked"
                    | "references"
                    | "history"
            ) || (stage_item.len() == 64 && stage_item.bytes().all(|b| b.is_ascii_hexdigit()))
        }
        "02_explore" => stage_item == "zoom_l0_l3_variants.json",
        "03_tune" => matches!(stage_item, "bom_tco_ledger.json" | "spatial_pins.json"),
        "04_ship" => {
            stage_item == "signoff_8gates.json"
                || stage_item.starts_with("verified-")
                || stage_item.starts_with("draft-")
        }
        _ => false,
    };
    if managed
        || matches!(
            key,
            "project.json"
                | "agent_log"
                | ".trash"
                | "snapshots"
                | ".studio-saving"
                | "chat_history.json"
                | "studio_ui.json"
        )
        || folded
            .split('/')
            .any(|part| part.starts_with(".solid.") || part.starts_with(".stage-"))
    {
        return Err(ProjectError::SandboxViolation(format!(
            "direct mutation of internal control path '{}' is forbidden",
            rel_posix
        )));
    }
    Ok(())
}

fn normalize_stage_filter(s: &str) -> String {
    match s.trim().to_ascii_lowercase().as_str() {
        "" | "all" => "all".to_string(),
        "01_brief" | "brief" => "brief".to_string(),
        "02_explore" | "explore" => "explore".to_string(),
        "03_tune" | "tune" => "tune".to_string(),
        "04_ship" | "ship" => "ship".to_string(),
        "snapshots" => "snapshots".to_string(),
        "trash" | ".trash" => "trash".to_string(),
        _ => "all".to_string(),
    }
}

fn normalize_stage_name(s: &str) -> String {
    match s.trim().to_ascii_lowercase().as_str() {
        "01_brief" | "brief" => "brief".to_string(),
        "02_explore" | "explore" => "explore".to_string(),
        "03_tune" | "tune" => "tune".to_string(),
        "04_ship" | "ship" => "ship".to_string(),
        _ => "tune".to_string(),
    }
}

fn stage_to_dir(stage: &str) -> &'static str {
    match stage {
        "brief" => "01_brief",
        "explore" => "02_explore",
        "tune" => "03_tune",
        "ship" => "04_ship",
        _ => "03_tune",
    }
}

fn prefix_stage_if_needed(rel_path: &str, stage_opt: Option<&str>) -> String {
    let trimmed = rel_path.trim();
    if trimmed.starts_with('/')
        || trimmed.starts_with('\\')
        || trimmed.contains("..")
        || trimmed.contains('\0')
    {
        // Let sandbox validator reject unsafe input unmodified
        return trimmed.to_string();
    }
    for sd in STAGE_DIRS {
        if trimmed.starts_with(&format!("{}/", sd)) {
            return trimmed.to_string();
        }
    }
    if let Some(st) = stage_opt {
        let dir = stage_to_dir(&normalize_stage_name(st));
        format!("{}/{}", dir, trimmed)
    } else {
        trimmed.to_string()
    }
}

fn infer_stage_from_rel(rel: &str) -> &'static str {
    let rel = rel.to_ascii_lowercase();
    if rel.starts_with("01_brief/") {
        "brief"
    } else if rel.starts_with("02_explore/") {
        "explore"
    } else if rel.starts_with("03_tune/") {
        "tune"
    } else if rel.starts_with("04_ship/") {
        "ship"
    } else if rel.starts_with("snapshots/") {
        "snapshots"
    } else {
        "tune"
    }
}

fn infer_kind(path: &str) -> &'static str {
    let lower = path.to_ascii_lowercase();
    if lower.ends_with(".stp") || lower.ends_with(".step") {
        "step"
    } else if lower.ends_with(".urdf") {
        "urdf"
    } else if lower.ends_with(".pptx") {
        "pptx"
    } else if lower.ends_with(".xlsx") {
        "xlsx"
    } else if lower.ends_with(".xls") {
        "xls"
    } else if lower.ends_with(".3mf") {
        "3mf"
    } else if lower.ends_with(".zip") {
        "zip"
    } else if lower.ends_with(".stl") {
        "stl"
    } else if lower.ends_with(".png") {
        "png"
    } else if lower.ends_with(".json") {
        "json"
    } else if lower.ends_with(".md") {
        "markdown"
    } else if lower.contains("openfoam_cases/") {
        "openfoam"
    } else {
        "text"
    }
}

fn default_display_title(rel: &str) -> String {
    Path::new(rel)
        .file_name()
        .map(|s| s.to_string_lossy().to_string())
        .unwrap_or_else(|| rel.to_string())
}

fn detect_magic(bytes: &[u8]) -> String {
    if bytes.starts_with(&[0x50, 0x4B, 0x03, 0x04]) {
        "ZIP / OPC Archive (PK\\x03\\x04)".into()
    } else if bytes.starts_with(&[0xD0, 0xCF, 0x11, 0xE0, 0xA1, 0xB1, 0x1A, 0xE1]) {
        "OLE2 Compound Binary (.xls)".into()
    } else if bytes.starts_with(&[0x89, 0x50, 0x4E, 0x47]) {
        "PNG Image".into()
    } else if bytes.starts_with(b"ISO-10303-21") {
        "ISO-10303-21 STEP".into()
    } else {
        "Binary CAD/Mesh Asset".into()
    }
}
