use clap::Subcommand;
use solid_cli::EngineSession;
#[derive(Subcommand)]
pub(super) enum FsSubcommand {
    /// List files inside a `.solidproj/` sandbox (filterable by stage)
    List {
        #[arg(long)]
        project: String,
        #[arg(long, default_value = "all")]
        stage: String,
        #[arg(long)]
        rel_dir: Option<String>,
        #[arg(long)]
        json: bool,
    },
    /// Read a file (UTF-8 text or binary metadata) strictly inside a `.solidproj/` sandbox
    Read {
        #[arg(long)]
        project: String,
        #[arg(long)]
        rel_path: String,
        #[arg(long)]
        max_bytes: Option<usize>,
        #[arg(long)]
        json: bool,
    },
    /// Atomically write a text/JSON/MD file strictly inside a `.solidproj/` sandbox
    Write {
        #[arg(long)]
        project: String,
        #[arg(long)]
        rel_path: String,
        #[arg(long)]
        content: String,
        #[arg(long)]
        stage: Option<String>,
        #[arg(long)]
        save: bool,
        #[arg(long)]
        json: bool,
    },
    /// Import an external asset into a stage folder inside a `.solidproj/` sandbox
    Import {
        #[arg(long)]
        project: String,
        #[arg(long)]
        source: String,
        #[arg(long)]
        stage: String,
        #[arg(long, default_value = "copy")]
        mode: String,
        #[arg(long)]
        subpath: Option<String>,
        #[arg(long)]
        save: bool,
        #[arg(long)]
        json: bool,
    },
    /// Move a file strictly inside a `.solidproj/` sandbox
    Move {
        #[arg(long)]
        project: String,
        #[arg(long)]
        src: String,
        #[arg(long)]
        dst: String,
        #[arg(long)]
        save: bool,
        #[arg(long)]
        json: bool,
    },
    /// Copy a file strictly inside a `.solidproj/` sandbox
    Copy {
        #[arg(long)]
        project: String,
        #[arg(long)]
        src: String,
        #[arg(long)]
        dst: String,
        #[arg(long)]
        save: bool,
        #[arg(long)]
        json: bool,
    },
    /// Soft-delete a file to `.trash/` (NEVER hard delete!)
    Delete {
        #[arg(long)]
        project: String,
        #[arg(long)]
        rel_path: String,
        #[arg(long)]
        save: bool,
        #[arg(long)]
        json: bool,
    },
    /// Restore a soft-deleted file from `.trash/` back into the project sandbox
    Restore {
        #[arg(long)]
        project: String,
        #[arg(long)]
        rel_path: String,
        #[arg(long)]
        save: bool,
        #[arg(long)]
        json: bool,
    },
}

