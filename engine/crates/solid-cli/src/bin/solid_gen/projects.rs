use clap::Subcommand;
use solid_cli::seed::seed_three_workspace_projects;
use solid_cli::EngineSession;
use solid_project::{default_projects_root, list_projects_in_workspace};
use std::path::PathBuf;
#[derive(Subcommand)]
pub(super) enum ProjectSubcommand {
    /// Create a new `.solidproj/` directory bundle
    New {
        #[arg(long)]
        name: String,
        #[arg(long)]
        root: Option<String>,
        /// Start blank or select a reference example (adora_nano, so102_shoulder_proto)
        #[arg(long, default_value = solid_project::DEFAULT_TEMPLATE)]
        template: String,
        #[arg(long, default_value_t = 200)]
        batch: u32,
        #[arg(long)]
        json: bool,
    },
    /// Load and SHA-256 verify an existing `.solidproj/` directory bundle
    Load {
        #[arg(long)]
        path: String,
        #[arg(long)]
        json: bool,
    },
    /// Atomically save a `.solidproj/` bundle (with optional named snapshot)
    Save {
        #[arg(long)]
        path: String,
        #[arg(long)]
        snapshot: Option<String>,
        #[arg(long)]
        json: bool,
    },
    /// Clone an existing `.solidproj/` bundle into an independent project (excluding `.trash/`)
    SaveAs {
        #[arg(long)]
        from: String,
        #[arg(long)]
        dest: String,
        #[arg(long)]
        name: String,
        #[arg(long)]
        json: bool,
    },
    /// Verify dirty guard & cleanly close a `.solidproj/` bundle
    Close {
        #[arg(long)]
        path: String,
        #[arg(long)]
        save: bool,
        #[arg(long)]
        force_discard: bool,
        #[arg(long)]
        json: bool,
    },
    /// Inspect status, stage file counts, snapshots, and integrity of a `.solidproj/` bundle
    Status {
        #[arg(long)]
        path: String,
        #[arg(long)]
        json: bool,
    },
    /// List all `.solidproj/` bundles in the workspace Project Hub
    List {
        #[arg(long)]
        root: Option<String>,
        #[arg(long)]
        json: bool,
    },
    /// Seed the 3 example workspace `.solidproj/` projects (AdoraNano_SO102, AdoraNano_5k_Steel, SO-102_Shoulder_Proto)
    Seed {
        #[arg(long)]
        root: Option<String>,
        #[arg(long)]
        json: bool,
    },
}

pub(super) fn handle_project_cmd(
    session: &mut EngineSession,
    action: ProjectSubcommand,
) -> Result<(), String> {
    match action {
        ProjectSubcommand::New {
            name,
            root,
            template,
            batch,
            json,
        } => {
            let root_pb = root
                .map(PathBuf::from)
                .unwrap_or_else(default_projects_root);
            let manifest = session
                .project_new_with_batch(&name, &root_pb, &template, true, Some(batch))
                .map_err(|e| e.to_string())?;
            let status = session.project_status();
            if json {
                println!(
                    "{}",
                    serde_json::to_string_pretty(&serde_json::json!({
                        "project": manifest,
                        "status": status
                    }))
                    .unwrap()
                );
            } else {
                println!(
                    "Created project '{}' at {} (id={}, {} files)",
                    manifest.name,
                    status.project_path.unwrap_or_default(),
                    manifest.project_id,
                    status.counts.total
                );
            }
            Ok(())
        }
        ProjectSubcommand::Load { path, json } => {
            let (manifest, integrity) = session
                .project_load(std::path::Path::new(&path), true)
                .map_err(|e| e.to_string())?;
            let status = session.project_status();
            if json {
                println!(
                    "{}",
                    serde_json::to_string_pretty(&serde_json::json!({
                        "project": manifest,
                        "integrity": integrity,
                        "status": status
                    }))
                    .unwrap()
                );
            } else {
                println!(
                    "Loaded '{}' (id={}, schema={}, N={} units, TCO ¥{:.0}, files={}+{}+{}+{}={}, verified={}/{})",
                    manifest.name,
                    manifest.project_id,
                    manifest.schema_version,
                    manifest.studio_state.batch_volume,
                    manifest.studio_state.bom.unit_tco_cny,
                    status.counts.brief,
                    status.counts.explore,
                    status.counts.tune,
                    status.counts.ship,
                    status.counts.total,
                    integrity.verified,
                    status.counts.total
                );
            }
            Ok(())
        }
        ProjectSubcommand::Save {
            path,
            snapshot,
            json,
        } => {
            session
                .project_load(std::path::Path::new(&path), true)
                .map_err(|e| e.to_string())?;
            let manifest = session
                .project_save(snapshot.as_deref())
                .map_err(|e| e.to_string())?;
            let status = session.project_status();
            if json {
                println!(
                    "{}",
                    serde_json::to_string_pretty(&serde_json::json!({
                        "project": manifest,
                        "status": status
                    }))
                    .unwrap()
                );
            } else {
                println!(
                    "Saved '{}' ({} tracked files, dirty={})",
                    manifest.name, status.counts.total, status.dirty
                );
            }
            Ok(())
        }
        ProjectSubcommand::SaveAs {
            from,
            dest,
            name,
            json,
        } => {
            session
                .project_load(std::path::Path::new(&from), true)
                .map_err(|e| e.to_string())?;
            let manifest = session
                .project_save_as(std::path::Path::new(&dest), &name)
                .map_err(|e| e.to_string())?;
            let status = session.project_status();
            if json {
                println!(
                    "{}",
                    serde_json::to_string_pretty(&serde_json::json!({
                        "project": manifest,
                        "status": status
                    }))
                    .unwrap()
                );
            } else {
                println!(
                    "Cloned project -> '{}' at {} (new_id={}, {} files)",
                    manifest.name,
                    status.project_path.unwrap_or_default(),
                    manifest.project_id,
                    status.counts.total
                );
            }
            Ok(())
        }
        ProjectSubcommand::Close {
            path,
            save,
            force_discard,
            json,
        } => {
            session
                .project_load(std::path::Path::new(&path), true)
                .map_err(|e| e.to_string())?;
            let rep = session
                .project_close(save, force_discard)
                .map_err(|e| e.to_string())?;
            if json {
                println!("{}", serde_json::to_string_pretty(&rep).unwrap());
            } else {
                println!(
                    "Closed '{}' (saved_before_close={})",
                    rep.closed_project_name, rep.saved_before_close
                );
            }
            Ok(())
        }
        ProjectSubcommand::Status { path, json } => {
            let (_, integrity) = session
                .project_load(std::path::Path::new(&path), true)
                .map_err(|e| e.to_string())?;
            let status = session.project_status();
            if json {
                println!(
                    "{}",
                    serde_json::to_string_pretty(&serde_json::json!({
                        "status": status,
                        "integrity": integrity
                    }))
                    .unwrap()
                );
            } else {
                println!(
                    "=== Project Status: {} ===\nPath: {}\nBatch: {} units | Unit TCO: ¥{:.0} | Stage: {:?} | Zoom: {:?}\nFiles: {} Brief + {} Explore + {} Tune + {} Ship = {} total (verified={}, modified={}, missing={})\nDirty: {} | DeliveryStale: {} | Snapshots: {}",
                    status.name.clone().unwrap_or_default(),
                    status.project_path.clone().unwrap_or_default(),
                    status.batch_volume.unwrap_or(0),
                    status.unit_tco_cny.unwrap_or(0.0),
                    status.active_stage,
                    status.zoom_level,
                    status.counts.brief,
                    status.counts.explore,
                    status.counts.tune,
                    status.counts.ship,
                    status.counts.total,
                    integrity.verified,
                    integrity.modified,
                    integrity.missing,
                    status.dirty,
                    status.delivery_stale,
                    status.recent_snapshots.len()
                );
            }
            Ok(())
        }
        ProjectSubcommand::List { root, json } => {
            let root_pb = root
                .map(PathBuf::from)
                .unwrap_or_else(default_projects_root);
            let cards = list_projects_in_workspace(&root_pb);
            if json {
                println!("{}", serde_json::to_string_pretty(&cards).unwrap());
            } else {
                println!(
                    "=== Project Hub ({}, {} projects) ===",
                    root_pb.display(),
                    cards.len()
                );
                for c in &cards {
                    println!(
                        "  {:32} | N={:<4} | TCO ¥{:>6.0} | 8-Gate={} | files={}+{}+{}+{}={} | {:?}",
                        c.folder_name,
                        c.batch_volume,
                        c.unit_tco_cny,
                        if c.all_gates_passed { "PASS" } else { "OPEN" },
                        c.counts.brief,
                        c.counts.explore,
                        c.counts.tune,
                        c.counts.ship,
                        c.counts.total,
                        c.active_stage
                    );
                }
            }
            Ok(())
        }
        ProjectSubcommand::Seed { root, json } => {
            let root_pb = root
                .map(PathBuf::from)
                .unwrap_or_else(default_projects_root);
            let cards = seed_three_workspace_projects(&root_pb)?;
            if json {
                println!("{}", serde_json::to_string_pretty(&cards).unwrap());
            } else {
                println!(
                    "=== Seeded {} Verified .solidproj/ Projects under {} ===",
                    cards.len(),
                    root_pb.display()
                );
                for c in &cards {
                    println!(
                        "  {:32} | id={} | N={:<4} | TCO ¥{:>6.0} | files={}+{}+{}+{}={} | 8-Gate={}",
                        c.folder_name,
                        c.project_id,
                        c.batch_volume,
                        c.unit_tco_cny,
                        c.counts.brief,
                        c.counts.explore,
                        c.counts.tune,
                        c.counts.ship,
                        c.counts.total,
                        if c.all_gates_passed { "PASS" } else { "OPEN" }
                    );
                }
            }
            Ok(())
        }
    }
}