pub(super) fn handle_fs_cmd(
    session: &mut EngineSession,
    action: FsSubcommand,
) -> Result<(), String> {
    match action {
        FsSubcommand::List {
            project,
            stage,
            rel_dir,
            json,
        } => {
            session
                .project_load(std::path::Path::new(&project), true)
                .map_err(|e| e.to_string())?;
            let entries = session
                .fs_list(&stage, rel_dir.as_deref())
                .map_err(|e| e.to_string())?;
            if json {
                println!("{}", serde_json::to_string_pretty(&entries).unwrap());
            } else {
                println!("=== {} files (stage={}) ===", entries.len(), stage);
                for e in &entries {
                    println!(
                        "  [{:8}] {:54} {:>10} B  {}  sha256={}..",
                        e.stage,
                        e.path,
                        e.size_bytes,
                        e.status,
                        &e.sha256[..e.sha256.len().min(12)]
                    );
                }
            }
            Ok(())
        }
        FsSubcommand::Read {
            project,
            rel_path,
            max_bytes,
            json,
        } => {
            session
                .project_load(std::path::Path::new(&project), true)
                .map_err(|e| e.to_string())?;
            let res = session
                .fs_read(&rel_path, max_bytes)
                .map_err(|e| e.to_string())?;
            if json {
                println!("{}", serde_json::to_string_pretty(&res).unwrap());
            } else if res.is_binary {
                println!(
                    "[BINARY] {} ({} B, {}, sha256={})",
                    res.path,
                    res.size_bytes,
                    res.format_magic.unwrap_or_default(),
                    res.sha256
                );
            } else {
                println!("{}", res.content.unwrap_or_default());
            }
            Ok(())
        }
        FsSubcommand::Write {
            project,
            rel_path,
            content,
            stage,
            save,
            json,
        } => {
            session
                .project_load(std::path::Path::new(&project), true)
                .map_err(|e| e.to_string())?;
            let entry = session
                .fs_write(&rel_path, &content, stage.as_deref())
                .map_err(|e| e.to_string())?;
            if save {
                session.project_save(None).map_err(|e| e.to_string())?;
            }
            if json {
                println!("{}", serde_json::to_string_pretty(&entry).unwrap());
            } else {
                println!("Wrote {} ({} B)", entry.path, entry.size_bytes);
            }
            Ok(())
        }
        FsSubcommand::Import {
            project,
            source,
            stage,
            mode,
            subpath,
            save,
            json,
        } => {
            session
                .project_load(std::path::Path::new(&project), true)
                .map_err(|e| e.to_string())?;
            let entry = session
                .fs_import_asset(
                    std::path::Path::new(&source),
                    &stage,
                    &mode,
                    subpath.as_deref(),
                    None,
                    None,
                )
                .map_err(|e| e.to_string())?;
            if save {
                session.project_save(None).map_err(|e| e.to_string())?;
            }
            if json {
                println!("{}", serde_json::to_string_pretty(&entry).unwrap());
            } else {
                println!("Imported -> {} ({} B)", entry.path, entry.size_bytes);
            }
            Ok(())
        }
        FsSubcommand::Move {
            project,
            src,
            dst,
            save,
            json,
        } => {
            session
                .project_load(std::path::Path::new(&project), true)
                .map_err(|e| e.to_string())?;
            let entry = session
                .fs_move_or_copy(&src, &dst, "move")
                .map_err(|e| e.to_string())?;
            if save {
                session.project_save(None).map_err(|e| e.to_string())?;
            }
            if json {
                println!("{}", serde_json::to_string_pretty(&entry).unwrap());
            } else {
                println!("Moved {} -> {}", src, entry.path);
            }
            Ok(())
        }
        FsSubcommand::Copy {
            project,
            src,
            dst,
            save,
            json,
        } => {
            session
                .project_load(std::path::Path::new(&project), true)
                .map_err(|e| e.to_string())?;
            let entry = session
                .fs_move_or_copy(&src, &dst, "copy")
                .map_err(|e| e.to_string())?;
            if save {
                session.project_save(None).map_err(|e| e.to_string())?;
            }
            if json {
                println!("{}", serde_json::to_string_pretty(&entry).unwrap());
            } else {
                println!("Copied {} -> {}", src, entry.path);
            }
            Ok(())
        }
        FsSubcommand::Delete {
            project,
            rel_path,
            save,
            json,
        } => {
            session
                .project_load(std::path::Path::new(&project), true)
                .map_err(|e| e.to_string())?;
            let res = session
                .fs_delete(&rel_path, false)
                .map_err(|e| e.to_string())?;
            if save {
                session.project_save(None).map_err(|e| e.to_string())?;
            }
            if json {
                println!("{}", serde_json::to_string_pretty(&res).unwrap());
            } else {
                println!(
                    "Soft-deleted {} -> {} (recoverable={})",
                    res.path, res.trash_rel_path, res.recoverable
                );
            }
            Ok(())
        }
        FsSubcommand::Restore {
            project,
            rel_path,
            save,
            json,
        } => {
            session
                .project_load(std::path::Path::new(&project), true)
                .map_err(|e| e.to_string())?;
            let res = session
                .fs_delete(&rel_path, true)
                .map_err(|e| e.to_string())?;
            if save {
                session.project_save(None).map_err(|e| e.to_string())?;
            }
            if json {
                println!("{}", serde_json::to_string_pretty(&res).unwrap());
            } else {
                println!("Restored {} from {}", res.path, res.trash_rel_path);
            }
            Ok(())
        }
    }
}
